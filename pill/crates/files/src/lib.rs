//! Files on a node: a folder listed a page at a time, a file read a piece at
//! a time, and a folder searched for names or for contents, the way ripgrep
//! searches (`.gitignore`, `.ignore` and hidden files left out), with matches
//! streamed as they are found and a stop. Everything is built in: nothing has
//! to be installed, on Linux, macOS or Windows. A name search may be answered
//! by the system's own index where there is one that covers the folder
//! ([`index`]); the answer says which way it was found.
//!
//! Every path the hub names must lie inside one of the places it names with
//! it (`within`): the places the person or thread may read. Paths are
//! resolved first, so `..` and links cannot lead outside them. A member's
//! own read (`unrestricted`: [`list_unrestricted`], [`read_unrestricted`])
//! is the one exception: all the machines are his, so anything the node's
//! user may read is listed and read, with no `within` and no folder never
//! read. An agent's read is never one: held to [`Walls`], it reaches no key
//! nor login of the machine's user, by any name or link.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;

use pill_proto::node_files::{host_link_unsure, host_never_read, host_read, is_public_key_name, is_ssh_folder, HostRead};
use pill_proto::wire::{FileKind, FileMatch, FilePiece, FolderEntry, FolderPage, ListFolder, ReadFile, SearchEnd, SearchFiles, SearchWhat};

pub mod glob;
pub mod goto;
pub mod index;
pub mod lines;
pub mod ingest;
/// What a PDF says of itself (whole, encrypted, its pages), word for word
/// the engine's own check before it sends one natively (`zeron-harness`
/// includes this file). It lives here so `pill/` builds on its own.
pub mod pdf_facts;
pub mod recent;
pub mod reveal;
pub mod sniff;
pub mod volumes;
pub mod write;

/// A page of a folder, when the hub names no size, and at most.
const PAGE: usize = 500;
const PAGE_MOST: usize = 5_000;
/// A piece of a file, when the hub names no length, and at most.
const PIECE: u64 = 64 << 10;
const PIECE_MOST: u64 = 1 << 20;
/// Matches of a search, when the hub names no limit, and at most.
const MATCHES: u64 = 1_000;
const MATCHES_MOST: u64 = 100_000;
/// A line of a match, as it is sent, in characters.
const LINE_CHARS: usize = 500;
/// A file whose first bytes hold a zero byte is taken as binary and not
/// searched, as ripgrep does.
const BINARY_PROBE: usize = 8 << 10;
/// A file larger than this is never read whole for a contents search
/// (passed over, its name still found by a name search): a log of
/// gigabytes, a disk image, a database.
pub const SEARCH_FILE_MOST: u64 = 16 << 20;
/// A buffer grown past this for one large file is let go after it, so a
/// walk never holds that much per thread for the files after it.
const SEARCH_BUFFER_KEPT: usize = 1 << 20;

/// The places a request may read: each resolved, with links followed. A
/// thread's own folder (the one its node gave it, inside the node's state)
/// is one of them for a read that names the thread, and so is a place the
/// hub names inside a thread's own folder (`~/.pill/node/threads/<thread>`)
/// once the node finds it inside the folder it gave that thread.
pub struct Places {
    roots: Vec<PathBuf>,
    /// Places inside Pill's state read all the same, each with the thread's
    /// own folder it lies in: a place inside one is read there alone, and
    /// never a folder or file inside the thread's that holds secrets.
    owns: Vec<(PathBuf, PathBuf)>,
}

impl Places {
    pub fn of(within: &[String]) -> Result<Self, String> {
        Self::in_state(within, None, None)
    }

    /// As [`Places::of`], with a thread's own folder. It lies inside Pill's
    /// own state, which is never read, and is read all the same: only that
    /// folder, after links are followed, and never a folder or file inside it
    /// that holds secrets.
    pub fn with_own(within: &[String], own: Option<&Path>) -> Result<Self, String> {
        Self::in_state(within, own, None)
    }

    /// As [`Places::with_own`], where `threads` is the node's own `threads`
    /// folder (`<node data>/threads`). A place the hub names inside a
    /// thread's own folder (`~/.pill/node/threads/<thread>/...`,
    /// [`pill_proto::thread_workspace_of`]) is read only when, links
    /// followed, it lies inside the folder this node gave that thread
    /// (`<threads>/<thread>`, one folder straight inside `threads`), and
    /// nothing between that folder and it holds secrets; else it is no
    /// place at all, never one read by where its links lead. A place that
    /// is otherwise Pill's state, or holds secrets, is no place either.
    pub fn in_state(within: &[String], own: Option<&Path>, threads: Option<&Path>) -> Result<Self, String> {
        let mut owns: Vec<(PathBuf, PathBuf)> = Vec::new();
        if let Some(own) = own.and_then(|own| std::fs::canonicalize(own).ok()) {
            owns.push((own.clone(), own));
        }
        let threads = threads.and_then(|threads| std::fs::canonicalize(threads).ok());
        let mut roots: Vec<PathBuf> = Vec::new();
        for place in within {
            if let Some(thread) = pill_proto::thread_workspace_of(place) {
                if let Some(found) = threads.as_deref().and_then(|threads| thread_place(threads, &thread, &expand(place))) {
                    if !owns.contains(&found) {
                        owns.push(found);
                    }
                }
                continue;
            }
            roots.extend(allowed_root(place));
        }
        if roots.is_empty() && owns.is_empty() {
            return Err(if within.is_empty() { "the request names no place it may read".into() } else { "none of the places it may read is on this machine".into() });
        }
        Ok(Places { roots, owns })
    }

    /// `path`, resolved, when it lies inside one of the places and is not
    /// one that is never read ([`denied`]).
    pub fn inside(&self, path: &str) -> Result<PathBuf, String> {
        self.inside_under(path).map(|(_, resolved)| resolved)
    }

    /// As [`Places::inside`], with the place (resolved) it lies inside: the
    /// outermost one that holds it. A file is then opened a folder at a time
    /// ([`open_file_under`]), so nothing swapped along the way since it was
    /// resolved leads anywhere else.
    fn inside_under(&self, path: &str) -> Result<(PathBuf, PathBuf), String> {
        let expanded = expand(path);
        // On Windows, held to what Windows opens as written before it
        // resolves it: resolving drops a `::$DATA` or a trailing dot unseen.
        #[cfg(windows)]
        if pill_platform::sealed_root::check_windows_input(&expanded).is_err() {
            return Err(format!("{path} is not inside a place this request may read"));
        }
        let resolved = std::fs::canonicalize(&expanded).map_err(|err| os_failed(path, err))?;
        if let Some(secret) = self.in_own(&resolved) {
            if secret {
                return Err(format!("{path} holds keys or logins, and is never read"));
            }
            let place = self.owns.iter().filter(|(place, _)| resolved.starts_with(place)).map(|(place, _)| place).min_by_key(|place| place.components().count());
            return match place {
                Some(place) => Ok((place.clone(), resolved)),
                None => Err(format!("{path} is not inside a place this request may read")),
            };
        }
        let Some(root) = self.roots.iter().filter(|root| resolved.starts_with(root)).min_by_key(|root| root.components().count()) else {
            return Err(format!("{path} is not inside a place this request may read"));
        };
        if denied(&resolved) {
            return Err(format!("{path} holds keys, logins or Pill's own state, and is never read"));
        }
        Ok((root.clone(), resolved))
    }

    /// Whether `path` (resolved, or a name in a resolved folder) lies inside
    /// one of the places inside a thread's own folder, and if so whether it
    /// holds secrets there.
    fn in_own(&self, path: &Path) -> Option<bool> {
        let (_, own) = self.owns.iter().find(|(place, _)| path.starts_with(place))?;
        let rest = path.strip_prefix(own).ok()?;
        Some(pill_proto::path_is_secret(&rest.to_string_lossy().replace('\\', "/")))
    }

    /// Whether `resolved` (links followed) lies inside one of the places
    /// and is not one that is never read, as [`Places::inside`] takes it.
    pub fn holds(&self, resolved: &Path) -> bool {
        match self.in_own(resolved) {
            Some(secret) => !secret,
            None => self.roots.iter().any(|root| resolved.starts_with(root)) && !denied(resolved),
        }
    }

    /// Whether a name in a folder this read may list is left out: as
    /// [`denied`] says, or inside a thread's own folder, only one that holds
    /// secrets there.
    fn hides(&self, path: &Path) -> bool {
        match self.in_own(path) {
            Some(secret) => secret,
            None => denied(path),
        }
    }
}

/// A place the hub names (never one inside a thread's own folder), resolved:
/// none when it is not there or holds secrets, as named or where its links
/// lead, nor when a link in it leads to a folder far wider than the one
/// named: a whole machine, a home or system folder
/// ([`pill_proto::too_broad`]), a whole volume, or one that holds this
/// user's home.
pub fn allowed_root(place: &str) -> Option<PathBuf> {
    let named = pill_proto::normal_path(&place.replace('\\', "/")).unwrap_or_default();
    if pill_proto::path_is_secret(&named) {
        return None;
    }
    let as_named = expand(place);
    let root = std::fs::canonicalize(&as_named).ok()?;
    let leads = shown_path(root.clone()).to_string_lossy().replace('\\', "/");
    if pill_proto::path_is_secret(&leads) {
        return None;
    }
    let holds_home = || std::fs::canonicalize(expand("~")).is_ok_and(|home| home.starts_with(&root));
    if as_named != root && (far_wider(&named, &leads) || (!pill_proto::too_broad(&named) && holds_home())) {
        return None;
    }
    Some(root)
}

/// Whether a place named `named` whose links lead to `leads` leads to a
/// whole machine, a home or system folder, or a whole volume, when it did
/// not name one.
fn far_wider(named: &str, leads: &str) -> bool {
    use pill_proto::node_files::{too_broad, whole_volume};
    (too_broad(leads) && !too_broad(named)) || (whole_volume(leads) && !whole_volume(named) && !too_broad(named))
}

/// `place` (the home folder put in), resolved, with the folder `thread` was
/// given in `threads` (resolved): when that is one folder straight inside
/// `threads`, `place` lies inside it once links are followed, and nothing
/// between them holds secrets. Never `threads` itself, another thread's
/// folder, or anything a link leads to outside it.
fn thread_place(threads: &Path, thread: &str, place: &Path) -> Option<(PathBuf, PathBuf)> {
    if thread.is_empty() || thread.contains(['/', '\\']) || thread == "." || thread == ".." {
        return None;
    }
    let own = std::fs::canonicalize(threads.join(thread)).ok()?;
    // That thread's own folder by its own name: never one that is a link to
    // another thread's (`<threads>/<a>` to `<threads>/<b>`).
    if own.parent() != Some(threads) || own.file_name() != Some(std::ffi::OsStr::new(thread)) || !own.is_dir() {
        return None;
    }
    let resolved = std::fs::canonicalize(place).ok()?;
    let rest = resolved.strip_prefix(&own).ok()?;
    if pill_proto::path_is_secret(&rest.to_string_lossy().replace('\\', "/")) {
        return None;
    }
    Some((resolved, own))
}

/// Where `install.sh` keeps a hub's data on a Mac when it runs as root
/// ([`INSTALL_HUB_ROOT`] elsewhere; `~/.local/share/pill-hub` for a user).
pub const INSTALL_HUB_MAC: &str = "/Library/Application Support/Pill/hub";
/// Where `install.sh` keeps a hub's data when it runs as root, but on a
/// Mac ([`INSTALL_HUB_MAC`]).
pub const INSTALL_HUB_ROOT: &str = "/var/lib/pill-hub";

/// The folders an environment variable naming one of Pill's (`raw`,
/// `PILL_HUB_DATA`, `PILL_NODE_DATA`) may mean, `.` parts taken out: as
/// written, always; and when it starts `~` and nothing is there as written,
/// the home folder's too ([`expand`]: a service file keeps `~/` as written).
/// A `~` folder that is there as written is that folder alone, never the
/// home folder's of the same name.
pub fn named_dirs(raw: &std::ffi::OsStr) -> Vec<PathBuf> {
    let text = raw.to_string_lossy();
    named_dirs_with(raw, text.starts_with('~').then(|| expand(&text)), |path| path.exists())
}

/// [`named_dirs`], with the home folder's reading given (`expanded`) and
/// whether a path is there (`there`).
fn named_dirs_with(raw: &std::ffi::OsStr, expanded: Option<PathBuf>, there: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let plain = |path: &Path| -> PathBuf { path.components().filter(|part| *part != Component::CurDir).collect() };
    let literal = plain(Path::new(raw));
    let mut out = vec![literal.clone()];
    if let Some(expanded) = expanded.map(|path| plain(&path)).filter(|path| *path != literal && !path.as_os_str().is_empty()) {
        if !there(&literal) {
            out.push(expanded);
        }
    }
    out
}

/// Folders never read, listed or searched, whatever a request may read:
/// keys, cloud logins and the harnesses' and Git's sign-ins under the home
/// folder, Pill's own `~/.pill`, the keychains, the
/// system's password files, and Pill's own state (the hub's and the
/// node's folders, `PILL_HUB_DATA` and `PILL_NODE_DATA` with a `~/` taken
/// as the home folder, and where `install.sh` puts a hub's:
/// `~/.local/share/pill-hub`, [`INSTALL_HUB_MAC`]). Each as given
/// and as resolved, since links (`/etc` to `/private/etc`) lead there too.
fn never_read() -> &'static [PathBuf] {
    static NEVER: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    NEVER.get_or_init(|| {
        let home = expand("~");
        let mut out: Vec<PathBuf> = Vec::new();
        let mut add = |path: PathBuf| {
            if path.as_os_str().is_empty() {
                return;
            }
            if let Ok(resolved) = std::fs::canonicalize(&path) {
                if !out.contains(&resolved) {
                    out.push(resolved);
                }
            }
            if !out.contains(&path) {
                out.push(path);
            }
        };
        if !home.as_os_str().is_empty() {
            for rest in [
                ".ssh",
                ".gnupg",
                ".aws",
                ".kube",
                ".docker",
                ".pill",
                ".config/gcloud",
                ".config/gh",
                ".config/glab-cli",
                ".local/share/pill",
                ".local/share/pill-hub",
                ".local/share/dev.pill.app",
                ".local/share/opencode/auth.json",
                ".codex/auth.json",
                ".claude/.credentials.json",
                ".gemini/oauth_creds.json",
                ".netrc",
                ".git-credentials",
                ".npmrc",
                "Library/Keychains",
                "Library/Application Support/pill",
                "Library/Application Support/dev.pill.app",
            ] {
                add(rest.split('/').fold(home.clone(), |path, part| path.join(part)));
            }
        }
        for file in ["/etc/shadow", "/etc/gshadow", "/etc/sudoers", "/etc/sudoers.d", "/etc/master.passwd", "/Library/Keychains", INSTALL_HUB_MAC, INSTALL_HUB_ROOT] {
            add(PathBuf::from(file));
        }
        for name in ["PILL_HUB_DATA", "PILL_NODE_DATA"] {
            if let Some(raw) = std::env::var_os(name).filter(|dir| !dir.is_empty()) {
                // As written, and a `~/` the environment kept as written (a
                // service file does not expand it) as the home folder's.
                for dir in named_dirs(&raw) {
                    // A folder the system shares with everything (the
                    // temporary one, the home folder) is not Pill's alone to
                    // close off.
                    let shared = dir == std::env::temp_dir() || std::fs::canonicalize(&dir).ok() == std::fs::canonicalize(std::env::temp_dir()).ok() || dir == home || dir.parent().is_none();
                    if !shared {
                        add(dir);
                    }
                }
            }
        }
        out
    })
}

/// How long where a link leads is given to resolve before the link is left
/// out as one that may lead to a secret: a link into a network share that
/// no longer answers never holds a walk or a look up.
pub const LINK_WAIT: std::time::Duration = std::time::Duration::from_millis(250);

/// Whether `path`, a link, leads somewhere never read: a secret, or a
/// folder Pill keeps to itself ([`denied`]). A link that leads nowhere
/// leads to nothing. As [`leads_to_secret_in`], in no thread's own folder.
pub fn leads_to_secret(path: &Path) -> bool {
    leads_to_secret_in(path, None)
}

/// Whether `link` leads somewhere never read, where `own` is the thread's
/// own folder the link lies in, if it lies in one: there a link that leads
/// elsewhere inside that same folder is read as what it leads to is (only
/// one that holds secrets there is left out), though the folder is inside
/// Pill's own state; a link from it to anywhere else is held to [`denied`].
///
/// The link itself is read first (`read_link`, in its own folder: never
/// where it leads), and what it names, worked out as written
/// ([`goto::lexical`]), left out at once when that is a secret. Only then is
/// it resolved, links along the way followed, on a look of its own given
/// [`LINK_WAIT`]: one look at a time for each drive it names (or, for one
/// that names a place inside `own`, for that thread's folder alone), so a
/// share that never answers holds one thread, never the walk. A link whose
/// look does not answer in time, or for which no thread could be made, is
/// left out, as one that may lead to a secret.
pub fn leads_to_secret_in(link: &Path, own: Option<&Path>) -> bool {
    leads_to_secret_via(link, own, link_looks(), LINK_WAIT, Arc::new(canonical))
}

/// How where a link leads is resolved, links followed: [`canonical`].
type Resolve = Arc<dyn Fn(&Path) -> std::io::Result<PathBuf> + Send + Sync>;

/// The looks at where links lead going on, one for each drive at a time.
fn link_looks() -> &'static Arc<volumes::Inflight> {
    static LOOKS: std::sync::OnceLock<Arc<volumes::Inflight>> = std::sync::OnceLock::new();
    LOOKS.get_or_init(Arc::default)
}

/// [`leads_to_secret_in`], with the looks, the wait and the resolving given
/// (for a test, one that never answers).
fn leads_to_secret_via(link: &Path, own: Option<&Path>, looks: &Arc<volumes::Inflight>, wait: std::time::Duration, resolve: Resolve) -> bool {
    // The thread's own folder, resolved first and as named when that is
    // another path: the node's own, so never on a drive that does not
    // answer. Both are needed where it is reached through a link (`/var` to
    // `/private/var`): what a link names is matched as named, where it leads
    // as resolved.
    let mut owns: Vec<PathBuf> = Vec::new();
    if let Some(own) = own {
        if let Ok(resolved) = canonical(own) {
            owns.push(resolved);
        }
        if !owns.iter().any(|had| had == own) {
            owns.push(own.to_path_buf());
        }
    }
    leads_via(link, &owns, looks, wait, resolve, &|to| leads_into_secret(to, &owns))
}

/// Whether `link` leads somewhere `secret` says is one, as it is named or
/// as it resolves within `wait`: how [`leads_to_secret_in`] and an agent's
/// listing ([`Walls::hides_open_entry`]) both look at one. `owns`: the
/// thread's own folder it lies in, if it lies in one.
fn leads_via(link: &Path, owns: &[PathBuf], looks: &Arc<volumes::Inflight>, wait: std::time::Duration, resolve: Resolve, secret: &dyn Fn(&Path) -> bool) -> bool {
    // Not a link (any more): it leads nowhere a link could.
    let Ok(target) = std::fs::read_link(link) else { return false };
    let named = goto::lexical(&link.parent().unwrap_or(Path::new("")).join(target));
    // What it names as written is only ever a reason to leave it out: where
    // it truly leads, links along the way followed, is what lets it in.
    if secret(&named) {
        return true;
    }
    // One look at a time for each drive, and for each thread's own folder
    // on its own: a link inside a thread's folder never waits on the home
    // folder's drive (which holds every thread's folder), and a link there
    // that does not answer never holds up the home folder or another thread.
    let drive = match owns.first() {
        Some(own) if owns.iter().any(|had| named.starts_with(had)) => own.clone(),
        _ => goto::drive_of(&named),
    };
    let began = Instant::now();
    loop {
        let (resolve, at) = (resolve.clone(), link.to_path_buf());
        match looks.start_named(&drive, "pill-link-look", move || resolve(&at)) {
            volumes::Start::Started(got) => {
                return match got.recv_timeout(wait.saturating_sub(began.elapsed())) {
                    Ok(Ok(to)) => secret(&to),
                    // Leads nowhere: nothing is read through it.
                    Ok(Err(_)) => false,
                    // No answer in time: left out, as one that may lead to a secret.
                    Err(_) => true,
                };
            }
            // A look at that drive goes on. One gone on past the wait is a
            // drive that does not answer: the link is left out at once, with
            // no new look. Else that look ends soon, and this one is tried
            // again.
            volumes::Start::Busy(since) => {
                if began.elapsed() >= wait || since.elapsed() >= wait {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            // No thread for a look: left out at once, never waited on.
            volumes::Start::Failed => return true,
        }
    }
}

/// Whether a link that leads to `to` leads somewhere never read: a name
/// that holds secrets, or inside the thread's own folder (one of `owns`, as
/// named or resolved) a folder or file that holds secrets there, or
/// anywhere else what [`denied`] says.
fn leads_into_secret(to: &Path, owns: &[PathBuf]) -> bool {
    if to.file_name().is_some_and(|name| recent::secret_name(&name.to_string_lossy())) {
        return true;
    }
    match owns.iter().find_map(|own| to.strip_prefix(own).ok()) {
        Some(rest) => pill_proto::path_is_secret(&rest.to_string_lossy().replace('\\', "/")),
        None => denied(to),
    }
}

/// Whether a resolved path is never read: inside one of [`never_read`],
/// or with a folder or file that holds secrets anywhere along it (a
/// `.ssh`, a keychain, a `.netrc`, a home folder's `.pill`), as
/// `pill_proto::path_is_secret` says. A `.pill` inside a project's folder
/// holds a thread's attachments, and is read like any other.
pub fn denied(resolved: &Path) -> bool {
    if never_read().iter().any(|never| resolved.starts_with(never)) {
        return true;
    }
    pill_proto::path_is_secret(&resolved.to_string_lossy().replace('\\', "/"))
}

/// Whether `resolved` is a folder that holds (at or below it) a folder
/// that is never read ([`denied`]'s own roots: keys, logins, Pill's own
/// state): one moved or deleted whole would take that out of its name.
pub fn holds_denied(resolved: &Path) -> bool {
    never_read().iter().any(|never| never.starts_with(resolved))
}

/// What the system said when a listing or a read failed: its kind and,
/// where it gave one, its own number. Kept as the failure happened, so why
/// can be told without looking at the path again; never set for a refusal
/// of Pill's own (a secret, a place the request may not read).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OsFailure {
    pub kind: std::io::ErrorKind,
    pub raw: Option<i32>,
}

impl OsFailure {
    pub fn of(err: &std::io::Error) -> Self {
        OsFailure { kind: err.kind(), raw: err.raw_os_error() }
    }
}

thread_local! {
    /// The system's failure behind the error the last listing or read on
    /// this thread gave, if it was the system's ([`with_failure`]).
    static FAILED: std::cell::Cell<Option<OsFailure>> = const { std::cell::Cell::new(None) };
}

/// A failure the system gave, said in words, and kept for [`with_failure`].
fn os_failed(shown: &str, err: std::io::Error) -> String {
    FAILED.with(|failed| failed.set(Some(OsFailure::of(&err))));
    format!("{shown}: {err}")
}

/// Runs a listing or a read and gives, beside its answer, the system's own
/// failure behind its error: none when it worked or when Pill itself
/// refused it.
pub fn with_failure<T>(run: impl FnOnce() -> T) -> (T, Option<OsFailure>) {
    FAILED.with(|failed| failed.set(None));
    let done = run();
    (done, FAILED.with(std::cell::Cell::take))
}

/// A resolved path as it is shown: on Windows without the `\\?\` (or
/// `\\?\UNC\`) a resolved path begins with.
pub fn shown_path(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path
}

/// `path` resolved, links followed, as it is shown ([`shown_path`]).
pub fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path).map(shown_path)
}

/// `~` at the start is the home folder.
pub fn expand(path: &str) -> PathBuf {
    let home = || std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
    if path == "~" {
        return home();
    }
    match path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        Some(rest) => home().join(rest),
        None => PathBuf::from(path),
    }
}

fn millis(time: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    time.ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|at| at.as_millis() as i64)
}

/// Now, in ms since the epoch.
pub(crate) fn now_millis() -> i64 {
    millis(Ok(std::time::SystemTime::now())).unwrap_or(0)
}

#[cfg(windows)]
fn hidden_by_system(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x2 != 0
}

#[cfg(not(windows))]
fn hidden_by_system(_meta: &std::fs::Metadata) -> bool {
    false
}

// --- a folder ------------------------------------------------------------------

/// One page of a folder, sorted by name.
pub fn list(order: &ListFolder) -> FolderPage {
    list_in(order, None)
}

/// As [`list`], on a node whose own `threads` folder is `threads`: a place
/// inside a thread's own folder is listed there ([`Places::in_state`]).
pub fn list_in(order: &ListFolder, threads: Option<&Path>) -> FolderPage {
    let mut page = FolderPage { id: order.id.clone(), path: order.path.clone(), ..FolderPage::default() };
    let listed = Places::in_state(&order.within, None, threads).and_then(|places| list_inner(order, &places));
    match listed {
        Ok((entries, after)) => {
            page.entries = entries;
            page.after = after;
        }
        Err(why) => page.error = Some(why),
    }
    page
}

fn list_inner(order: &ListFolder, places: &Places) -> Result<(Vec<FolderEntry>, Option<String>), String> {
    let folder = places.inside(&order.path)?;
    list_entries(&folder, order, |path| places.hides(path))
}

/// A page of `folder` (resolved), leaving out what `hides` says. Sorted
/// first and held to `hides` in order only until one more than the page
/// is kept, so a huge folder costs a look (an `lstat`) at the entries of
/// one page, never at all of them; what is left out still never names a
/// page or its `after`.
fn list_entries(folder: &Path, order: &ListFolder, hides: impl Fn(&Path) -> bool) -> Result<(Vec<FolderEntry>, Option<String>), String> {
    let limit = order.limit.map_or(PAGE, |limit| (limit as usize).clamp(1, PAGE_MOST));
    let mut all: Vec<(String, std::fs::DirEntry)> = std::fs::read_dir(folder)
        .map_err(|err| os_failed(&order.path, err))?
        .flatten()
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry))
        .filter(|(name, _)| order.after.as_ref().is_none_or(|after| name > after))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    let mut names: Vec<(String, std::fs::DirEntry)> = all.into_iter().filter(|(_, entry)| !hides(&entry.path())).take(limit + 1).collect();
    let more = names.len() > limit;
    names.truncate(limit);
    let entries: Vec<FolderEntry> = names.into_iter().map(|(name, entry)| entry_of(name, &entry.path())).collect();
    let after = more.then(|| entries.last().map(|entry| entry.name.clone())).flatten();
    Ok((entries, after))
}

/// A member's own listing (`order.unrestricted`): any folder the node's
/// user may read, `~` the home folder and `/` the top, with no `within` and
/// nothing left out: a dot file, a keys folder, Pill's own state are listed
/// like the rest, a dot file marked `hidden` for the client to show or not.
/// The page's `path` is the folder it resolved to (`~` says the home folder
/// on this machine). Never for an agent's read.
pub fn list_unrestricted(order: &ListFolder) -> FolderPage {
    list_unrestricted_walled(order, None)
}

/// As [`list_unrestricted`], for an agent's read held to sealed
/// compartments' `walls` ([`Walls`]): a folder inside a thread's own folder
/// it may not see is said to be missing, in the very words of one that is
/// not there, whatever path or link led to it; a listing of the node's
/// `threads` or `sandbox-packs` folder itself leaves out every thread's it
/// may not see, and a listing of any other folder every entry of Pill's
/// own data ([`Walls::hides_open_entry`]: `~/.pill` in the home folder),
/// before the page is cut, so no page and no `after` names one. `None`:
/// as [`list_unrestricted`].
pub fn list_unrestricted_walled(order: &ListFolder, walls: Option<&Walls>) -> FolderPage {
    list_held(order, walls, None)
}

/// As [`list_unrestricted_walled`], for an agent under fine-grained folder
/// access (`order.folders_only`): a folder that lies, links followed,
/// inside one of `order.within`, or inside `own` (the folder this node,
/// whose own `threads` folder is `threads`, gave the thread it is for), is
/// listed whole but for what holds secrets; any other names its folders
/// alone, the rest left out before the page is cut, so no `after` stops at
/// a file. A folder that holds keys, logins or Pill's own state is neither
/// listed nor named. The page says which it was
/// ([`FolderPage::folders_only`]).
pub fn list_folders_walled(order: &ListFolder, own: Option<&Path>, threads: Option<&Path>, walls: Option<&Walls>) -> FolderPage {
    list_held(order, walls, Some(Places::in_state(&order.within, own, threads).ok()))
}

/// What a listing under fine-grained folder access leaves out.
enum Named<'a> {
    /// Inside an allowed folder: what holds secrets.
    Whole(&'a Places),
    /// Anywhere else: all but folders, and a folder that holds secrets.
    Folders,
}

impl Named<'_> {
    fn hides(&self, path: &Path, folder: impl FnOnce() -> bool) -> bool {
        match self {
            Named::Whole(places) => places.hides(path),
            Named::Folders => !folder() || denied(path),
        }
    }
}

/// `allowed`: the places a fine-grained listing names whole (`Some(None)`:
/// none of them is on this machine); `None`, held to no such thing.
fn list_held(order: &ListFolder, walls: Option<&Walls>, allowed: Option<Option<Places>>) -> FolderPage {
    let mut page = FolderPage { id: order.id.clone(), path: order.path.clone(), ..FolderPage::default() };
    let listed = held_to_host(walls, &order.path, HostUse::List).and_then(|()| resolve_unrestricted(&order.path)).and_then(|folder| {
        let verdict = match walls {
            Some(walls) => {
                let verdict = walls.verdict(&folder, false, &order.path)?;
                walls.host_folder(&folder, &order.path, HostUse::List)?;
                Some(verdict)
            }
            None => None,
        };
        let named = match &allowed {
            None => None,
            Some(Some(places)) if places.holds(&folder) => Some(Named::Whole(places)),
            Some(_) if denied(&folder) => return Err(format!("{} holds keys, logins or Pill's own state, and is never read", order.path)),
            Some(_) => Some(Named::Folders),
        };
        page.folders_only = named.as_ref().map(|named| matches!(named, Named::Folders));
        if !folder.is_dir() {
            return Err(format!("{} is not a folder", order.path));
        }
        let glob = order.glob.as_deref().filter(|glob| !glob.trim().is_empty()).map(glob::Glob::new).transpose()?;
        if order.depth.unwrap_or(1) > 1 {
            let root_parent = verdict == Some(Verdict::ThreadsParent);
            return Ok((folder.clone(), list_tree(&folder, order, walls, glob.as_ref(), root_parent, named.as_ref())?));
        }
        // Held to the walls entry by entry, before the page is cut: in a
        // `threads` folder every thread's it may not see, and in any other
        // folder Pill's own data (`~/.pill`, a node's state, a hub's)
        // listed beside the user's, by name or (on Unix) by what it really
        // is, a hard link to a record file too. Its glob first, so an entry
        // it does not match is never looked at.
        let hides = |path: &Path| {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            if glob.as_ref().is_some_and(|glob| !glob.matches(&name)) {
                return true;
            }
            if named.as_ref().is_some_and(|named| named.hides(path, || path.symlink_metadata().is_ok_and(|meta| meta.is_dir()))) {
                return true;
            }
            match (walls, verdict) {
                (Some(walls), Some(Verdict::ThreadsParent)) => walls.hides_entry(&name) || walls.is_walled_identity(path),
                (Some(walls), Some(Verdict::Open)) => walls.hides_open_entry(path),
                _ => false,
            }
        };
        let (entries, after) = list_entries(&folder, order, hides)?;
        Ok((folder, (entries, after, false)))
    });
    match listed {
        Ok((folder, (entries, after, truncated))) => {
            page.path = folder.to_string_lossy().into_owned();
            page.entries = entries;
            page.after = after;
            page.truncated = truncated.then_some(true);
        }
        Err(why) => page.error = Some(why),
    }
    page
}

/// Folders a listing more than one level deep never goes into unless it
/// is asked to (`include_ignored`): a repository's history, its
/// dependencies and what its builds made.
pub const NOISY_FOLDERS: [&str; 7] = [".git", "node_modules", "target", ".next", "dist", "build", "__pycache__"];
/// The most entries a listing more than one level deep looks at before it
/// stops and says it was cut short.
const TREE_SEEN_MOST: usize = 50_000;

/// A listing of `folder` (resolved, its walls already looked at) a few
/// levels deep ([`ListFolder::depth`], at most 5): every entry named by its
/// path from `folder` with `/`, sorted by it, a page cut by `after` and
/// `limit` as a folder's is. Below the first level no dot name (unless
/// `include_hidden`) and nothing inside a noisy folder ([`NOISY_FOLDERS`],
/// unless `include_ignored`); dot names are left out of the first level
/// too unless asked for. A link is listed, never followed. Held to `walls`
/// at every folder on the way: one walled is left out with all it holds.
/// `glob` keeps the entries it matches; folders are gone into all the same.
/// What `named` leaves out is neither named nor gone into.
fn list_tree(folder: &Path, order: &ListFolder, walls: Option<&Walls>, glob: Option<&glob::Glob>, root_parent: bool, named: Option<&Named<'_>>) -> Result<(Vec<FolderEntry>, Option<String>, bool), String> {
    let depth = order.depth.unwrap_or(1).clamp(1, pill_proto::NODE_TREE_DEPTH_MOST) as usize;
    let limit = order.limit.map_or(pill_proto::NODE_TREE_LIMIT as usize, |limit| (limit as usize).clamp(1, pill_proto::NODE_LIST_MOST as usize));
    let hidden_too = order.include_hidden.unwrap_or(false);
    let noisy_too = order.include_ignored.unwrap_or(false);
    let mut found: Vec<FolderEntry> = Vec::new();
    let mut seen = 0usize;
    let mut cut = false;
    // Each folder to list, and whether the walls make a `threads` folder of
    // it (by what it is, whatever its name): no file straight inside one is
    // any thread's own, so none is named.
    let mut folders: Vec<(PathBuf, String, usize, bool)> = vec![(folder.to_path_buf(), String::new(), 1, root_parent)];
    'walk: while let Some((dir, prefix, level, in_parent)) = folders.pop() {
        let read = match std::fs::read_dir(&dir) {
            Ok(read) => read,
            // The folder asked for itself must be read; one below it that
            // cannot be is passed over, as a listing of it would fail alone.
            Err(err) if level == 1 => return Err(os_failed(&order.path, err)),
            Err(_) => continue,
        };
        for entry in read.flatten() {
            seen += 1;
            if seen > TREE_SEEN_MOST {
                cut = true;
                break 'walk;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') && !hidden_too {
                continue;
            }
            let path = entry.path();
            let shown = format!("{prefix}{name}");
            let mut item = entry_of(name.clone(), &path);
            item.name = shown.clone();
            if named.is_some_and(|named| named.hides(&path, || item.kind == FileKind::Folder)) {
                continue;
            }
            let mut parent_here = false;
            if let Some(walls) = walls {
                let verdict = if item.kind == FileKind::Folder {
                    walls.verdict(&path, false, &shown).ok()
                } else if in_parent {
                    None
                } else {
                    // A file by its name, and (on Unix) by what it really
                    // is: a hard link to a record file is walled as it is.
                    Some(walls.by_name(&path)).filter(|v| *v != Verdict::Walled && !(item.kind == FileKind::File && walls.is_walled_identity(&path)))
                };
                let verdict = verdict.filter(|_| !walls.hides_host_entry(&path));
                match verdict {
                    None => continue,
                    Some(verdict) => parent_here = verdict == Verdict::ThreadsParent,
                }
            }
            if item.kind == FileKind::Folder && level < depth && (noisy_too || !NOISY_FOLDERS.contains(&name.as_str())) {
                folders.push((path, format!("{shown}/"), level + 1, parent_here));
            }
            if glob.is_none_or(|glob| glob.matches(&shown)) {
                found.push(item);
            }
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    if let Some(after) = &order.after {
        found.retain(|entry| entry.name.as_str() > after.as_str());
    }
    let more = found.len() > limit;
    found.truncate(limit);
    let after = more.then(|| found.last().map(|entry| entry.name.clone())).flatten();
    Ok((found, after, cut))
}

/// One entry of a listing, as the system says it is: a link as a link,
/// never followed.
fn entry_of(name: String, path: &Path) -> FolderEntry {
    let meta = path.symlink_metadata().ok();
    let kind = match &meta {
        Some(meta) if meta.file_type().is_symlink() => FileKind::Link,
        Some(meta) if meta.is_dir() => FileKind::Folder,
        Some(meta) if meta.is_file() => FileKind::File,
        _ => FileKind::Other,
    };
    FolderEntry {
        hidden: name.starts_with('.') || meta.as_ref().is_some_and(hidden_by_system),
        size: meta.as_ref().filter(|meta| meta.is_file()).map_or(0, std::fs::Metadata::len),
        modified: meta.as_ref().and_then(|meta| millis(meta.modified())),
        name,
        kind,
    }
}

/// A member's own listing ([`list_unrestricted`]) with the entries
/// `hides` names left out before the page is cut, so no page, `limit` or
/// `after` tells of one: the hub's own kept files, listed for a thread
/// ([`Walls`] for a node's).
pub fn list_unrestricted_filtering(order: &ListFolder, hides: impl Fn(&str) -> bool) -> FolderPage {
    let mut page = FolderPage { id: order.id.clone(), path: order.path.clone(), ..FolderPage::default() };
    let listed = resolve_unrestricted(&order.path).and_then(|folder| {
        if !folder.is_dir() {
            return Err(format!("{} is not a folder", order.path));
        }
        let found = list_entries(&folder, order, |path| path.file_name().is_some_and(|name| hides(&name.to_string_lossy())))?;
        Ok((folder, found))
    });
    match listed {
        Ok((folder, (entries, after))) => {
            page.path = folder.to_string_lossy().into_owned();
            page.entries = entries;
            page.after = after;
        }
        Err(why) => page.error = Some(why),
    }
    page
}

/// `path` for a member's own read, resolved with links followed: `~` at the
/// start is the home folder, and none is the home folder too. A path that is
/// neither absolute nor under the home folder is refused: the node's own
/// working folder is no place a member names.
fn resolve_unrestricted(path: &str) -> Result<PathBuf, String> {
    // On Windows a trailing space is part of a name Windows drops: refused
    // as written, never trimmed away first (`f.txt ` is no `f.txt`; a
    // trailing dot is held by `check_windows_input` below).
    #[cfg(windows)]
    if path.trim_start().len() != path.trim().len() {
        return Err(format!("{path}: never read (a name with a trailing space)"));
    }
    let named = path.trim();
    let named = named.strip_prefix("file://").unwrap_or(named);
    let named = if named.is_empty() { "~" } else { named };
    let expanded = expand(named);
    if !expanded.is_absolute() {
        return Err(format!("{path}: name a full path, or one under ~"));
    }
    // On Windows, held to what Windows opens as written before it resolves
    // it: resolving drops a `::$DATA` or a trailing dot unseen, and would
    // reach a share or a device.
    #[cfg(windows)]
    if let Err(err) = pill_platform::sealed_root::check_windows_input(&expanded) {
        return Err(format!("{path}: never read ({err})"));
    }
    std::fs::canonicalize(&expanded).map_err(|err| os_failed(path, err))
}

// --- a file ----------------------------------------------------------------------

/// A piece of a file: text when it is text, base64 when it is not.
pub fn read(order: &ReadFile) -> FilePiece {
    read_for(order, None)
}

/// As [`read`], for a thread whose own folder is `own` ([`Places::with_own`]).
pub fn read_for(order: &ReadFile, own: Option<&Path>) -> FilePiece {
    read_in(order, own, None)
}

/// As [`read_for`], on a node whose own `threads` folder is `threads`: a
/// place inside a thread's own folder is read there ([`Places::in_state`]).
pub fn read_in(order: &ReadFile, own: Option<&Path>, threads: Option<&Path>) -> FilePiece {
    read_in_walled(order, own, threads, None)
}

/// As [`read_in`], for an agent's read held to sealed compartments' `walls`
/// too, as [`read_unrestricted_walled`] is: inside a place it may read, a
/// file of Pill's own data or in a thread's folder it may not see is said
/// to be missing all the same, before it is opened and once it is; and none
/// of the machine's keys and logins is read, though a place holds it.
pub fn read_in_walled(order: &ReadFile, own: Option<&Path>, threads: Option<&Path>, walls: Option<&Walls>) -> FilePiece {
    let mut piece = FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, ..FilePiece::default() };
    if let Err(why) = read_inner(order, own, threads, walls, &mut piece) {
        piece.error = Some(why);
    }
    piece
}

fn read_inner(order: &ReadFile, own: Option<&Path>, threads: Option<&Path>, walls: Option<&Walls>, piece: &mut FilePiece) -> Result<(), String> {
    let lines = lines::Lines::of(order).transpose()?;
    held_to_host(walls, &order.path, HostUse::Read)?;
    let (root, path) = Places::in_state(&order.within, own, threads)?.inside_under(&order.path)?;
    if let Some(walls) = walls {
        walls.verdict(&path, true, &order.path)?;
        walls.host_file(&path, &order.path)?;
    }
    let file = open_file_under(&root, &path, &order.path)?;
    if let Some(walls) = walls {
        walls.opened(&path, &file, &order.path)?;
    }
    read_opened(file, &order.path, order.offset, order.length, lines.as_ref(), piece)
}

/// A member's own read of a file (`order.unrestricted`): any file the
/// node's user may read, as [`list_unrestricted`] lists, with no `within`
/// and no folder never read. It is opened as every read is
/// ([`open_plain_file`]): never through a link swapped in since it was
/// resolved, never waiting, and only a plain file, so a pipe, a socket or a
/// device is refused at once and never holds the node up. A path that is
/// not absolute is the caller's to put in a folder first (a thread's). Never
/// for an agent's read.
pub fn read_unrestricted(order: &ReadFile) -> FilePiece {
    read_unrestricted_walled(order, None)
}

/// As [`read_unrestricted`], for an agent's read held to sealed
/// compartments' `walls` ([`Walls`]): a file inside a thread's own folder
/// it may not see, or the node's own record, is said to be missing, in the
/// very words of one that is not there, before it is opened, whatever path
/// or link led to it. `None`: as [`read_unrestricted`].
pub fn read_unrestricted_walled(order: &ReadFile, walls: Option<&Walls>) -> FilePiece {
    let mut piece = FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, ..FilePiece::default() };
    let lines = match lines::Lines::of(order).transpose() {
        Ok(lines) => lines,
        Err(why) => {
            piece.error = Some(why);
            return piece;
        }
    };
    let read = held_to_host(walls, &order.path, HostUse::Read)
        .and_then(|()| resolve_unrestricted(&order.path))
        .and_then(|path| match walls {
            Some(walls) => {
                walls.verdict(&path, true, &order.path)?;
                walls.host_file(&path, &order.path)?;
                Ok(path)
            }
            None => Ok(path),
        })
        // Opened a part at a time from `/`, none of them a link: the very
        // file the resolved path was looked at as, never one swapped in.
        .and_then(|path| open_plain_file(&path, &order.path).map(|file| (path, file)))
        .and_then(|(path, file)| match walls {
            Some(walls) => walls.opened(&path, &file, &order.path).map(|()| file),
            None => Ok(file),
        })
        .and_then(|file| read_opened(file, &order.path, order.offset, order.length, lines.as_ref(), &mut piece));
    if let Err(why) = read {
        piece.error = Some(why);
    }
    piece
}

// --- sealed compartments' walls ----------------------------------------------

/// Pill's own record files, as each part of Pill keeps them at the top of
/// its data folder (a node's `node.sqlite3`, `sessions.sqlite3`, the
/// engine's `docs.sqlite3` and the integrations' `integration_triggers.db`;
/// a hub's `record.db`, `transcripts.db`, `keys.db`, `job-output.db`,
/// `usage.db`, `sessions.db`, `sandbox_threads.db` and
/// `git_handoffs.sqlite3`), and the files the database keeps beside each
/// ([`RECORD_ENDS`]): never read for an agent, by any path or link that
/// leads to them ([`Walls`]).
const RECORD_FILES: [&str; 12] = [
    "node.sqlite3",
    "sessions.sqlite3",
    "docs.sqlite3",
    "integration_triggers.db",
    "record.db",
    "transcripts.db",
    "keys.db",
    "job-output.db",
    "usage.db",
    "sessions.db",
    "sandbox_threads.db",
    "git_handoffs.sqlite3",
];
const RECORD_ENDS: [&str; 4] = ["", "-wal", "-shm", "-journal"];
/// Pill's own secrets kept beside its record: a hub's `local.key` (the key
/// a local caller shows to speak as the member), its `master.key` (which
/// opens `keys.db`) and the relay's legacy `relay-identity.key` (its old
/// identity seed). Held as the record files are, with no files beside.
const SECRET_FILES: [&str; 3] = ["local.key", "master.key", "relay-identity.key"];
/// The key a hub's own local node speaks to it with, inside the hub's data
/// (`<hub data>/local-node/key`): held as [`SECRET_FILES`] are, by what it
/// really is, so a hard link to it elsewhere is walled too.
const LOCAL_NODE_KEY: [&str; 2] = ["local-node", "key"];

/// The files Pill keeps at the top of a data folder `dir` (each record
/// file and the files beside it, [`SECRET_FILES`], a hub's local node's
/// key), there or not: for a folder the system shares with everything,
/// never walled whole, to wall these by what each really is
/// ([`Walls::with_secret_files`]).
pub fn pill_top_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for name in RECORD_FILES {
        out.extend(RECORD_ENDS.iter().map(|end| dir.join(format!("{name}{end}"))));
    }
    out.extend(SECRET_FILES.iter().map(|name| dir.join(name)));
    out.push(LOCAL_NODE_KEY.iter().fold(dir.to_path_buf(), |path, part| path.join(part)));
    out
}

/// Whether `name` (one file's name, in any case) is one Pill keeps at the
/// top of its data folder: a record file ([`RECORD_FILES`] and the files
/// the database keeps beside each) or a secret ([`SECRET_FILES`]). For a
/// hub whose data folder the system shares with everything (the home
/// folder, the temporary one), never walled whole, to wall these beside
/// its uploads by name.
pub fn is_pill_top_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    SECRET_FILES.contains(&lower.as_str()) || RECORD_FILES.iter().any(|record| lower.strip_prefix(record).is_some_and(|end| RECORD_ENDS.contains(&end)))
}

/// The folders in a node's state that hold threads' own folders, one per
/// thread by its id: where it works, and the archives packed for its
/// sandboxes.
const THREADS_FOLDERS: [&str; 2] = ["threads", pill_proto::sandbox_jobs::SANDBOX_PACKS_DIR];

/// In a thread's own folder, the homes its harnesses run in, a sign-in among
/// what is in them: walled from every agent, those that see the thread too.
const THREAD_OVERLAYS: &str = pill_proto::node_files::THREAD_OVERLAYS;

/// What a path is to an agent's read held to [`Walls`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Verdict {
    /// Outside Pill's data, or inside a thread's own folder it may see.
    Open,
    /// The node's `threads` or `sandbox-packs` folder itself: listed with
    /// the threads it may not see left out, never read as a file.
    ThreadsParent,
    /// Anything else of Pill's data: as if it were not there.
    Walled,
}

/// What an agent's unrestricted read ([`list_unrestricted_walled`],
/// [`read_unrestricted_walled`]) is held to on a node: all of the node's
/// own data (`<data>`: its record, its harnesses' homes and their
/// transcripts, the engine's store, sessions, file history...) and every
/// other folder of Pill's on the machine (`roots`: a hub kept beside it,
/// `~/.pill`, `PILL_HUB_DATA`...) is as if it were not there, but for the
/// own folders of the threads it may see (`<data>/threads/<thread>`,
/// `<data>/sandbox-packs/<thread>`), and a listing of those two folders,
/// which leaves out every other thread's. In a thread's own folder the homes
/// of its harnesses ([`THREAD_OVERLAYS`]) are walled all the same: a sign-in
/// is linked into them, on Windows by a hard link. Pill's record files are never
/// read, wherever a link to one lies.
///
/// Held twice over: by the path a read resolves to, as its parts are named
/// (any case, a Mac's `/System/Volumes/Data` and a Windows `\\?\` taken
/// off both sides, so a folder not made yet is held too; a Mac's `/.vol`
/// never read), and on Unix by what each folder on the way and the file
/// itself really are (device and inode), so no other name for a folder (a
/// volume's mount point, a bind mount) leads past. A hard link elsewhere is
/// caught for the record files and secrets at the top of each data folder
/// ([`RECORD_FILES`] and the files beside each; [`SECRET_FILES`]: a hub's
/// `local.key`, `master.key` and `relay-identity.key`; a hub's local
/// node's `local-node/key`; a node's own key file,
/// [`Walls::with_secret_files`]), whose inodes are taken when the walls
/// are made; any other file of Pill's is held by the folders it lies in.
#[derive(Clone, Debug)]
pub struct Walls {
    /// `<data>`, resolved, a part at a time.
    data: Vec<Vec<String>>,
    /// Pill's other data folders, resolved.
    roots: Vec<Vec<String>>,
    /// `<data>/threads` and `<data>/sandbox-packs`, resolved.
    folders: Vec<Vec<String>>,
    /// The threads it may see, by id, lower-cased.
    allowed: Vec<String>,
    /// The keys and logins of the machine's user, by where they really lie.
    host: HostVaults,
    /// Pill's own files deeper in its data ([`Walls::with_nested`]).
    #[cfg_attr(not(any(unix, windows)), allow(dead_code))]
    nested: Nested,
    #[cfg(any(unix, windows))]
    ids: WallIds,
}

/// The machine's user's keys and logins as an agent's read is held off them
/// ([`Walls`]): each of `pill_proto::node_files::HOST_VAULTS` under the
/// user's own home, wherever that is, and the system's keychains and
/// password files, as named and as resolved (a `~/.aws` that is a link to
/// another folder is that folder too). By their names alone, in any folder,
/// `pill_proto::node_files::host_read` says so.
#[derive(Clone, Debug, Default)]
struct HostVaults {
    /// Each folder or file, a part at a time ([`host_parts`]), and whether
    /// it is the SSH folder, whose public keys are read.
    roots: Vec<(Vec<String>, bool)>,
    /// Where each lies, to look into for a hard link's file.
    paths: Vec<PathBuf>,
    /// The most entries of each looked at so ([`VAULT_SEEN_MOST`]).
    most: usize,
    /// What each file in them really is, worked out once a file with
    /// another name is met ([`Walls::vault_link`]).
    #[cfg(any(unix, windows))]
    ids: Arc<std::sync::OnceLock<VaultIds>>,
}

/// The files in the vaults, as each really is, and whether one held more
/// than was looked at: a file not among them may then be one of its files.
#[cfg(any(unix, windows))]
#[derive(Clone, Debug, Default)]
struct VaultIds {
    ids: std::collections::HashSet<WallId>,
    truncated: bool,
}

/// Whether an opened file is one of the machine's keys and logins under
/// another name ([`Walls::vault_link`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
enum VaultLink {
    No,
    /// One of them, or a file that cannot be told apart from one.
    Key,
    /// It has another name, and a vault held more than was looked at: it may
    /// be one of its files, so it is not read either.
    Unsure,
}

/// Pill's own files that lie deeper in its data than the records and secrets
/// at its top, held for a change by what each really is
/// ([`Walls::with_nested`]). Looked for only once a file with another name is
/// met, and then once.
#[derive(Clone, Debug, Default)]
struct Nested {
    /// A few small files (kept secrets): a file with another name is refused
    /// too where there were more than were looked at.
    secrets: Vec<PathBuf>,
    /// Folders that may hold a great many (harnesses' homes, versions kept):
    /// looked at a level at a time, so what lies near the top (a sign-in) is
    /// always among those that were.
    folders: Vec<PathBuf>,
    /// The folders of threads' own folders, and whether those of the threads
    /// not allowed are held whole, or only each one's harnesses' homes.
    threads: Vec<PathBuf>,
    others: bool,
    /// Folders beside those with, for each thread, more of its harnesses'
    /// homes, in one by its id.
    apart: Vec<PathBuf>,
    #[cfg(any(unix, windows))]
    ids: Arc<std::sync::OnceLock<VaultIds>>,
}

/// The most entries looked at in each of [`Nested`]'s folders, and in each of
/// the homes of the harnesses of a thread it may see (its own).
#[cfg(any(unix, windows))]
const NESTED_SEEN_MOST: usize = 65_536;
/// In each of those of any other thread: its own count, so however many
/// threads there are, and however much one of them holds, no other's sign-in
/// is passed over for it. A home is of links, and holds some tens of names.
#[cfg(any(unix, windows))]
const OVERLAYS_SEEN_MOST: usize = 1024;
/// In all that other threads keep in their own folders, their harnesses'
/// homes aside.
#[cfg(any(unix, windows))]
const THREADS_SEEN_MOST: usize = 131_072;

/// Folders a package manager or a build fills with hard links to files of a
/// store many projects share: a file in one is no thread's own, and another
/// project's name for it is an ordinary file.
#[cfg(any(unix, windows))]
const SHARED_BY_LINKS: [&str; 8] = ["node_modules", ".pnpm-store", ".yarn", "target", ".venv", "venv", "site-packages", "__pycache__"];

/// Whether `path` is one of [`SHARED_BY_LINKS`], or a repository's objects,
/// which a clone on the same disk links to.
#[cfg(any(unix, windows))]
fn shared_by_links(path: &Path) -> bool {
    let named = |path: &Path, name: &str| path.file_name().is_some_and(|is| is == name);
    SHARED_BY_LINKS.iter().any(|name| named(path, name)) || (named(path, "objects") && path.parent().is_some_and(|git| named(git, ".git") || git.join("HEAD").is_file()))
}

/// Puts what each file at or below `from` really is in `ids`, a level at a
/// time, no link followed, but for those `skipped` and what lies in them: at
/// most `most` entries, and whether there were more.
#[cfg(any(unix, windows))]
fn ids_below(from: impl IntoIterator<Item = PathBuf>, most: usize, skipped: &dyn Fn(&Path) -> bool, ids: &mut std::collections::HashSet<WallId>) -> bool {
    let (mut seen, mut truncated) = (0, false);
    let mut left: std::collections::VecDeque<PathBuf> = from.into_iter().collect();
    while let Some(path) = left.pop_front() {
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if skipped(&path) {
            continue;
        }
        if meta.is_file() {
            #[cfg(unix)]
            ids.insert(identity(&meta));
            #[cfg(windows)]
            ids.extend(pill_platform::sealed_root::FileIdentity::of_path(&path).ok());
        } else if meta.is_dir() {
            for entry in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                if seen == most {
                    truncated = true;
                    break;
                }
                seen += 1;
                left.push_back(entry.path());
            }
        }
    }
    truncated
}

#[cfg(any(unix, windows))]
impl Nested {
    fn ids(&self, allowed: &[String]) -> &VaultIds {
        self.ids.get_or_init(|| {
            let mut out = VaultIds::default();
            for secrets in &self.secrets {
                out.truncated |= ids_below([secrets.clone()], NESTED_SEEN_MOST, &|_| false, &mut out.ids);
            }
            // More of these than are looked at refuses nothing: an ordinary
            // file with two names is changed as any other.
            for folder in &self.folders {
                ids_below([folder.clone()], NESTED_SEEN_MOST, &shared_by_links, &mut out.ids);
            }
            let is_allowed = |thread: &Path| thread.file_name().is_some_and(|name| allowed.contains(&name.to_string_lossy().to_lowercase()));
            let in_each = |folders: &[PathBuf]| -> Vec<PathBuf> { folders.iter().flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten()).map(|thread| thread.path()).collect() };
            let threads = in_each(&self.threads);
            // (Whether the thread is one it may see, and a home of its.)
            let mut homes: Vec<(bool, PathBuf)> = threads.iter().map(|thread| (is_allowed(thread), thread.join(THREAD_OVERLAYS))).collect();
            homes.extend(in_each(&self.apart).into_iter().map(|home| (is_allowed(&home), home)));
            homes.sort_by_key(|(own, _)| !own);
            for (own, home) in homes {
                ids_below([home], if own { NESTED_SEEN_MOST } else { OVERLAYS_SEEN_MOST }, &shared_by_links, &mut out.ids);
            }
            if self.others {
                let skipped = |path: &Path| shared_by_links(path) || path.file_name().is_some_and(|name| name == THREAD_OVERLAYS);
                ids_below(threads.into_iter().filter(|thread| !is_allowed(thread)), THREADS_SEEN_MOST, &skipped, &mut out.ids);
            }
            out
        })
    }

    /// Whether a file (`id`) with another name is one of these.
    fn link_of(&self, id: &WallId, allowed: &[String]) -> VaultLink {
        if self.secrets.is_empty() && self.folders.is_empty() && self.threads.is_empty() && self.apart.is_empty() {
            return VaultLink::No;
        }
        let ids = self.ids(allowed);
        match ids.ids.contains(id) {
            true => VaultLink::Key,
            false if ids.truncated => VaultLink::Unsure,
            false => VaultLink::No,
        }
    }
}

/// Why a file is one [`Walls`] keep, whatever its path
/// ([`Walls::keeps`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// It is one of them.
    Known,
    /// It has another name, and they are more than were looked at: it may be
    /// one of them.
    Unsure,
}

impl From<VaultLink> for Option<Kept> {
    fn from(link: VaultLink) -> Option<Kept> {
        match link {
            VaultLink::No => None,
            VaultLink::Key => Some(Kept::Known),
            VaultLink::Unsure => Some(Kept::Unsure),
        }
    }
}

/// What an agent does with a path held to [`HostVaults`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostUse {
    /// A file read.
    Read,
    /// A folder listed: the SSH folder too, its public keys alone.
    List,
    /// A folder searched: never the SSH folder.
    Search,
}

/// The most entries looked at in each vault for a hard link's file: its own,
/// so a large one (`~/.docker`, a keychain folder) takes nothing from
/// another's.
const VAULT_SEEN_MOST: usize = 16_384;
/// The largest file read as a public key, looked at whole for a private
/// one's mark: no public key is near it.
const KEY_PROBE: u64 = 64 * 1024;

impl HostVaults {
    fn of(home: &Path) -> HostVaults {
        let mut out = HostVaults { most: VAULT_SEEN_MOST, ..HostVaults::default() };
        let mut add = |path: PathBuf, ssh: bool| {
            for at in std::iter::once(path.clone()).chain(std::fs::canonicalize(&path)) {
                let parts = host_parts(&at);
                if !out.roots.iter().any(|(had, _)| *had == parts) {
                    out.roots.push((parts, ssh));
                    out.paths.push(at);
                }
            }
        };
        if home.is_absolute() {
            for vault in pill_proto::node_files::HOST_VAULTS {
                // As a Mac names it: elsewhere no folder goes by it.
                let named = vault.iter().map(|part| match *part {
                    "library" => "Library",
                    "keychains" => "Keychains",
                    part => part,
                });
                add(named.fold(home.to_path_buf(), |path, part| path.join(part)), *vault == [".ssh"]);
            }
            for file in pill_proto::node_files::HOST_LOGIN_FILES {
                add(home.join(file), false);
            }
        }
        for file in ["/etc/shadow", "/etc/gshadow", "/etc/sudoers", "/etc/sudoers.d", "/etc/master.passwd", "/Library/Keychains"] {
            add(PathBuf::from(file), false);
        }
        out
    }

    /// What a read of `path` (as named, or resolved) is: by the names in it,
    /// and by where the user's own keys and logins lie.
    fn read(&self, path: &Path) -> HostRead {
        let by_name = host_read(&shown_path(path.to_path_buf()).to_string_lossy());
        if by_name == HostRead::Never || by_name == HostRead::PublicKey {
            return by_name;
        }
        let parts = host_parts(path);
        for (root, ssh) in &self.roots {
            if parts.starts_with(root) {
                let key = *ssh && parts.len() == root.len() + 1 && parts.last().is_some_and(|name| is_public_key_name(name));
                return if key { HostRead::PublicKey } else { HostRead::Never };
            }
        }
        by_name
    }

    /// Whether `path` is the SSH folder itself.
    fn is_ssh(&self, path: &Path) -> bool {
        let parts = host_parts(path);
        is_ssh_folder(&shown_path(path.to_path_buf()).to_string_lossy()) || self.roots.iter().any(|(root, ssh)| *ssh && *root == parts)
    }

    /// Every file in the vaults, as each really is: a public key aside.
    /// Each vault is looked at a level at a time, on a count of its own.
    #[cfg(any(unix, windows))]
    fn ids(&self) -> &VaultIds {
        self.ids.get_or_init(|| {
            let mut out = VaultIds::default();
            for vault in &self.paths {
                let mut seen = 0;
                let mut left = std::collections::VecDeque::from([vault.clone()]);
                while let Some(path) = left.pop_front() {
                    let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
                    if meta.is_file() {
                        if !path.file_name().is_some_and(|name| is_public_key_name(&name.to_string_lossy())) {
                            #[cfg(unix)]
                            out.ids.insert(identity(&meta));
                            #[cfg(windows)]
                            out.ids.extend(pill_platform::sealed_root::FileIdentity::of_path(&path).ok());
                        }
                    } else if meta.is_dir() {
                        for entry in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                            if seen == self.most {
                                out.truncated = true;
                                break;
                            }
                            seen += 1;
                            left.push_back(entry.path());
                        }
                    }
                }
            }
            out
        })
    }
}

/// A path's parts as [`HostVaults`] compares them: as [`folded_parts`], the
/// letters a drive takes for others folded in first.
fn host_parts(path: &Path) -> Vec<String> {
    folded_parts(Path::new(&pill_proto::wire::folded(&path.to_string_lossy())))
}

/// An agent's read of `asked`, as it is written, held to the machine's keys
/// and logins before anything of it is looked at: refused by its name alone,
/// there or not. Nothing for a member's own (`walls` none), nor for a path
/// in Pill's own data, which the walls refuse as one not there.
fn held_to_host(walls: Option<&Walls>, asked: &str, using: HostUse) -> Result<(), String> {
    let Some(walls) = walls else { return Ok(()) };
    let named = named_path(asked);
    if walls.by_name(&named) == Verdict::Walled {
        return Ok(());
    }
    match using {
        HostUse::Read => (walls.host.read(&named) != HostRead::Never).then_some(()).ok_or_else(|| host_never_read(asked)),
        _ => walls.host_folder(&named, asked, using),
    }
}

/// The path a request names, as written: `~` as the home folder, `.` and
/// `..` worked out, no link followed.
fn named_path(asked: &str) -> PathBuf {
    let named = asked.trim();
    goto::lexical(&expand(named.strip_prefix("file://").unwrap_or(named)))
}

/// What a file or folder really is, to [`Walls`]: its device and inode on
/// Unix; on Windows its volume's serial number and its 128-bit file id
/// (`FileIdInfo`), so a hard link, a junction or another drive letter for
/// the same file is the same file.
#[cfg(unix)]
type WallId = (u64, u64);
#[cfg(windows)]
type WallId = pill_platform::sealed_root::FileIdentity;

/// What [`Walls`] compares: each folder's and record file's identity
/// ([`WallId`]), as they are when the walls are made.
#[cfg(any(unix, windows))]
#[derive(Clone, Debug, Default)]
struct WallIds {
    walled: Vec<WallId>,
    folders: Vec<WallId>,
    records: Vec<WallId>,
}

impl Walls {
    /// The walls of a node whose state lies in `data`, for a read that may
    /// see the own folders of `allowed` (threads' ids) alone.
    pub fn of(data: &Path, allowed: &[String]) -> Walls {
        Walls::of_roots(data, &[], allowed)
    }

    /// [`Walls::of`], with Pill's other data folders on the machine
    /// (`roots`) walled whole too. A folder not made yet is held where it
    /// would be made.
    pub fn of_roots(data: &Path, roots: &[PathBuf], allowed: &[String]) -> Walls {
        let resolved = resolved_as_far_as_there(data);
        let roots: Vec<PathBuf> = roots.iter().map(|root| resolved_as_far_as_there(root)).filter(|root| *root != resolved).collect();
        let folders: Vec<PathBuf> = THREADS_FOLDERS.iter().map(|name| resolved_as_far_as_there(&resolved.join(name))).collect();
        #[cfg(any(unix, windows))]
        let ids = {
            #[cfg(unix)]
            let id = |path: &Path| std::fs::metadata(path).ok().map(|meta| identity(&meta));
            #[cfg(windows)]
            let id = |path: &Path| pill_platform::sealed_root::FileIdentity::of_path(path).ok();
            let mut records = Vec::new();
            for dir in std::iter::once(&resolved).chain(roots.iter()) {
                for name in RECORD_FILES {
                    for end in RECORD_ENDS {
                        records.extend(id(&dir.join(format!("{name}{end}"))));
                    }
                }
                for name in SECRET_FILES {
                    records.extend(id(&dir.join(name)));
                }
                records.extend(id(&LOCAL_NODE_KEY.iter().fold(dir.clone(), |path, part| path.join(part))));
            }
            WallIds { walled: std::iter::once(&resolved).chain(roots.iter()).filter_map(|dir| id(dir)).collect(), folders: folders.iter().filter_map(|dir| id(dir)).collect(), records }
        };
        Walls {
            data: vec![folded_parts(&resolved)],
            roots: roots.iter().map(|root| folded_parts(root)).collect(),
            folders: folders.iter().map(|folder| folded_parts(folder)).collect(),
            allowed: allowed.iter().map(|thread| thread.trim().to_lowercase()).filter(|thread| !thread.is_empty()).collect(),
            host: HostVaults::of(&expand("~")),
            nested: Nested::default(),
            #[cfg(any(unix, windows))]
            ids,
        }
    }

    /// These walls, with each of `files` (a node's own key file,
    /// `PILL_NODE_KEY_FILE`, wherever it lies) held as Pill's secrets are
    /// (on Unix, by what each really is): never read for an agent by that
    /// path or by any hard link to it. A file not there is passed over.
    pub fn with_secret_files(mut self, files: &[PathBuf]) -> Walls {
        #[cfg(unix)]
        for file in files {
            if let Some(meta) = std::fs::metadata(file).ok().filter(|meta| meta.is_file()) {
                let id = identity(&meta);
                if !self.ids.records.contains(&id) {
                    self.ids.records.push(id);
                }
            }
        }
        #[cfg(windows)]
        for file in files {
            if std::fs::metadata(file).is_ok_and(|meta| meta.is_file()) {
                if let Ok(id) = pill_platform::sealed_root::FileIdentity::of_path(file) {
                    if !self.ids.records.contains(&id) {
                        self.ids.records.push(id);
                    }
                }
            }
        }
        #[cfg(not(any(unix, windows)))]
        let _ = files;
        self
    }

    /// These walls, with `home` as the home folder whose keys and logins
    /// are never read: for a user whose home is kept elsewhere than this
    /// process's own says.
    pub fn with_home(mut self, home: &Path) -> Walls {
        self.host = HostVaults::of(home);
        self
    }

    /// Whether a file at `resolved`, named `asked`, may be read, held to the
    /// machine's keys and logins: never one of them, whatever link led there.
    /// A project's `.env` only by its own name, which is what the member is
    /// asked about; a public key only as a file of its own, no link.
    fn host_file(&self, resolved: &Path, asked: &str) -> Result<(), String> {
        let named = named_path(asked);
        let (as_named, as_is) = (self.host.read(&named), self.host.read(resolved));
        if as_named == HostRead::Never || as_is == HostRead::Never {
            return Err(host_never_read(asked));
        }
        if as_named == HostRead::PublicKey || as_is == HostRead::PublicKey {
            let plain = as_named == HostRead::PublicKey && as_is == HostRead::PublicKey && std::fs::symlink_metadata(&named).is_ok_and(|meta| meta.is_file());
            return if plain { Ok(()) } else { Err(host_never_read(asked)) };
        }
        if as_is == HostRead::Env && as_named != HostRead::Env {
            return Err(format!("{asked} leads to a project's .env file: read it by its own path, so its owner is asked"));
        }
        Ok(())
    }

    /// Whether the folder at `path` (as named, or resolved), asked as
    /// `asked`, may be listed or searched, held to the machine's keys and
    /// logins.
    fn host_folder(&self, path: &Path, asked: &str, using: HostUse) -> Result<(), String> {
        if using == HostUse::List && self.host.is_ssh(path) {
            return Ok(());
        }
        match self.host.read(path) {
            HostRead::Never => Err(host_never_read(asked)),
            _ => Ok(()),
        }
    }

    /// Whether a listing leaves out its entry `path` as one of the machine's
    /// keys and logins: by its name, by where a link leads, and in the SSH
    /// folder everything but a public key that is a file of its own. The SSH
    /// folder itself is named, as it is listed.
    fn hides_host_entry(&self, path: &Path) -> bool {
        match self.host.read(path) {
            HostRead::Never => !self.host.is_ssh(path),
            HostRead::PublicKey => !std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file()),
            HostRead::Open | HostRead::Env => self.link_to_vault(path),
        }
    }

    /// Whether `path` is a link that leads to one of the machine's keys and
    /// logins, looked at as [`leads_to_secret`] looks at one.
    fn link_to_vault(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
            && leads_via(path, &[], link_looks(), LINK_WAIT, Arc::new(canonical), &|to| matches!(self.host.read(to), HostRead::Never | HostRead::PublicKey))
    }

    /// Whether a search passes `path` over: one of the machine's keys and
    /// logins, a public key, a project's `.env`, or a link to any of them.
    fn unsearched(&self, path: &Path) -> bool {
        self.host.read(path) != HostRead::Open || self.link_to_vault(path)
    }

    /// Whether the file opened as `file` is one of the machine's keys and
    /// logins under another name (a hard link): on Unix looked for only where
    /// a file has more than one. Where a vault held more than was looked at,
    /// a file with more than one name may be one of its ([`VaultLink::Unsure`]).
    #[cfg(unix)]
    fn vault_link(&self, file: &std::fs::File) -> VaultLink {
        use std::os::unix::fs::MetadataExt;
        file.metadata().map_or(VaultLink::No, |meta| self.vault_link_of(identity(&meta), meta.nlink()))
    }

    /// [`Walls::vault_link`], of a file by what it is (`id`) and how many
    /// names it has.
    #[cfg(unix)]
    fn vault_link_of(&self, id: WallId, names: u64) -> VaultLink {
        if names <= 1 {
            return VaultLink::No;
        }
        let vaults = self.host.ids();
        match vaults.ids.contains(&id) {
            true => VaultLink::Key,
            false if vaults.truncated => VaultLink::Unsure,
            false => VaultLink::No,
        }
    }

    #[cfg(windows)]
    fn vault_link(&self, file: &std::fs::File) -> VaultLink {
        use pill_platform::sealed_root::FileIdentity;
        let vaults = self.host.ids();
        if FileIdentity::of(file).map_or(true, |id| vaults.ids.contains(&id)) {
            return VaultLink::Key;
        }
        match vaults.truncated && FileIdentity::links(file).map_or(true, |links| links > 1) {
            true => VaultLink::Unsure,
            false => VaultLink::No,
        }
    }

    #[cfg(not(any(unix, windows)))]
    fn vault_link(&self, _file: &std::fs::File) -> VaultLink {
        VaultLink::No
    }

    /// Whether the file read as a public key at `resolved` holds a private
    /// one (a key renamed `.pub`), looked at whole. The file is left at its
    /// start; one that cannot be looked at, or is larger than any public key
    /// ([`KEY_PROBE`]), is taken for one.
    fn holds_private_key(&self, resolved: &Path, file: &std::fs::File) -> bool {
        if self.host.read(resolved) != HostRead::PublicKey {
            return false;
        }
        let mut file = file;
        let mut head = Vec::new();
        let read = file.take(KEY_PROBE + 1).read_to_end(&mut head).and_then(|_| file.seek(SeekFrom::Start(0)));
        read.is_err() || head.len() as u64 > KEY_PROBE || memchr::memmem::find(&head, b"PRIVATE KEY").is_some()
    }

    /// What was opened for a read of `asked`, `resolved` before it was,
    /// looked at again: never a record file by a link swapped in since, nor
    /// a key by a hard link to it.
    fn opened(&self, resolved: &Path, file: &std::fs::File, asked: &str) -> Result<(), String> {
        #[cfg(any(unix, windows))]
        if self.is_record_file(file) {
            return Err(self.missing(asked));
        }
        match self.vault_link(file) {
            VaultLink::Unsure => Err(host_link_unsure(asked)),
            VaultLink::No if !self.holds_private_key(resolved, file) => Ok(()),
            _ => Err(host_never_read(asked)),
        }
    }

    /// What `resolved` is by the names of its parts.
    fn by_name(&self, resolved: &Path) -> Verdict {
        let parts = folded_parts(resolved);
        // A Mac's volume file system (`/.vol/<device>/<inode>`) reaches a
        // file by what it is, past every folder on the way: never read.
        if parts.len() >= 2 && parts[0] == "/" && parts[1] == ".vol" {
            return Verdict::Walled;
        }
        for folder in &self.folders {
            if parts.len() > folder.len() && parts.starts_with(folder) {
                let overlays = parts.get(folder.len() + 1).is_some_and(|name| name == THREAD_OVERLAYS);
                return if self.allowed.contains(&parts[folder.len()]) && !overlays { Verdict::Open } else { Verdict::Walled };
            }
            if parts == *folder {
                return Verdict::ThreadsParent;
            }
        }
        if self.data.iter().chain(&self.roots).any(|root| parts.starts_with(root)) {
            return Verdict::Walled;
        }
        Verdict::Open
    }

    /// What `resolved` is by what each folder on the way, and the file
    /// itself (`file`), really are: walked from `/` a part at a time, never
    /// through a link. Pill's data walls what lies under it, a `threads`
    /// folder opens onto the threads it may see, and a record file is
    /// walled wherever it lies. A folder or file that cannot be looked at
    /// is the system's own failure, said as the system said it (a
    /// permission not given): never read past.
    #[cfg(unix)]
    fn by_identity(&self, resolved: &Path, file: bool) -> std::io::Result<Verdict> {
        use std::ffi::CString;
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        use std::os::unix::ffi::OsStrExt;
        let names: Vec<&std::ffi::OsStr> = resolved
            .components()
            .filter_map(|part| match part {
                Component::Normal(name) => Some(name),
                _ => None,
            })
            .collect();
        if !resolved.is_absolute() {
            return Ok(Verdict::Walled);
        }
        let stat_of = |fd: &OwnedFd| -> std::io::Result<(u64, u64)> {
            // SAFETY: a zeroed `stat` is a valid value to fill, from an open descriptor.
            let mut stat: libc::stat = unsafe { std::mem::zeroed() };
            if unsafe { libc::fstat(fd.as_raw_fd(), &mut stat) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok((stat.st_dev as u64, stat.st_ino as u64))
        };
        let open_at = |at: Option<&OwnedFd>, name: &CString| -> std::io::Result<OwnedFd> {
            loop {
                // SAFETY: a name in a live C string, from an open folder's descriptor (or `/`).
                let fd = unsafe {
                    match at {
                        Some(at) => libc::openat(at.as_raw_fd(), name.as_ptr(), LOOKUP),
                        None => libc::open(name.as_ptr(), LOOKUP),
                    }
                };
                if fd >= 0 {
                    // SAFETY: a descriptor just opened and owned by nothing else.
                    return Ok(unsafe { OwnedFd::from_raw_fd(fd) });
                }
                let err = std::io::Error::last_os_error();
                if err.kind() != std::io::ErrorKind::Interrupted {
                    return Err(err);
                }
            }
        };
        let step = |state: Verdict, id: (u64, u64), name: &std::ffi::OsStr| -> Verdict {
            if self.ids.folders.contains(&id) {
                Verdict::ThreadsParent
            } else if self.ids.walled.contains(&id) {
                Verdict::Walled
            } else if state == Verdict::ThreadsParent {
                if self.allowed.contains(&name.to_string_lossy().to_lowercase()) { Verdict::Open } else { Verdict::Walled }
            } else {
                state
            }
        };
        // What a thread's harnesses' homes are, by whatever name they are
        // reached: looked up in the thread's own folder as it is entered.
        let overlays_in = |own: &OwnedFd| -> std::io::Result<Option<(u64, u64)>> {
            let Ok(name) = CString::new(THREAD_OVERLAYS) else { return Ok(None) };
            // SAFETY: a zeroed `stat` is a valid value to fill.
            let mut stat: libc::stat = unsafe { std::mem::zeroed() };
            // SAFETY: an open folder's descriptor, a name in a live C string and a `stat` to fill.
            if unsafe { libc::fstatat(own.as_raw_fd(), name.as_ptr(), &mut stat, libc::AT_SYMLINK_NOFOLLOW) } == 0 {
                return Ok(Some((stat.st_dev as u64, stat.st_ino as u64)));
            }
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::NotFound { Ok(None) } else { Err(err) }
        };
        let Ok(top) = CString::new("/") else { return Ok(Verdict::Walled) };
        let mut folder = open_at(None, &top)?;
        let mut state = step(Verdict::Open, stat_of(&folder)?, std::ffi::OsStr::new("/"));
        let mut overlays = None;
        let (dirs, last) = match (file, names.split_last()) {
            (true, Some((last, dirs))) => (dirs, Some(*last)),
            (true, None) => return Ok(Verdict::Walled),
            (false, _) => (names.as_slice(), None),
        };
        for name in dirs {
            let Ok(named) = CString::new(name.as_bytes()) else { return Ok(Verdict::Walled) };
            let next = open_at(Some(&folder), &named)?;
            let (id, from) = (stat_of(&next)?, state);
            if overlays == Some(id) {
                return Ok(Verdict::Walled);
            }
            state = step(state, id, name);
            overlays = if from == Verdict::ThreadsParent && state == Verdict::Open { overlays_in(&next)? } else { None };
            folder = next;
        }
        if let Some(last) = last {
            let Ok(named) = CString::new(last.as_bytes()) else { return Ok(Verdict::Walled) };
            // SAFETY: a zeroed `stat` is a valid value to fill.
            let mut stat: libc::stat = unsafe { std::mem::zeroed() };
            // SAFETY: an open folder's descriptor, a name in a live C string and a `stat` to fill.
            if unsafe { libc::fstatat(folder.as_raw_fd(), named.as_ptr(), &mut stat, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            let id = (stat.st_dev as u64, stat.st_ino as u64);
            if self.ids.records.contains(&id) || overlays == Some(id) {
                return Ok(Verdict::Walled);
            }
            // A file is never a threads folder: one straight inside one is
            // no thread's own folder, and is walled.
            state = match step(state, id, last) {
                Verdict::ThreadsParent => Verdict::Walled,
                other => other,
            };
        }
        Ok(state)
    }

    /// [`Walls::by_identity`] on Windows: from the drive's root a part at a
    /// time, each folder opened only to go through it and relative to the
    /// one before (`NtCreateFile`), never through a reparse point (a
    /// junction, a mount point, a link: refused, the system's own failure),
    /// each folder and the file itself held to Pill's by volume and file
    /// id. A path that is no plain `X:\…` (a UNC share, a device) is
    /// walled.
    #[cfg(windows)]
    fn by_identity(&self, resolved: &Path, file: bool) -> std::io::Result<Verdict> {
        use pill_platform::sealed_root::{at, windows_absolute};
        use std::ffi::OsStr;
        let Ok((letter, names)) = windows_absolute(resolved) else { return Ok(Verdict::Walled) };
        let step = |state: Verdict, id: WallId, name: &str| -> Verdict {
            if self.ids.folders.contains(&id) {
                Verdict::ThreadsParent
            } else if self.ids.walled.contains(&id) {
                Verdict::Walled
            } else if state == Verdict::ThreadsParent {
                if self.allowed.contains(&name.to_lowercase()) { Verdict::Open } else { Verdict::Walled }
            } else {
                state
            }
        };
        // As on Unix: what a thread's harnesses' homes are, by any name.
        let overlays_in = |own: &at::Dir| -> std::io::Result<Option<WallId>> {
            match at::stat(own, OsStr::new(THREAD_OVERLAYS)) {
                Ok(now) => Ok(Some(now.identity)),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(err) => Err(err),
            }
        };
        let mut folder = at::open_drive_root(letter)?;
        let mut state = step(Verdict::Open, at::fstat(&folder)?.identity, "\\");
        let mut overlays = None;
        let (dirs, last) = match (file, names.split_last()) {
            (true, Some((last, dirs))) => (dirs, Some(*last)),
            (true, None) => return Ok(Verdict::Walled),
            (false, _) => (names.as_slice(), None),
        };
        for name in dirs {
            let next = at::pass_dir(&folder, OsStr::new(name))?;
            let (id, from) = (at::fstat(&next)?.identity, state);
            if overlays == Some(id) {
                return Ok(Verdict::Walled);
            }
            state = step(state, id, name);
            overlays = if from == Verdict::ThreadsParent && state == Verdict::Open { overlays_in(&next)? } else { None };
            folder = next;
        }
        if let Some(last) = last {
            let id = at::stat(&folder, OsStr::new(last))?.identity;
            if self.ids.records.contains(&id) || overlays == Some(id) {
                return Ok(Verdict::Walled);
            }
            state = match step(state, id, last) {
                Verdict::ThreadsParent => Verdict::Walled,
                other => other,
            };
        }
        Ok(state)
    }

    /// What `resolved` (a file when `file`, else a folder) is to this read,
    /// or why it is refused, as the request named it (`shown`): by its
    /// names first, so a walled path is said to be missing and never tells
    /// what the system would have said of it; then (on Unix) by what it
    /// really is, a failure to look being the system's own words (a
    /// permission wanted keeps its hint), never read past.
    fn verdict(&self, resolved: &Path, file: bool, shown: &str) -> Result<Verdict, String> {
        let by_name = match self.by_name(resolved) {
            Verdict::ThreadsParent if file => Verdict::Walled,
            other => other,
        };
        if by_name == Verdict::Walled {
            return Err(self.missing(shown));
        }
        #[cfg(any(unix, windows))]
        let by_name = match self.by_identity(resolved, file) {
            Ok(Verdict::Walled) => return Err(self.missing(shown)),
            Ok(by_identity) => by_name.max(by_identity),
            Err(err) => return Err(os_failed(shown, err)),
        };
        // Nowhere else is what a file really is looked at: never read.
        #[cfg(not(any(unix, windows)))]
        return Err(self.missing(shown));
        #[cfg(any(unix, windows))]
        Ok(by_name)
    }

    /// Whether the file opened as `file` is a record file of Pill's, by
    /// what it really is: on Windows a file whose identity cannot be read
    /// is taken for one (never read).
    #[cfg(unix)]
    fn is_record_file(&self, file: &std::fs::File) -> bool {
        file.metadata().is_ok_and(|meta| self.ids.records.contains(&identity(&meta)))
    }

    #[cfg(windows)]
    fn is_record_file(&self, file: &std::fs::File) -> bool {
        pill_platform::sealed_root::FileIdentity::of(file).map_or(true, |id| self.ids.records.contains(&id))
    }

    /// Whether the file opened as `file` is one these walls keep whatever it
    /// is called: a record or a secret of Pill's ([`Walls::with_secret_files`]),
    /// one of its files deeper in its data ([`Walls::with_nested`]), or one of
    /// the machine's keys and logins, the last two under another name (a hard
    /// link). For what changes a file, or tells of it, by a path that is open
    /// ([`write::WriteTarget::walled`]); a read asks more ([`read_in_walled`]).
    pub fn keeps(&self, file: &std::fs::File) -> Option<Kept> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // One that cannot be told is taken for one of them.
            let Ok(meta) = file.metadata() else { return Some(Kept::Unsure) };
            self.keeps_identity(identity(&meta), meta.nlink())
        }
        #[cfg(windows)]
        {
            use pill_platform::sealed_root::FileIdentity;
            if self.is_record_file(file) {
                return Some(Kept::Known);
            }
            if let Some(kept) = self.vault_link(file).into() {
                return Some(kept);
            }
            if FileIdentity::links(file).is_ok_and(|names| names <= 1) {
                return None;
            }
            FileIdentity::of(file).map_or(Some(Kept::Unsure), |id| self.nested.link_of(&id, &self.allowed).into())
        }
        // Nowhere else is what a file really is looked at.
        #[cfg(not(any(unix, windows)))]
        {
            let _ = file;
            Some(Kept::Unsure)
        }
    }

    /// [`Walls::keeps`], of a file that was looked at and not opened: its
    /// device and inode, and how many names it has.
    #[cfg(unix)]
    pub(crate) fn keeps_identity(&self, id: (u64, u64), names: u64) -> Option<Kept> {
        if self.ids.records.contains(&id) {
            return Some(Kept::Known);
        }
        if names <= 1 {
            return None;
        }
        Option::<Kept>::from(self.vault_link_of(id, names)).or_else(|| self.nested.link_of(&id, &self.allowed).into())
    }

    /// These walls, for a change ([`Walls::keeps`]) held too off Pill's own
    /// files deeper in its data under another name: those in `secrets` (a few
    /// small files), those in `folders` (which may hold a great many), the
    /// homes of every thread's harnesses in `threads`' folders and, by its id,
    /// in those of `apart`, and with `others` all the own folders there of the threads it may not see. Not
    /// what a package manager or a build links to from a store
    /// ([`SHARED_BY_LINKS`]): an ordinary file, in any project.
    pub fn with_nested(mut self, secrets: Vec<PathBuf>, folders: Vec<PathBuf>, threads: Vec<PathBuf>, apart: Vec<PathBuf>, others: bool) -> Walls {
        self.nested = Nested {
            secrets,
            folders,
            threads,
            others,
            apart,
            #[cfg(any(unix, windows))]
            ids: Arc::default(),
        };
        self
    }

    /// These walls without the machine's keys and logins, by what they are:
    /// for a member's own change, which is held off them by their paths alone
    /// ([`denied`]).
    pub fn without_host_vaults(mut self) -> Walls {
        self.host = HostVaults::default();
        self
    }

    /// Whether a listing of a `threads` or `sandbox-packs` folder leaves out
    /// the entry `name`: a thread's, by its id in any case, that this read
    /// may not see.
    pub fn hides_entry(&self, name: &str) -> bool {
        let lower = name.to_lowercase();
        let Some(rest) = lower.strip_prefix("thr_") else { return false };
        pill_proto::ThreadId::parse(&format!("thr_{}", rest.to_uppercase())).is_ok() && !self.allowed.contains(&lower)
    }

    /// Whether the entry `path` of a listing (never followed: a link is
    /// listed as a link) is, by what it really is on Unix, Pill's data
    /// folder, another of its folders (`roots`) or one of its record files
    /// under another name: a bind mount, a hard link. One that cannot be
    /// looked at is left to its name. Never anything elsewhere.
    pub fn is_walled_identity(&self, path: &Path) -> bool {
        #[cfg(unix)]
        {
            // Nothing of Pill's there to be: no look at the entry at all.
            if self.ids.walled.is_empty() && self.ids.records.is_empty() {
                return false;
            }
            match path.symlink_metadata() {
                Ok(meta) if !meta.file_type().is_symlink() => {
                    let id = identity(&meta);
                    self.ids.walled.contains(&id) || self.ids.records.contains(&id)
                }
                _ => false,
            }
        }
        #[cfg(windows)]
        {
            if self.ids.walled.is_empty() && self.ids.records.is_empty() {
                return false;
            }
            // A reparse point is listed as a link (and never followed);
            // anything else by its volume and file id.
            match pill_platform::sealed_root::FileIdentity::of_path_unless_link(path) {
                Ok(Some(id)) => self.ids.walled.contains(&id) || self.ids.records.contains(&id),
                _ => false,
            }
        }
        // Nowhere else can an entry be told apart from Pill's own: hidden.
        #[cfg(not(any(unix, windows)))]
        {
            let _ = path;
            true
        }
    }

    /// Whether the entry `path` is, by what it really is, the harnesses'
    /// homes ([`THREAD_OVERLAYS`]) in a thread's own folder: under another
    /// name (Windows' 8.3 one), or where `path` reaches the thread's folder
    /// by another name (a bind mount). One that cannot be looked at is left
    /// to its name.
    fn is_overlays_identity(&self, path: &Path) -> bool {
        #[cfg(any(unix, windows))]
        {
            #[cfg(unix)]
            let id = |path: &Path| path.symlink_metadata().ok().filter(|meta| !meta.file_type().is_symlink()).map(|meta| identity(&meta));
            #[cfg(windows)]
            let id = |path: &Path| pill_platform::sealed_root::FileIdentity::of_path_unless_link(path).ok().flatten();
            let Some(own) = path.parent() else { return false };
            // Almost no folder has one: nothing more is looked at there.
            let Some(overlays) = id(&own.join(THREAD_OVERLAYS)) else { return false };
            id(path) == Some(overlays) && own.parent().is_some_and(|threads| self.folders.contains(&folded_parts(threads)) || id(threads).is_some_and(|id| self.ids.folders.contains(&id)))
        }
        // Nowhere else can an entry be told apart from Pill's own: hidden.
        #[cfg(not(any(unix, windows)))]
        {
            let _ = path;
            true
        }
    }

    /// Whether a listing of a folder open to the read (no `threads` folder)
    /// leaves out its entry `path`: Pill's own data by its name (`~/.pill`
    /// in the home folder, a node's state, a hub's) or by what it really is
    /// ([`Walls::is_walled_identity`], [`Walls::is_overlays_identity`]), and
    /// the machine's keys and logins ([`Walls::hides_host_entry`]).
    pub fn hides_open_entry(&self, path: &Path) -> bool {
        self.by_name(path) == Verdict::Walled || self.is_walled_identity(path) || self.is_overlays_identity(path) || self.hides_host_entry(path)
    }

    /// What a refused path is said as: the words of one not there
    /// (`ENOENT`, `ERROR_FILE_NOT_FOUND`: both 2), noted as the system's
    /// own failure ([`with_failure`]) as a missing one's is.
    pub fn missing(&self, shown: &str) -> String {
        os_failed(shown, std::io::Error::from_raw_os_error(2))
    }
}

/// A file's or folder's device and inode.
#[cfg(unix)]
fn identity(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

/// `path` resolved, links followed, as far as it is there: the rest of it,
/// not made yet, joined on as it is named.
fn resolved_as_far_as_there(path: &Path) -> PathBuf {
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let mut at = path.to_path_buf();
    loop {
        if let Ok(resolved) = std::fs::canonicalize(&at) {
            return rest.iter().rev().fold(resolved, |path, part| path.join(part));
        }
        match (at.file_name().map(std::ffi::OsStr::to_os_string), at.parent().map(Path::to_path_buf)) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                at = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// A resolved path's parts, lower-cased, as [`Walls`] compares them: a
/// Windows `\\?\` taken off first ([`shown_path`]), and a Mac's
/// `/System/Volumes/Data` (the Data volume's own name for the same
/// folders) taken off its start.
fn folded_parts(path: &Path) -> Vec<String> {
    let mut parts: Vec<String> = shown_path(path.to_path_buf()).components().map(|part| part.as_os_str().to_string_lossy().to_lowercase()).collect();
    if parts.len() > 4 && parts[0] == "/" && parts[1] == "system" && parts[2] == "volumes" && parts[3] == "data" {
        parts.drain(1..4);
    }
    parts
}

/// A piece of a file at a path already resolved and held to what may be
/// read by the caller (the hub's own copy of a file it keeps), as [`read`]
/// gives one: text when it is text, base64 when it is not. `shown` is the
/// path as the request named it, the only one said back.
pub fn read_at(id: &str, path: &Path, shown: &str, offset: u64, length: Option<u64>) -> FilePiece {
    let mut piece = FilePiece { id: id.to_owned(), path: shown.to_owned(), offset, ..FilePiece::default() };
    let opened = std::fs::File::open(path).map_err(|err| os_failed(shown, err));
    if let Err(why) = opened.and_then(|file| read_opened(file, shown, offset, length, None, &mut piece)) {
        piece.error = Some(why);
    }
    piece
}

fn read_opened(mut file: std::fs::File, shown: &str, offset: u64, length: Option<u64>, lines: Option<&lines::Lines>, piece: &mut FilePiece) -> Result<(), String> {
    let meta = file.metadata().map_err(|err| os_failed(shown, err))?;
    if !meta.is_file() {
        return Err(format!("{shown} is not a file"));
    }
    piece.size = meta.len();
    // By lines: a range of them, or the last ones, as text ([`lines`]).
    if let Some(lines) = lines {
        let cut = lines::read_file(&mut file, meta.len(), lines).map_err(|why| format!("{shown}: {why}"))?;
        cut.into_piece(piece);
        return Ok(());
    }
    let length = length.map_or(PIECE, |length| length.clamp(1, PIECE_MOST));
    file.seek(SeekFrom::Start(offset)).map_err(|err| os_failed(shown, err))?;
    let mut bytes = Vec::with_capacity(length as usize);
    file.take(length).read_to_end(&mut bytes).map_err(|err| os_failed(shown, err))?;
    match std::str::from_utf8(&bytes) {
        Ok(text) => piece.text = Some(text.to_owned()),
        // Text whose last character the piece cut: the piece ends before it.
        Err(err) if err.error_len().is_none() && err.valid_up_to() > 0 => {
            bytes.truncate(err.valid_up_to());
            piece.text = Some(String::from_utf8(bytes.clone()).unwrap_or_default());
        }
        Err(_) => piece.base64 = Some(base64(&bytes)),
    }
    piece.length = bytes.len() as u64;
    Ok(())
}

/// Opens `resolved` (a path [`Places::inside_under`] resolved inside
/// `root`) for reading: on Unix a part at a time from `/` (`openat`), never
/// through a link (`O_NOFOLLOW`) and never waiting (`O_NONBLOCK`). The path
/// was resolved with its links followed, so none is left in it, above the
/// place or below it: a part swapped for a link since then (to lead
/// outside) is refused, not followed, and a pipe, a socket or a device
/// opens at once and is refused as no file, never holding the read up.
/// Only a plain file is opened; `display_path` is the path as the request
/// named it, for what is said back.
pub(crate) fn open_file_under(root: &Path, resolved: &Path, display_path: &str) -> Result<std::fs::File, String> {
    let not_inside = || format!("{display_path} is not inside a place this request may read");
    let rest = resolved.strip_prefix(root).map_err(|_| not_inside())?;
    if !rest.components().all(|part| matches!(part, Component::Normal(_))) {
        return Err(not_inside());
    }
    open_plain_file(resolved, display_path)
}

/// Opens `resolved` (absolute, links followed) as [`open_file_under`] does,
/// wherever it is: a part at a time, never through a link, never waiting,
/// and only a plain file. A folder, a pipe, a socket or a device is refused
/// as no file.
pub(crate) fn open_plain_file(resolved: &Path, display_path: &str) -> Result<std::fs::File, String> {
    let file = open_resolved(resolved, display_path)?;
    let meta = file.metadata().map_err(|err| os_failed(display_path, err))?;
    if !meta.is_file() {
        return Err(format!("{display_path} is not a file"));
    }
    #[cfg(unix)]
    {
        // A plain file: reads of it go on as any read does.
        use std::os::fd::AsRawFd;
        // SAFETY: fcntl on a descriptor this function owns, open for the call.
        unsafe {
            let flags = libc::fcntl(file.as_raw_fd(), libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(file.as_raw_fd(), libc::F_SETFL, flags & !libc::O_NONBLOCK);
            }
        }
    }
    Ok(file)
}

/// How a folder on the way is opened: only to look a name up in it, never
/// through a link.
#[cfg(target_os = "linux")]
const LOOKUP: libc::c_int = libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
#[cfg(target_os = "macos")]
const LOOKUP: libc::c_int = libc::O_SEARCH | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
const LOOKUP: libc::c_int = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;

/// `resolved` (absolute, links followed), a part at a time from `/`: every
/// part but the last a folder looked into, none a link, the last opened to
/// read only once it is seen to be a plain file, and never waited on. Each descriptor is owned, so none is left open
/// on any way out.
#[cfg(unix)]
fn open_resolved(resolved: &Path, display_path: &str) -> Result<std::fs::File, String> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    const FILE: libc::c_int = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    let mut parts = Vec::new();
    let mut from_root = false;
    for (n, part) in resolved.components().enumerate() {
        match part {
            Component::RootDir if n == 0 => from_root = true,
            Component::Normal(name) => parts.push(name),
            _ => return Err(format!("{display_path} is not inside a place this request may read")),
        }
    }
    if !from_root {
        return Err(format!("{display_path} is not inside a place this request may read"));
    }
    let Some((last, folders)) = parts.split_last() else {
        return Err(format!("{display_path} is not a file"));
    };
    let io = |err: std::io::Error| os_failed(display_path, err);
    let named = |name: &std::ffi::OsStr| CString::new(name.as_bytes()).map_err(|_| format!("{display_path}: a name holds a zero byte"));
    /// An open, tried again when a signal cut it short.
    fn opened(mut open: impl FnMut() -> libc::c_int) -> std::io::Result<OwnedFd> {
        loop {
            let fd = open();
            if fd >= 0 {
                // SAFETY: a descriptor just opened and owned by nothing else.
                return Ok(unsafe { OwnedFd::from_raw_fd(fd) });
            }
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::Interrupted {
                return Err(err);
            }
        }
    }
    let top = CString::new("/").map_err(|_| format!("{display_path}: /"))?;
    // SAFETY: a path in a live C string.
    let mut folder = opened(|| unsafe { libc::open(top.as_ptr(), LOOKUP) }).map_err(io)?;
    for part in folders {
        let name = named(part)?;
        let at = folder.as_raw_fd();
        // SAFETY: an open folder's descriptor and a name in a live C string.
        folder = opened(|| unsafe { libc::openat(at, name.as_ptr(), LOOKUP) }).map_err(io)?;
    }
    let name = named(last)?;
    let at = folder.as_raw_fd();
    // Looked at before it is opened: what is no plain file (a device, a
    // pipe, a socket, a folder, a link) is never opened at all, since a
    // device may act when it is (a serial port resets its board). The
    // file is looked at again once open (`open_plain_file`).
    // SAFETY: a zeroed `stat` is a valid value to fill.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: an open folder's descriptor, a name in a live C string and a `stat` to fill.
    if unsafe { libc::fstatat(at, name.as_ptr(), &mut stat, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(io(std::io::Error::last_os_error()));
    }
    match stat.st_mode & libc::S_IFMT {
        libc::S_IFREG => {}
        // Swapped for a link since it was resolved: never followed.
        libc::S_IFLNK => return Err(format!("{display_path}: a link, never followed")),
        _ => return Err(format!("{display_path} is not a file")),
    }
    // SAFETY: as above.
    let file = opened(|| unsafe { libc::openat(at, name.as_ptr(), FILE) }).map_err(io)?;
    Ok(std::fs::File::from(file))
}

/// [`open_resolved`] on Windows: `resolved` (a full `X:\…` path, or its
/// verbatim `\\?\X:\…` form, links followed) from its drive's root, a part
/// at a time, each opened relative to the folder before it (`NtCreateFile`)
/// and never through a reparse point: a junction, a mount point or a link
/// swapped in on the way since it was resolved is refused, never followed
/// (a Cloud Files placeholder, which Windows hides as a reparse point, is a
/// plain file: it redirects nowhere, and reading it may download it). Every name is held to what Windows opens as written (no
/// stream, no DOS device, no trailing dot or space), and a UNC share, a
/// device path or a network drive is never opened. The last part is looked
/// at before it is opened, and opened only as a plain file.
#[cfg(windows)]
fn open_resolved(resolved: &Path, display_path: &str) -> Result<std::fs::File, String> {
    use pill_platform::sealed_root::{at, windows_absolute};
    use std::ffi::OsStr;
    let io = |err: std::io::Error| os_failed(display_path, err);
    let (letter, parts) = windows_absolute(resolved).map_err(|_| format!("{display_path} is not inside a place this request may read"))?;
    let Some((last, folders)) = parts.split_last() else {
        return Err(format!("{display_path} is not a file"));
    };
    let mut folder = at::open_drive_root(letter).map_err(io)?;
    for part in folders {
        folder = at::pass_dir(&folder, OsStr::new(part)).map_err(io)?;
    }
    let last = OsStr::new(last);
    match at::stat(&folder, last).map_err(io)?.kind {
        at::Kind::File => {}
        // Swapped for a reparse point since it was resolved: never followed.
        at::Kind::Link => return Err(format!("{display_path}: a link, never followed")),
        _ => return Err(format!("{display_path} is not a file")),
    }
    at::open_file(&folder, last, at::OpenFile::read()).map_err(io)
}

/// Elsewhere nothing is opened: no walker holds a read to its place.
#[cfg(not(any(unix, windows)))]
fn open_resolved(_resolved: &Path, display_path: &str) -> Result<std::fs::File, String> {
    Err(format!("{display_path}: files are read on Unix and Windows only"))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

// --- a search --------------------------------------------------------------------

/// Search a folder. Each match goes to `found` as it is found; the search
/// ends at its end, at its limit, or when `stop` is set.
pub fn search(order: &SearchFiles, stop: &AtomicBool, found: Sender<FileMatch>) -> SearchEnd {
    search_walled(order, None, &|_, _| false, stop, found)
}

/// A file a search never reads, by its path and what it is (the node's
/// host proof, say), whatever folder it lies in.
pub type Passed<'a> = dyn Fn(&Path, &std::fs::Metadata) -> bool + Sync + 'a;

/// As [`search`], for a search the node makes as an agent's or a member's
/// own read (`order.unrestricted`): any folder the node's user may read,
/// held to `walls` for an agent's ([`Walls`]): a folder walled is never
/// gone into, a file walled (Pill's record by any name) never read, and no
/// path of either is named; nor is a file `passed` says. Without
/// `unrestricted`, inside `within` as [`search`].
pub fn search_walled(order: &SearchFiles, walls: Option<&Walls>, passed: &Passed<'_>, stop: &AtomicBool, found: Sender<FileMatch>) -> SearchEnd {
    search_in_walled(order, None, None, walls, passed, stop, found)
}

/// As [`search_walled`], for a search held to `within` on a node whose own
/// `threads` folder is `threads`, for the thread it gave `own`: that folder
/// is a place too, and is searched but for what holds secrets there
/// ([`Places::in_state`]). Held to `walls` inside `within` all the same.
pub fn search_in_walled(order: &SearchFiles, own: Option<&Path>, threads: Option<&Path>, walls: Option<&Walls>, passed: &Passed<'_>, stop: &AtomicBool, found: Sender<FileMatch>) -> SearchEnd {
    let began = Instant::now();
    let mut end = match search_inner(order, own, threads, walls, passed, stop, found) {
        Ok(end) => end,
        Err(why) => SearchEnd { via: "walk".into(), error: Some(why), ..SearchEnd::default() },
    };
    // Stopped only when the stop cut it short: one that came after the last
    // match was found ended nothing.
    end.stopped = end.stopped && !end.limited;
    end.ms = began.elapsed().as_millis() as u64;
    end
}

/// What the matching needs, made once.
struct Query {
    names: regex::Regex,
    contents: regex::bytes::Regex,
}

impl Query {
    fn of(order: &SearchFiles) -> Result<Self, String> {
        let pattern = if order.regex { order.query.clone() } else { regex::escape(&order.query) };
        if order.query.is_empty() {
            return Err("the search names nothing to look for".into());
        }
        let case = order.case.unwrap_or_else(|| order.query.chars().any(char::is_uppercase));
        let names = regex::RegexBuilder::new(&pattern).case_insensitive(!case).build().map_err(|err| err.to_string())?;
        let contents = regex::bytes::RegexBuilder::new(&pattern)
            .case_insensitive(!case)
            .multi_line(true)
            .build()
            .map_err(|err| err.to_string())?;
        Ok(Query { names, contents })
    }
}

/// How far a search has gone, shared by the threads that walk.
struct Tally {
    files: AtomicU64,
    matches: AtomicU64,
    limit: u64,
    limited: AtomicBool,
    /// A stop was seen before the search had gone through everything.
    cut: AtomicBool,
}

impl Tally {
    /// Whether to stop here, noting that the search was cut short.
    fn stopping(&self, stop: &AtomicBool) -> bool {
        let stopping = stop.load(Ordering::Acquire);
        if stopping {
            self.cut.store(true, Ordering::Release);
        }
        stopping
    }

    /// Count one match; false once the limit is passed.
    fn take(&self, stop: &AtomicBool) -> bool {
        let n = self.matches.fetch_add(1, Ordering::AcqRel) + 1;
        if n > self.limit {
            self.matches.fetch_sub(1, Ordering::AcqRel);
            self.limited.store(true, Ordering::Release);
            stop.store(true, Ordering::Release);
            return false;
        }
        if n == self.limit {
            self.limited.store(true, Ordering::Release);
            stop.store(true, Ordering::Release);
        }
        true
    }
}

fn search_inner(order: &SearchFiles, own: Option<&Path>, threads: Option<&Path>, walls: Option<&Walls>, passed: &Passed<'_>, stop: &AtomicBool, found: Sender<FileMatch>) -> Result<SearchEnd, String> {
    let mut root_verdict = None;
    let places = if order.unrestricted { None } else { Some(Places::in_state(&order.within, own, threads)?) };
    held_to_host(walls, &order.folder, HostUse::Search)?;
    let folder = match &places {
        None => resolve_unrestricted(&order.folder)?,
        Some(places) => places.inside(&order.folder)?,
    };
    if let Some(walls) = walls {
        root_verdict = Some(walls.verdict(&folder, false, &order.folder)?);
        walls.host_folder(&folder, &order.folder, HostUse::Search)?;
    }
    // What is never read: inside a thread's own folder, what holds secrets
    // there, though that folder lies in Pill's own state.
    let never = |path: &Path| places.as_ref().map_or_else(|| denied(path), |places| places.hides(path));
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", order.folder));
    }
    let query = Query::of(order)?;
    let glob = order.glob.as_deref().filter(|glob| !glob.trim().is_empty()).map(glob::Glob::new).transpose()?;
    let context = order.context_lines.unwrap_or(0).min(pill_proto::wire::SEARCH_CONTEXT_MOST) as usize;
    let shown = folder.to_string_lossy().into_owned();
    let with_folder = |mut end: SearchEnd| {
        end.folder = Some(shown.clone());
        end
    };
    let tally = Tally {
        files: AtomicU64::new(0),
        matches: AtomicU64::new(0),
        limit: order.limit.map_or(MATCHES, |limit| (limit as u64).clamp(1, MATCHES_MOST)),
        limited: AtomicBool::new(false),
        cut: AtomicBool::new(false),
    };
    let mut fell_back = None;
    // The system's index knows no walls: an agent's search walks.
    if order.index && order.what == SearchWhat::Names && walls.is_none() && glob.is_none() {
        match index::names(&folder, order) {
            Ok((via, paths)) => {
                for path in paths {
                    if tally.stopping(stop) {
                        break;
                    }
                    if never(&path) {
                        continue;
                    }
                    tally.files.fetch_add(1, Ordering::Relaxed);
                    let Some(relative) = relative(&folder, &path) else { continue };
                    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                    if query.names.is_match(&name) && tally.take(stop) {
                        let _ = found.send(FileMatch { path: relative, ..FileMatch::default() });
                    }
                }
                return Ok(with_folder(end_of(via, None, &tally)));
            }
            Err(why) => fell_back = Some(why),
        }
    }
    let walker = ignore::WalkBuilder::new(&folder)
        .hidden(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .require_git(false)
        .follow_links(false)
        // A machine-wide search (`/`, `~`) never wanders onto `/proc`,
        // `/sys`, a network share or another disk mounted below.
        .same_file_system(order.unrestricted || walls.is_some())
        .threads(std::thread::available_parallelism().map_or(4, |n| n.get()).min(12))
        .build_parallel();
    let (query, tally, folder) = (Arc::new(query), Arc::new(tally), Arc::new(folder));
    let what = order.what;
    // The folders walls make a `threads` folder of by what they are (one
    // reached by another name): a file straight inside one is no thread's.
    // The walk's own folder among them when it is one: a file straight
    // inside it is no thread's either.
    let parents: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(if root_verdict == Some(Verdict::ThreadsParent) { vec![folder.to_path_buf()] } else { Vec::new() });
    let look = Look { walls, passed, glob: glob.as_ref(), context, parents: &parents };
    {
        walker.run(|| {
            let (query, tally, folder, found) = (query.clone(), tally.clone(), folder.clone(), found.clone());
            let mut buffer = Vec::new();
            let look = &look;
            let never = &never;
            Box::new(move |entry| {
                if tally.stopping(stop) {
                    return ignore::WalkState::Quit;
                }
                let Ok(entry) = entry else { return ignore::WalkState::Continue };
                if entry.depth() == 0 {
                    return ignore::WalkState::Continue;
                }
                if never(entry.path()) {
                    return ignore::WalkState::Skip;
                }
                let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
                if !look.open(entry.path(), is_dir) {
                    return ignore::WalkState::Skip;
                }
                let is_file = entry.file_type().is_some_and(|kind| kind.is_file());
                let Some(relative) = relative(&folder, entry.path()) else { return ignore::WalkState::Continue };
                let kept = look.glob.is_none_or(|glob| glob.matches(&relative));
                match what {
                    SearchWhat::Names => {
                        tally.files.fetch_add(1, Ordering::Relaxed);
                        let name = entry.file_name().to_string_lossy();
                        if kept && query.names.is_match(&name) && (!is_file || look.readable(entry.path())) && tally.take(stop) {
                            let _ = found.send(FileMatch { path: relative, ..FileMatch::default() });
                        }
                    }
                    SearchWhat::Contents if is_file && kept => {
                        tally.files.fetch_add(1, Ordering::Relaxed);
                        search_file(entry.path(), &relative, &query.contents, &mut buffer, &tally, stop, &found, look);
                    }
                    SearchWhat::Contents => {}
                }
                ignore::WalkState::Continue
            })
        });
    }
    Ok(with_folder(end_of("walk", fell_back, &tally)))
}

/// What a search's walk is held to beside its query: the walls of an
/// agent's search, the files it never reads, its glob, and the lines of
/// context it gives.
struct Look<'a> {
    walls: Option<&'a Walls>,
    passed: &'a Passed<'a>,
    glob: Option<&'a glob::Glob>,
    context: usize,
    parents: &'a std::sync::Mutex<Vec<PathBuf>>,
}

impl Look<'_> {
    /// Whether the walk may go on with `path`: a folder held to the walls
    /// by what it really is, a file by its name and its folder.
    fn open(&self, path: &Path, is_dir: bool) -> bool {
        let Some(walls) = self.walls else { return true };
        if walls.unsearched(path) {
            return false;
        }
        if is_dir {
            return match walls.verdict(path, false, "") {
                Ok(Verdict::ThreadsParent) => {
                    self.parents.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(path.to_path_buf());
                    true
                }
                Ok(_) => true,
                Err(_) => false,
            };
        }
        if walls.by_name(path) == Verdict::Walled {
            return false;
        }
        let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
        !self.parents.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&parent)
    }

    /// Whether a file that was opened (or is named) may be read or said:
    /// never one `passed` names, nor (walled) Pill's record by any name.
    fn readable_file(&self, path: &Path, file: &std::fs::File) -> bool {
        let Ok(meta) = file.metadata() else { return false };
        if (self.passed)(path, &meta) {
            return false;
        }
        #[cfg(any(unix, windows))]
        if self.walls.is_some_and(|walls| walls.is_record_file(file) || walls.vault_link(file) != VaultLink::No) {
            return false;
        }
        true
    }

    /// As [`Look::readable_file`], by its path: for a name search. A plain
    /// file the walk came to, or it is not said: one swapped since for a link
    /// is not followed, and for a pipe or a device is not waited on.
    fn readable(&self, path: &Path) -> bool {
        match open_walked(path) {
            Ok(file) => file.metadata().is_ok_and(|meta| meta.is_file()) && self.readable_file(path, &file),
            // Not opened (a permission): its name is the user's to see.
            Err(_) => std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && !(self.passed)(path, &meta)),
        }
    }
}

/// A file a walk came to, opened to read: never through a link, and never
/// waiting on a pipe.
fn open_walked(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC).open(path)
    }
    #[cfg(not(unix))]
    pill_platform::sealed_root::open_no_follow(std::fs::OpenOptions::new().read(true), path, false)
}

fn end_of(via: &str, fell_back: Option<String>, tally: &Tally) -> SearchEnd {
    SearchEnd {
        via: via.into(),
        fell_back,
        files: tally.files.load(Ordering::Acquire),
        matches: tally.matches.load(Ordering::Acquire),
        limited: tally.limited.load(Ordering::Acquire),
        stopped: tally.cut.load(Ordering::Acquire),
        ..SearchEnd::default()
    }
}

/// `path` from the searched folder, with `/`.
fn relative(folder: &Path, path: &Path) -> Option<String> {
    let rest = path.strip_prefix(folder).ok()?;
    let parts: Vec<String> = rest.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Each line of a file that matches, the first match in it. The whole file
/// is matched at once, as ripgrep does, and only lines that match are cut
/// out; a file that looks binary is left alone.
#[allow(clippy::too_many_arguments)]
fn search_file(path: &Path, relative: &str, regex: &regex::bytes::Regex, buffer: &mut Vec<u8>, tally: &Tally, stop: &AtomicBool, found: &Sender<FileMatch>, look: &Look<'_>) {
    buffer.clear();
    // A file swapped since the walk for a link or a pipe is passed over.
    let Ok(mut file) = open_walked(path) else { return };
    let Ok(meta) = file.metadata() else { return };
    // Only a plain file, and never one too large to read whole: its size
    // looked at before a byte of it is read.
    if !meta.is_file() || meta.len() > SEARCH_FILE_MOST {
        return;
    }
    if !look.readable_file(path, &file) {
        return;
    }
    // Its first bytes first: one that looks binary is never read further.
    if buffer.capacity() > SEARCH_BUFFER_KEPT {
        *buffer = Vec::new();
    }
    if (&mut file).take(BINARY_PROBE as u64).read_to_end(buffer).is_err() || memchr::memchr(0, buffer).is_some() {
        return;
    }
    if buffer.len() == BINARY_PROBE && (&mut file).take(SEARCH_FILE_MOST).read_to_end(buffer).is_err() {
        return;
    }
    let mut line = 1u64;
    let mut counted_to = 0usize;
    let mut last_line_end = 0usize;
    for hit in regex.find_iter(buffer) {
        if hit.start() < last_line_end {
            continue;
        }
        if tally.stopping(stop) {
            return;
        }
        line += memchr::memchr_iter(b'\n', &buffer[counted_to..hit.start()]).count() as u64;
        counted_to = hit.start();
        let start = memchr::memrchr(b'\n', &buffer[..hit.start()]).map_or(0, |n| n + 1);
        let end = memchr::memchr(b'\n', &buffer[hit.start()..]).map_or(buffer.len(), |n| hit.start() + n);
        last_line_end = end + 1;
        if !tally.take(stop) {
            return;
        }
        let said = |from: usize, to: usize| -> String { String::from_utf8_lossy(&buffer[from..to]).trim_end_matches('\r').chars().take(LINE_CHARS).collect() };
        let text = said(start, end);
        let (before, after) = if look.context > 0 {
            // The lines before, nearest last, and after, nearest first.
            let mut before = Vec::new();
            let mut at = start;
            while before.len() < look.context && at > 0 {
                let from = memchr::memrchr(b'\n', &buffer[..at - 1]).map_or(0, |n| n + 1);
                before.push(said(from, at - 1));
                at = from;
            }
            before.reverse();
            let mut after = Vec::new();
            let mut at = end;
            while after.len() < look.context && at < buffer.len() {
                let from = at + 1;
                if from >= buffer.len() {
                    break;
                }
                let to = memchr::memchr(b'\n', &buffer[from..]).map_or(buffer.len(), |n| from + n);
                after.push(said(from, to));
                at = to;
            }
            (Some(before), Some(after))
        } else {
            (None, None)
        };
        let _ = found.send(FileMatch { path: relative.to_owned(), line: Some(line), column: Some((hit.start() - start) as u64), text: Some(text), context_before: before, context_after: after });
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, windows))]
mod windows_ntfs_tests;
