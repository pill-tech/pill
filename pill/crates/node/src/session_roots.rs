//! The folders a harness's past sessions are in besides its own: another
//! home the person made for it (`~/.claude-work`), one an app that runs it
//! keeps (Orca, T3 Code), and its archive. Looked for only when the hub asks
//! (`LookAround::more_sessions`), to be offered to Memory; nothing is read of
//! a session but its file's name, size and time.
//!
//! These are places the person never named, so a look keeps to rules of its
//! own:
//!
//! - It never makes macOS ask for anything. A folder macOS guards (Documents,
//!   Desktop, Downloads, a disk under `/Volumes`, and Library but for the
//!   apps' own folders in it) is not touched, nor is a link that leads into
//!   one followed: each link is read and judged before the next step
//!   ([`Guard::resolve`]).
//! - It never waits long. Each read is made on a thread of its own and given
//!   up on ([`fs_probe`]), and the whole look has one budget.
//! - It opens no database, and of the one settings file it reads (T3 Code's,
//!   which can hold keys) it takes the named folders alone. No value from it
//!   is ever logged, the folders it names included.
//!
//! Why this is code and not in the harnesses' settings: a workspace keeps its
//! own copy of those, and one changed makes every node read all its sources
//! again.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pill_proto::wire::{FolderFound, SessionShape};
use serde_json::Value;

use crate::fs_probe;
use crate::sessions::{ARCHIVE, Extra, Sessions, count_extra, expand, is_archive, own_folders, own_here, shape_in};

/// How long one folder may take to open.
const ROOT_WAIT: Duration = Duration::from_secs(2);
/// How long a whole look may take: what is left then is left out.
const LOOK_WAIT: Duration = Duration::from_secs(5);
/// The most folders one harness is given.
const FOLDERS_MOST: usize = 16;
/// The most homes one rule names: a folder of thousands is not gone through.
const HOMES_MOST: usize = 64;
/// The most of T3 Code's settings that is read.
const SETTINGS_MOST: u64 = 1 << 20;
/// Why a folder is left out when it took too long.
const LATE: &str = "it was not gone through in time";
/// The most links followed to one folder.
const LINKS_MOST: usize = 40;
/// The longest a home's path is shown whole.
const SHOWN_MOST: usize = 32;

/// Where the apps keep their folders differs by system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Os {
    Mac,
    Windows,
    Linux,
}

impl Os {
    fn here() -> Os {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

/// Lists a folder, to see that it opens.
type Opener = Arc<dyn Fn(&Path) -> std::io::Result<()> + Send + Sync>;

/// Whether an app's folder is there, not opened.
type There = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// Reads one of the node's own variables.
type Vars = Box<dyn Fn(&str) -> Option<OsString> + Send>;

/// The machine looked at.
pub(crate) struct Machine {
    os: Os,
    /// The person's home folder, and the node's own.
    home: PathBuf,
    data: PathBuf,
    /// The node's own variables. A Mac app opened from Finder has none of the
    /// shell's, and no shell is started to ask.
    var: Vars,
    open: Opener,
    there: There,
    root_wait: Duration,
    look_wait: Duration,
}

impl Machine {
    pub(crate) fn here(data: &Path) -> Machine {
        Machine {
            os: Os::here(),
            home: crate::harness_tools::real_home(),
            data: data.to_owned(),
            var: Box::new(|name| std::env::var_os(name)),
            open: Arc::new(|folder| crate::folders::list(folder, &crate::folders::system).map(drop)),
            there: Arc::new(Path::is_dir),
            root_wait: ROOT_WAIT,
            look_wait: LOOK_WAIT,
        }
    }

    /// The folder a variable names, when it is one that may be looked at.
    fn var(&self, name: &str) -> Option<PathBuf> {
        named((self.var)(name)?.to_str()?, &self.home, self.os == Os::Windows)
    }

    /// Where apps built as Orca is keep their folder `name`.
    fn app_folder(&self, name: &str) -> Option<PathBuf> {
        match self.os {
            Os::Mac => Some(self.home.join("Library/Application Support").join(name)),
            Os::Windows => Some(self.var("APPDATA")?.join(name)),
            Os::Linux => Some(self.var("XDG_CONFIG_HOME").unwrap_or_else(|| self.home.join(".config")).join(name)),
        }
    }

    /// Orca's folders: on Linux also the one it uses inside WSL.
    fn orca(&self) -> Vec<PathBuf> {
        let wsl = (self.os == Os::Linux).then(|| self.home.join(".local/share/orca"));
        self.app_folder("orca").into_iter().chain(wsl).collect()
    }

    /// The apps that run Claude Code and Codex, each with the folders any of
    /// which says it is here.
    fn apps(&self) -> [(&'static str, Vec<PathBuf>); 4] {
        let home = |folder: &str| self.home.join(folder);
        let conductor = (self.os == Os::Mac).then(|| home("Library/Application Support/com.conductor.app"));
        [
            ("T3 Code", vec![home(".t3/userdata")]),
            ("Orca", self.orca()),
            ("Paradev", vec![home(".paradev"), home(".superset")]),
            ("Conductor", conductor.into_iter().collect()),
        ]
    }
}

/// The folder `text` names: whole, or from `~/`. None for any other, for one
/// with `..` in it, and on Windows for one not on a drive by its letter:
/// Windows sends the person's sign-in to whatever machine a network path
/// names, as soon as it is looked at.
fn named(text: &str, home: &Path, windows: bool) -> Option<PathBuf> {
    let text = text.trim();
    let slash = |c: char| c == '/' || (windows && c == '\\');
    if text.chars().any(char::is_control) {
        return None;
    }
    // Windows reads `.. ` and `...` as `..` too.
    let up = |part: &str| part == ".." || (windows && part.starts_with("..") && part.trim_end_matches(['.', ' ']).is_empty());
    if text.split(slash).any(up) {
        return None;
    }
    if let Some(rest) = text.strip_prefix('~') {
        let rest = rest.strip_prefix(slash)?;
        // What follows is under the home, never a whole path of its own.
        let under = !rest.is_empty() && !rest.starts_with(slash) && !(windows && rest.contains(':'));
        return under.then(|| home.join(rest));
    }
    let whole = if windows {
        let mut start = text.chars();
        start.next().is_some_and(|c| c.is_ascii_alphabetic()) && start.next() == Some(':') && start.next().is_some_and(slash) && !start.as_str().starts_with(slash) && !start.as_str().contains(':')
    } else {
        text.starts_with('/') && !text.starts_with("//")
    };
    whole.then(|| PathBuf::from(text))
}

/// Whether `path` is `base` or under it, in any case: macOS and Windows tell
/// no `library` from `Library`.
fn under(path: &Path, base: &Path) -> bool {
    let mut parts = path.components();
    base.components().all(|part| parts.next().is_some_and(|other| other.as_os_str().eq_ignore_ascii_case(part.as_os_str())))
}

/// What macOS guards behind a prompt, and so is never looked at unasked.
#[derive(Clone, Debug)]
pub(crate) struct Guard {
    /// The person's home, as it is named and as it resolves.
    homes: Vec<PathBuf>,
    /// The folders in its Library that may be.
    library: Vec<PathBuf>,
}

/// Why [`Guard::follow`] cannot say where a place truly is.
#[derive(Debug)]
pub(crate) enum Lost {
    /// Nothing is there, or it is not to be looked at.
    Out,
    /// A step of it could not be read just now, which says nothing of whether
    /// it is there.
    Unread(std::io::Error),
}

impl From<std::io::Error> for Lost {
    fn from(err: std::io::Error) -> Lost {
        if err.kind() == std::io::ErrorKind::NotFound { Lost::Out } else { Lost::Unread(err) }
    }
}

impl Guard {
    /// Reads where the home truly is.
    fn new(home: &Path, library: &[PathBuf]) -> Guard {
        let mut homes = vec![home.to_owned()];
        homes.extend(std::fs::canonicalize(home).ok().filter(|real| real != home));
        let library = homes.iter().flat_map(|base| library.iter().filter_map(move |folder| Some(base.join(folder.strip_prefix(home).ok()?)))).collect();
        Guard { homes, library }
    }

    /// This machine's, for the folders of sessions.
    pub(crate) fn here() -> Guard {
        let machine = Machine::here(Path::new(""));
        Guard::new(&machine.home, &machine.orca())
    }

    /// Whether `path` is not to be looked at. `passing`: only on the way to
    /// another, as Library is to an app's folder in it.
    fn closed(&self, path: &Path, passing: bool) -> bool {
        // The same disk by its other name, in any case.
        let disk = Path::new("/System/Volumes/Data");
        let plain = under(path, disk).then(|| Path::new("/").join(path.components().skip(disk.components().count()).collect::<PathBuf>()));
        let path = plain.as_deref().unwrap_or(path);
        self.homes.iter().any(|home| match fs_probe::tcc_scope(&cased(path, home), Some(home)) {
            None => false,
            Some((scope, _)) if scope == home.join("Library") => !self.library.iter().any(|open| under(path, open) || (passing && under(open, path))),
            Some(_) => true,
        })
    }

    /// Where `path` truly is, every link on the way followed; None when it is
    /// not there or any step of it is guarded. No guarded place is touched to
    /// find out, as `canonicalize` would.
    pub(crate) fn resolve(&self, path: &Path) -> Option<PathBuf> {
        self.follow(path).ok()
    }

    /// [`Guard::resolve`], telling a place that is not there or is guarded
    /// from one that could not be read just now.
    pub(crate) fn follow(&self, path: &Path) -> Result<PathBuf, Lost> {
        let mut left: Vec<Step> = Vec::new();
        push_steps(&mut left, path).ok_or(Lost::Out)?;
        let mut real = PathBuf::new();
        let mut links = 0;
        while let Some(step) = left.pop() {
            match step {
                Step::Start(start) => real = start,
                Step::Root => real.push(std::path::MAIN_SEPARATOR_STR),
                // `real` holds no link, so its parent is where `..` leads.
                Step::Up => {
                    real.pop();
                }
                Step::Into(name) => {
                    let next = real.join(name);
                    if self.closed(&next, true) {
                        return Err(Lost::Out);
                    }
                    if !std::fs::symlink_metadata(&next)?.file_type().is_symlink() {
                        real = next;
                        continue;
                    }
                    links += 1;
                    // More than a system follows: links that go round, which
                    // open at no later look either. So out, not unread: a row
                    // of it is not kept, and a harness's own copy that does so
                    // never holds back another that can be read. The price:
                    // an own copy indexed before it became such a link is not
                    // gone to its own folder's walk (`ELOOP`), which keeps its
                    // row, so the session is listed twice, there and in the
                    // offered folder, for as long as the links go round.
                    if links > LINKS_MOST {
                        return Err(Lost::Out);
                    }
                    push_steps(&mut left, &std::fs::read_link(&next)?).ok_or(Lost::Out)?;
                }
            }
        }
        if !real.is_absolute() || self.closed(&real, false) {
            return Err(Lost::Out);
        }
        // Its one name: the case it was made with, where any case opens it.
        let real = std::fs::canonicalize(&real)?;
        if on_a_drive(&real) && !self.closed(&real, false) { Ok(real) } else { Err(Lost::Out) }
    }
}

/// `path` with the names macOS guards in the case [`fs_probe::tcc_scope`]
/// knows them by.
fn cased(path: &Path, home: &Path) -> PathBuf {
    let parts: Vec<Component> = path.components().collect();
    let rest = |from: usize| parts[from.min(parts.len())..].iter().collect::<PathBuf>();
    let is = |at: usize, name: &str| parts.get(at).is_some_and(|part| part.as_os_str().eq_ignore_ascii_case(name));
    if is(1, "Volumes") {
        return Path::new("/Volumes").join(rest(2));
    }
    let depth = home.components().count();
    match ["Documents", "Desktop", "Downloads", "Library"].into_iter().find(|name| is(depth, name)) {
        Some(name) if under(path, home) => home.join(name).join(rest(depth + 1)),
        _ => path.to_owned(),
    }
}

/// One step along a path.
enum Step {
    /// A Windows drive.
    Start(PathBuf),
    Root,
    Up,
    Into(OsString),
}

/// Puts `path`'s steps before those `left`, its first on top. None for a
/// path on another machine.
fn push_steps(left: &mut Vec<Step>, path: &Path) -> Option<()> {
    if !on_a_drive(path) {
        return None;
    }
    left.extend(path.components().rev().filter_map(|part| match part {
        Component::Prefix(prefix) => Some(Step::Start(PathBuf::from(prefix.as_os_str()))),
        Component::RootDir => Some(Step::Root),
        Component::CurDir => None,
        Component::ParentDir => Some(Step::Up),
        Component::Normal(name) => Some(Step::Into(name.to_owned())),
    }));
    Some(())
}

/// Whether a path is on this machine as far as its name says: on Windows
/// under a drive's letter, where it starts anywhere.
fn on_a_drive(path: &Path) -> bool {
    match path.components().next() {
        Some(Component::Prefix(prefix)) => matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)),
        _ => true,
    }
}

/// A folder that may hold a harness's sessions.
struct Candidate {
    folder: PathBuf,
    via: Option<String>,
    label: Option<&'static str>,
    /// Said with no session in it too: importing the harness follows it from
    /// then on.
    even_empty: bool,
}

/// Which harness a rule is for: one kept under homes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Homes {
    Claude,
    Codex,
}

impl Homes {
    /// The folders of sessions in one of its homes.
    fn folders(self, home: &Path, via: Option<String>) -> Vec<Candidate> {
        let folder = |name: &str, label: Option<&'static str>| Candidate { folder: home.join(name), via: via.clone(), label, even_empty: label.is_some() };
        match self {
            Homes::Claude => vec![folder("projects", None)],
            Homes::Codex => vec![folder("sessions", None), folder(ARCHIVE, Some("archive"))],
        }
    }
}

/// What a look found.
#[derive(Debug, Default)]
pub(crate) struct Found {
    /// By harness, as asked.
    pub(crate) sessions: HashMap<String, Vec<FolderFound>>,
    pub(crate) apps: Vec<String>,
}

/// A look as it goes: the machine, what is closed to it, and when it ends.
struct Look<'a> {
    machine: &'a Machine,
    guard: Arc<Guard>,
    until: Instant,
}

/// Looks for the sessions of each harness `asked` (with its shape) in the
/// folders besides its own, and for the apps that run them. It waits on the
/// disk: off the async workers.
pub(crate) fn look(sessions: &Sessions, machine: &Machine, asked: &[(String, SessionShape)]) -> Found {
    if !machine.home.is_absolute() {
        return Found::default();
    }
    let until = Instant::now() + machine.look_wait;
    let (home, data) = (machine.home.clone(), machine.data.clone());
    let orca = machine.orca();
    let mut found = Found { apps: apps_here(machine, until), ..Found::default() };
    let Some((guard, data)) = bounded(&machine.home, until, machine.root_wait, move || (Guard::new(&home, &orca), std::fs::canonicalize(&data).unwrap_or(data))) else {
        return found;
    };
    let look = Look { machine, guard: Arc::new(guard), until };
    let harness = |name: &str| pill_proto::api::harness_id(name);
    let t3 = if asked.iter().any(|(name, _)| matches!(harness(name).as_str(), "claude-code" | "codex")) { look.t3_homes() } else { T3Homes::default() };
    for (name, shape) in asked.iter().filter(|(_, shape)| shape.commands.is_none()) {
        let own = own_folders(shape);
        let candidates = match harness(name).as_str() {
            "claude-code" => look.claude(&t3),
            "codex" => look.codex(&own, &t3),
            "antigravity" => look.antigravity(&own),
            "pi" => look.pi(),
            _ => continue,
        };
        let kept = look.kept(sessions, name, shape, &own, &data, candidates);
        if !kept.is_empty() {
            found.sessions.insert(name.clone(), kept);
        }
    }
    found
}

/// The apps that are here, in their order. Each is looked for beside the
/// others and waited for by itself, so one whose folder hangs costs the look
/// one wait and itself alone.
fn apps_here(machine: &Machine, until: Instant) -> Vec<String> {
    let apps = machine.apps();
    let shown: Arc<Vec<PathBuf>> = Arc::new(apps.iter().flat_map(|(_, folders)| folders.clone()).collect());
    std::thread::scope(|scope| {
        let looks: Vec<_> = apps
            .into_iter()
            .map(|(name, folders)| {
                let (home, shown, there, wait) = (machine.home.clone(), shown.clone(), machine.there.clone(), machine.root_wait);
                let here = move || {
                    let first = folders.first()?.clone();
                    bounded(&first, until, wait, move || {
                        let guard = Guard::new(&home, &shown);
                        folders.iter().any(|folder| guard.resolve(folder).is_some_and(|real| there(&real)))
                    })
                };
                (name, scope.spawn(here))
            })
            .collect();
        looks.into_iter().filter_map(|(name, here)| (here.join().ok()? == Some(true)).then(|| name.to_owned())).collect()
    })
}

/// Runs `op`, a read of `path`, off this thread for at most `most` and never
/// past `until`. Its key does not name the path, which may be from another
/// app's settings and could else be logged.
fn bounded<T: Send + 'static>(path: &Path, until: Instant, most: Duration, op: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let wait = until.saturating_duration_since(Instant::now()).min(most);
    if wait.is_zero() {
        return None;
    }
    // A test hears what is logged on the read's thread too.
    #[cfg(test)]
    let op = {
        let log = tracing::dispatcher::get_default(Clone::clone);
        move || tracing::dispatcher::with_default(&log, op)
    };
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    fs_probe::probe_bounded(format!("/pill-session-roots/{:016x}", hasher.finish()), wait, op).ok()
}

impl Look<'_> {
    fn bounded<T: Send + 'static>(&self, path: &Path, op: impl FnOnce(&Guard) -> T + Send + 'static) -> Option<T> {
        let guard = self.guard.clone();
        bounded(path, self.until, self.machine.root_wait, move || op(&guard))
    }

    fn claude(&self, t3: &T3Homes) -> Vec<Candidate> {
        let mut found = Homes::Claude.folders(&self.machine.home.join(".config/claude"), None);
        found.extend(self.homes(Homes::Claude, ".claude", &t3.claude, "CLAUDE_CONFIG_DIR"));
        found
    }

    fn codex(&self, own: &[PathBuf], t3: &T3Homes) -> Vec<Candidate> {
        let own = own.first().map(|own| Candidate { folder: own.with_file_name(ARCHIVE), via: None, label: Some("archive"), even_empty: true });
        own.into_iter().chain(self.homes(Homes::Codex, ".codex", &t3.codex, "CODEX_HOME")).collect()
    }

    /// Whichever of its folders is not the one it has here.
    fn antigravity(&self, own: &[PathBuf]) -> Vec<Candidate> {
        let folders = own.to_vec();
        let Some(here) = own.first().and_then(|first| self.bounded(first, move |_| own_here(&folders))) else { return Vec::new() };
        let label = |folder: &Path| {
            let has = |name: &str| folder.components().any(|part| part.as_os_str() == name);
            if has("antigravity-acp") {
                Some("ACP")
            } else {
                has("antigravity-cli").then_some("CLI")
            }
        };
        own.iter().filter(|folder| **folder != here).map(|folder| Candidate { folder: folder.clone(), via: None, label: label(folder), even_empty: true }).collect()
    }

    fn pi(&self) -> Vec<Candidate> {
        let home = self.machine.var("PI_CODING_AGENT_DIR");
        home.map(|home| Candidate { folder: home.join("sessions"), via: self.shown(&home), label: None, even_empty: false }).into_iter().collect()
    }

    /// The homes of a harness besides `~/<name>`, with whose each is: of two
    /// rules that name one folder, the first says it.
    fn homes(&self, harness: Homes, name: &'static str, t3: &[String], variable: &str) -> Vec<Candidate> {
        let mut homes: Vec<(PathBuf, Option<String>)> = Vec::new();
        homes.extend(self.orca_homes(harness).into_iter().map(|home| (home, None)));
        homes.extend(self.beside(name).into_iter().map(|home| (home, None)));
        homes.extend(t3.iter().filter_map(|text| named(text, &self.machine.home, self.machine.os == Os::Windows)).take(HOMES_MOST).map(|home| (home, Some("T3 Code".to_owned()))));
        homes.extend(self.machine.var(variable).map(|home| (home, None)));
        let orca = self.machine.orca();
        homes
            .into_iter()
            .flat_map(|(home, via)| {
                let via = if orca.iter().any(|orca| under(&home, orca)) { Some("Orca".to_owned()) } else { via.or_else(|| self.shown(&home)) };
                harness.folders(&home, via)
            })
            .collect()
    }

    /// The homes Orca keeps for its accounts.
    fn orca_homes(&self, harness: Homes) -> Vec<PathBuf> {
        let mut homes = Vec::new();
        for orca in self.machine.orca() {
            let accounts: &[(&str, &str)] = match harness {
                Homes::Codex => {
                    homes.push(orca.join("codex-runtime-home/home"));
                    &[("codex-accounts", "home")]
                }
                Homes::Claude if orca.ends_with(".local/share/orca") => &[("claude-profiles", "home"), ("claude-accounts", "auth")],
                Homes::Claude => &[("claude-profiles", "home")],
            };
            for (folder, home) in accounts {
                homes.extend(self.folders_in(&orca.join(folder), |_| true).into_iter().map(|account| account.join(home)));
            }
        }
        homes
    }

    /// The folders beside `~/<name>` named after it: `~/.claude-work`,
    /// `~/.codex2`.
    fn beside(&self, name: &'static str) -> Vec<PathBuf> {
        self.folders_in(&self.machine.home, move |folder| {
            folder.strip_prefix(name).and_then(|rest| rest.chars().next()).is_some_and(|next| matches!(next, '-' | '_' | '.') || next.is_ascii_digit())
        })
    }

    /// The folders (and links) in `folder` whose names are `wanted`, by name.
    fn folders_in(&self, folder: &Path, wanted: impl Fn(&str) -> bool + Send + 'static) -> Vec<PathBuf> {
        let at = folder.to_owned();
        let names = self.bounded(folder, move |guard| {
            let entries = std::fs::read_dir(guard.resolve(&at)?).ok()?;
            let folders = entries.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_file()));
            let mut names: Vec<String> = folders.filter_map(|entry| entry.file_name().into_string().ok()).filter(|name| wanted(name)).collect();
            names.sort();
            names.truncate(HOMES_MOST);
            Some(names)
        });
        names.flatten().unwrap_or_default().into_iter().map(|name| folder.join(name)).collect()
    }

    /// A path from `~/` when it is under the home, with `/`; else as it is.
    /// None for one that is no text.
    fn tilde(&self, path: &Path) -> Option<String> {
        let Ok(rest) = path.strip_prefix(&self.machine.home) else { return path.to_str().map(str::to_owned) };
        let parts: Option<Vec<&str>> = rest.components().map(|part| part.as_os_str().to_str()).collect();
        Some(format!("~/{}", parts?.join("/")))
    }

    /// A home as a person is shown it.
    fn shown(&self, home: &Path) -> Option<String> {
        let whole = self.tilde(home)?;
        if whole.chars().count() <= SHOWN_MOST {
            return Some(whole);
        }
        Some(format!("…/{}", home.file_name()?.to_str()?))
    }

    /// Those of `candidates` that are there, each folder once and none of
    /// them the harness's own, with the sessions in each counted.
    fn kept(&self, sessions: &Sessions, harness: &str, shape: &SessionShape, own: &[PathBuf], data: &Path, candidates: Vec<Candidate>) -> Vec<FolderFound> {
        let mut kept = Vec::new();
        let folders = own.to_vec();
        let mut seen: HashSet<PathBuf> = own.first().and_then(|first| self.bounded(first, move |guard| guard.resolve(&own_here(&folders)))).flatten().into_iter().collect();
        // Why one is left out, never which: its path may be from another
        // app's settings.
        let left_out = |why: &str| tracing::info!(harness, why, "a folder of past sessions is not offered");
        for candidate in candidates {
            if kept.len() == FOLDERS_MOST {
                left_out("there are more than are offered");
                break;
            }
            if Instant::now() >= self.until {
                left_out("the look ran out of time before it and any after it");
                break;
            }
            let Some(sent) = self.tilde(&candidate.folder) else { continue };
            let folder = candidate.folder.clone();
            let Some(real) = self.bounded(&candidate.folder, move |guard| guard.resolve(&folder).filter(|real| real.is_dir())) else {
                left_out(LATE);
                continue;
            };
            let Some(real) = real.filter(|real| !real.starts_with(data)) else { continue };
            if !seen.insert(real.clone()) {
                continue;
            }
            let (open, at) = (self.machine.open.clone(), real.clone());
            match self.bounded(&candidate.folder, move |_| open(&at).is_ok()) {
                Some(true) => {}
                Some(false) => {
                    left_out("it does not open");
                    continue;
                }
                None => {
                    left_out(LATE);
                    continue;
                }
            }
            // As the node reads it once it is a source.
            let root = expand(&sent);
            let by_rules = match sessions.takes_extra_rules(&root) {
                Ok(by_rules) => by_rules,
                // Not known to be new: noted as new, one the person had
                // already would lose sessions.
                Err(err) => {
                    tracing::warn!(harness, error = %err, "whether a folder of past sessions is a source already could not be read, so it is not offered");
                    continue;
                }
            };
            let (count, bytes, newest) = match self.count(sessions, harness, shape, own, &root, &real, by_rules) {
                Ok(counted) => counted,
                Err(why) => {
                    left_out(why);
                    continue;
                }
            };
            if count == 0 && !candidate.even_empty {
                continue;
            }
            // Noted only where it was counted by the rules: noting a source the
            // person had already would hold it to them, and drop sessions.
            if by_rules && let Err(err) = sessions.offered(&root) {
                tracing::warn!(harness, error = %err, "a folder of past sessions could not be noted, so is not offered");
                continue;
            }
            kept.push(FolderFound { folder: sent, exists: true, count, bytes, newest, unreadable: None, via: candidate.via, label: candidate.label.map(str::to_owned) });
        }
        kept
    }

    /// The sessions in `root`, counted as its source would read them:
    /// `by_rules`, or as a source from before it. Those in `real` are, where
    /// `root` was found to lead: what its name leads to since is not followed.
    /// Else why not, in words that name no path.
    #[allow(clippy::too_many_arguments)]
    fn count(&self, sessions: &Sessions, harness: &str, shape: &SessionShape, own: &[PathBuf], root: &Path, real: &Path, by_rules: bool) -> Result<(u64, u64, Option<i64>), &'static str> {
        let (name, own, at) = (harness.to_owned(), own.to_vec(), real.to_owned());
        // By the name it goes by, as its source is.
        let (shape, archive) = (shape_in(harness, shape.clone(), root), is_archive(harness, root));
        let placed = sessions.placed();
        let until = self.until.min(Instant::now() + self.machine.root_wait);
        let counted = self.bounded(root, move |guard| {
            // Still itself: no step of it became a link meanwhile.
            if guard.resolve(&at).as_ref() != Some(&at) {
                return None;
            }
            let extra = by_rules.then(|| Extra::new(&name, &own, &at, archive, guard.clone()));
            count_extra(&shape, &at, &placed, extra.as_ref(), until).ok()
        });
        match counted {
            Some(Some(counted)) => Ok(counted),
            Some(None) if Instant::now() < until => Err("it could not be read"),
            _ => Err(LATE),
        }
    }

    /// The homes T3 Code's settings name.
    fn t3_homes(&self) -> T3Homes {
        let usual = self.machine.home.join(".t3");
        let folders = std::iter::once(usual).chain(self.machine.var("T3CODE_HOME"));
        for file in folders.map(|folder| folder.join("userdata/settings.json")) {
            let at = file.clone();
            let read = self.bounded(&file, move |guard| {
                let real = guard.resolve(&at)?;
                // Never a pipe or a device, which may not end.
                if !std::fs::metadata(&real).ok()?.is_file() {
                    return None;
                }
                let mut text = Vec::new();
                std::fs::File::open(&real).ok()?.take(SETTINGS_MOST + 1).read_to_end(&mut text).ok()?;
                Some(text)
            });
            match read {
                Some(Some(text)) => return T3Homes::read(&text),
                Some(None) => {}
                None => return T3Homes::default(),
            }
        }
        T3Homes::default()
    }
}

/// The homes T3 Code's settings name for each harness, as written there.
#[derive(Default)]
struct T3Homes {
    claude: Vec<String>,
    codex: Vec<String>,
}

impl T3Homes {
    /// Takes the harnesses' homes from the settings and nothing else of them:
    /// they can hold keys. Why they could not be read is logged by its place
    /// alone, as the reader's own words may quote what is there.
    fn read(text: &[u8]) -> T3Homes {
        let mut homes = T3Homes::default();
        if text.len() as u64 > SETTINGS_MOST {
            return homes;
        }
        let settings: Value = match serde_json::from_slice(text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text)) {
            Ok(settings) => settings,
            Err(err) => {
                tracing::debug!(line = err.line(), column = err.column(), "T3 Code's settings are not JSON: no home is taken from them");
                return homes;
            }
        };
        let mut take = |driver: &str, home: Option<&Value>| {
            let Some(home) = home.and_then(Value::as_str).map(str::trim).filter(|home| !home.is_empty()) else { return };
            let homes = if driver == "codex" { &mut homes.codex } else { &mut homes.claude };
            if !homes.iter().any(|had| had == home) {
                homes.push(home.to_owned());
            }
        };
        for driver in ["codex", "claudeAgent"] {
            take(driver, settings.pointer(&format!("/providers/{driver}/homePath")));
        }
        for instance in settings.get("providerInstances").and_then(Value::as_object).into_iter().flat_map(|instances| instances.values()) {
            let (driver, variable) = match instance.get("driver").and_then(Value::as_str) {
                Some("codex") => ("codex", "CODEX_HOME"),
                Some("claudeAgent") => ("claudeAgent", "CLAUDE_CONFIG_DIR"),
                _ => continue,
            };
            take(driver, instance.pointer("/config/homePath"));
            for entry in instance.get("environment").and_then(Value::as_array).into_iter().flatten() {
                let open = matches!(entry.get("sensitive"), None | Some(Value::Null | Value::Bool(false)));
                if open && entry.get("name").and_then(Value::as_str) == Some(variable) {
                    take(driver, entry.get("value"));
                }
            }
        }
        homes
    }
}

#[cfg(test)]
mod tests;
