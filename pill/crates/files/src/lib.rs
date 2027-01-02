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
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;

use pill_proto::node_files::{host_link_unsure, host_never_read, host_read, is_public_key_name, is_ssh_folder, HostRead};
use pill_proto::wire::{FileKind, FileMatch, FilePiece, FolderEntry, FolderPage, ListFolder, ReadFile, SearchEnd, SearchFiles, SearchWhat};

pub mod app_bundle;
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

    fn inside_under(&self, path: &str) -> Result<(PathBuf, PathBuf), String> {
        self.inside_beside(path, &Beside::now())
    }

    /// As [`Places::inside`], with the place (resolved) it lies inside: the
    /// outermost one that holds it. A file is then opened a folder at a time
    /// ([`open_file_under`]), so nothing swapped along the way since it was
    /// resolved leads anywhere else.
    fn inside_beside(&self, path: &str, look: &Beside) -> Result<(PathBuf, PathBuf), String> {
        look.looked(path)?;
        let expanded = expand(path);
        // On Windows, held to what Windows opens as written before it
        // resolves it: resolving drops a `::$DATA` or a trailing dot unseen.
        #[cfg(windows)]
        if pill_platform::sealed_root::check_windows_input(&expanded).is_err() {
            return Err(format!("{path} is not inside a place this request may read"));
        }
        let resolved = std::fs::canonicalize(&expanded).map_err(|err| os_failed(path, err))?;
        if let Some(secret) = self.in_own_beside(&resolved, look) {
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
        if denied(&resolved) || look.shut(&resolved, None) {
            return Err(format!("{path} holds keys, logins or Pill's own state, and is never read"));
        }
        Ok((root.clone(), resolved))
    }

    /// Whether `path` (resolved, or a name in a resolved folder) lies inside
    /// one of the places inside a thread's own folder, and if so whether it
    /// holds secrets there: by its path alone.
    fn in_own(&self, path: &Path) -> Option<bool> {
        self.own_of(path).map(|(_, secret)| secret)
    }

    fn own_of(&self, path: &Path) -> Option<(&Path, bool)> {
        let (_, own) = self.owns.iter().find(|(place, _)| path.starts_with(place))?;
        let rest = path.strip_prefix(own).ok()?;
        Some((own, pill_proto::path_is_secret(&rest.to_string_lossy().replace('\\', "/"))))
    }

    /// [`Places::in_own`], and whether it is something never read that is
    /// mounted there.
    fn in_own_beside(&self, path: &Path, look: &Beside) -> Option<bool> {
        self.own_of(path).map(|(own, secret)| secret || look.shut(path, Some(own)))
    }

    /// Whether `resolved` (links followed) lies inside one of the places
    /// and is not one that is never read, as [`Places::inside`] takes it.
    pub fn holds(&self, resolved: &Path) -> bool {
        self.holds_beside(resolved, &Beside::now())
    }

    fn holds_beside(&self, resolved: &Path, look: &Beside) -> bool {
        match self.in_own_beside(resolved, look) {
            Some(secret) => !secret,
            None => self.roots.iter().any(|root| resolved.starts_with(root)) && !denied(resolved) && !look.shut(resolved, None),
        }
    }

    /// Whether a name in a folder this read may list is left out: as
    /// [`denied`] says, or inside a thread's own folder, only one that holds
    /// secrets there.
    fn hides(&self, path: &Path, look: &Beside) -> bool {
        match self.in_own_beside(path, look) {
            Some(secret) => secret,
            None => denied(path) || look.shut(path, None),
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
    leads_to_secret_beside(link, own, &Beside::now())
}

/// [`leads_to_secret_in`], for a link of a walk that looks at many.
fn leads_to_secret_beside(link: &Path, own: Option<&Path>, look: &Beside) -> bool {
    leads_to_secret_via(link, own, look, link_looks(), LINK_WAIT, Arc::new(canonical))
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
fn leads_to_secret_via(link: &Path, own: Option<&Path>, look: &Beside, looks: &Arc<volumes::Inflight>, wait: std::time::Duration, resolve: Resolve) -> bool {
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
    leads_via(link, &owns, looks, wait, resolve, &|to| leads_into_secret(to, &owns, look))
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
/// anywhere else what [`denied`] says, by any other path too
/// ([`Beside::shut`]).
fn leads_into_secret(to: &Path, owns: &[PathBuf], look: &Beside) -> bool {
    if to.file_name().is_some_and(|name| recent::secret_name(&name.to_string_lossy())) {
        return true;
    }
    match owns.iter().find_map(|own| Some((own, to.strip_prefix(own).ok()?))) {
        Some((own, rest)) => pill_proto::path_is_secret(&rest.to_string_lossy().replace('\\', "/")) || look.shut(to, Some(own)),
        None => denied(to) || look.shut(to, None),
    }
}

/// Whether a resolved path is never read: inside one of [`never_read`],
/// or with a folder or file that holds secrets anywhere along it (a
/// `.ssh`, a keychain, a `.netrc`, a home folder's `.pill`), as
/// `pill_proto::path_is_secret` says. A `.pill` inside a project's folder
/// holds a thread's attachments, and is read like any other. By its name
/// alone, a Mac's second ones too ([`one_name`], [`by_number`]), with no look
/// at the disk: [`Whereabouts::denied`] looks.
pub fn denied(resolved: &Path) -> bool {
    let named = one_name(resolved);
    let compared = as_compared(&named);
    if by_number(resolved) || never_read_compared().iter().any(|never| compared.starts_with(never)) {
        return true;
    }
    pill_proto::path_is_secret(&named.to_string_lossy().replace('\\', "/"))
}

/// Whether `resolved` is a folder that holds (at or below it) a folder
/// that is never read ([`denied`]'s own roots: keys, logins, Pill's own
/// state): one moved or deleted whole would take that out of its name. By
/// its name alone, as [`denied`]: [`Whereabouts::holds_denied`] looks.
pub fn holds_denied(resolved: &Path) -> bool {
    let compared = as_compared(&one_name(resolved));
    never_read_compared().iter().any(|never| never.starts_with(&compared))
}

/// [`never_read`], each by its [`one_name`], [`as_compared`]: once, as every
/// name of a listing is held to them.
fn never_read_compared() -> &'static [PathBuf] {
    static COMPARED: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    COMPARED.get_or_init(|| never_read().iter().map(|never| as_compared(&one_name(never))).collect())
}

/// [`never_read`] and every folder above one, each once.
#[cfg(unix)]
fn never_read_and_above() -> &'static [PathBuf] {
    static ABOVE: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    ABOVE.get_or_init(|| {
        let all: std::collections::BTreeSet<&Path> = never_read().iter().flat_map(|never| never.ancestors()).collect();
        all.into_iter().map(Path::to_path_buf).collect()
    })
}

// --- the other names of a place -------------------------------------------------

/// Whether this system's drives take names that differ in case alone for one
/// (as they come: a drive set up to tell them apart is held to more, never
/// less).
const FOLDS_CASE: bool = cfg!(any(target_os = "macos", windows));

/// `path` by the one name its place is compared by: a Windows `\\?\` taken
/// off ([`shown_path`]), and a Mac's other name for its data volume
/// (`/System/Volumes/Data`, in any case), which `realpath` keeps. Never
/// another volume's (`/Volumes/<disk>`): that is another place.
fn one_name(path: &Path) -> PathBuf {
    let path = shown_path(path.to_path_buf());
    let mut parts = path.components();
    let on_data = parts.next() == Some(Component::RootDir) && ["System", "Volumes", "Data"].iter().all(|want| parts.next().is_some_and(|part| part.as_os_str().eq_ignore_ascii_case(want)));
    if on_data { Path::new("/").join(parts.as_path()) } else { path }
}

/// `path` as two are compared part by part: where drives fold case and
/// letters, as they read it.
fn as_compared(path: &Path) -> PathBuf {
    if FOLDS_CASE { PathBuf::from(pill_proto::wire::folded(&path.to_string_lossy()).to_lowercase()) } else { path.to_path_buf() }
}

/// Whether `path` names a file by its number on a Mac's volume
/// (`/.vol/<device>/<inode>`), past every folder it lies in: so nothing is
/// known of where it is, and it is never read or written. As it is written,
/// with no look at the disk: its `.` and `..` taken back, and refused for
/// passing one on the way too (`/.vol/1/2/../x`), which the system would look
/// at.
pub fn by_number(path: &Path) -> bool {
    // Where a Mac's volume has its `.vol`: at its root, and at its other name
    // for the data volume (and above that, where a `..` from it may lead).
    const VOLUME: [&str; 3] = ["System", "Volumes", "Data"];
    let path = shown_path(path.to_path_buf());
    let mut parts = path.components();
    if parts.next() != Some(Component::RootDir) {
        return false;
    }
    let mut way: Vec<&std::ffi::OsStr> = Vec::new();
    parts.any(|part| {
        match part {
            Component::Normal(name) => way.push(name),
            Component::ParentDir => drop(way.pop()),
            _ => {}
        }
        let Some((last, above)) = way.split_last() else { return false };
        last.eq_ignore_ascii_case(".vol") && matches!(above.len(), 0 | 2 | 3) && above.iter().zip(VOLUME).all(|(name, want)| name.eq_ignore_ascii_case(want))
    })
}

/// What of `path` is below `root` (empty: `root` itself), both by their
/// [`one_name`]; with `fold`, as a drive reads them that folds case and
/// letters.
fn below_named(path: &Path, root: &Path, fold: bool) -> Option<PathBuf> {
    let folded = |part: Component| pill_proto::wire::folded(&part.as_os_str().to_string_lossy()).to_lowercase();
    let mut rest = path.components();
    for want in root.components() {
        let part = rest.next()?;
        if part != want && !(fold && folded(part) == folded(want)) {
            return None;
        }
    }
    Some(rest.as_path().to_path_buf())
}

/// A place (resolved, or a name in a resolved folder, or in one as far as it
/// is there), looked at once, to be held to folders whatever name reaches it:
///
/// - by name, a Mac's second ones taken off, and in any case where drives
///   fold it (all there is to go by where nothing is there yet);
/// - on Unix, by what each folder above it is (its device and inode), so by
///   any name for the folder itself;
/// - on Linux, by where the mounts say it, and each folder above it, lies on
///   its disk ([`Mounts::lies`]), so by a bind mount of any folder below it
///   too, which no folder above tells. What is mounted in a folder from
///   elsewhere does not lie in it by its other names
///   ([`Whereabouts::mounted_at`] says of it);
/// - on Linux, by the layers an overlay is made of, where they are mounted too
///   ([`Mounts::aliases`]): a cloud sandbox's `/` is as a rule one, and what is
///   saved in its `upperdir` is saved in it.
///
/// The place itself is never followed when it is a link: where it leads is
/// not said by what is refused of it.
///
/// Places asked of together are looked at beside each other
/// ([`Whereabouts::beside`]): what is mounted, and what the folders they are
/// held to are, is then looked up once.
pub struct Whereabouts {
    path: PathBuf,
    named: PathBuf,
    look: Rc<Beside>,
    /// Itself and each folder above it that is there, the nearest first.
    #[cfg(unix)]
    above: Vec<(PathBuf, FolderId)>,
    /// What the mounts say of its path.
    #[cfg(target_os = "linux")]
    by_mounts: Rc<ByMounts>,
}

/// What the mounts say of a path, whatever is there: looked up once for every
/// place of that path looked at beside another ([`Mounts::of`]).
#[cfg(target_os = "linux")]
struct ByMounts {
    /// Itself, and the last folder on the way of each disk passed before, by
    /// where it lies, the nearest first ([`Mounts::way`]), each with where it
    /// lies by an overlay's layers after ([`Mounts::aliases`]).
    way: Vec<(PathBuf, Vec<Lies>)>,
    /// The other paths that lead here ([`Mounts::others`]), once asked for.
    others: std::cell::OnceCell<Vec<(PathBuf, PathBuf)>>,
    /// Those of them that say whose this place is ([`Mounts::wide`]).
    apart: std::cell::OnceCell<Vec<(PathBuf, PathBuf)>>,
    /// [`Whereabouts::mounted_at`], past no folder.
    mounted: std::cell::OnceCell<Vec<PathBuf>>,
}

/// What a folder is on disk: its device and inode.
#[cfg(unix)]
type FolderId = (u64, u64);

/// Where a path lies: a disk, and where on it.
#[cfg(target_os = "linux")]
type Lies = (String, PathBuf);

/// What is looked up once for places looked at beside each other: all those of
/// one read, listing or index walk, or of one thread of a search's.
#[derive(Default)]
struct Beside {
    #[cfg(target_os = "linux")]
    mounts: Mounts,
    /// What the walls these places are held to keep, by where it lies: of one
    /// [`Walls`] alone ([`Sight::of`]).
    #[cfg(target_os = "linux")]
    walled: std::cell::OnceCell<Held>,
    /// [`never_read`], by where each lies.
    #[cfg(target_os = "linux")]
    never: std::cell::OnceCell<Held>,
    /// The folders places are held to, by the path each is named by.
    #[cfg(unix)]
    roots: std::cell::RefCell<std::collections::HashMap<PathBuf, Rc<Root>>>,
}

/// A folder places are held to, as it is on disk, links to it followed.
#[cfg(unix)]
struct Root {
    #[cfg(target_os = "linux")]
    lies: Option<Lies>,
    id: std::cell::OnceCell<Option<FolderId>>,
}

/// What was mounted, and which layers were found of it, as one look had it
/// ([`Beside::table`]): what is told by that is so by any look that has the
/// same. Kept, it keeps none of that itself.
#[derive(Clone, Default)]
struct Table {
    #[cfg(target_os = "linux")]
    known: std::sync::Weak<Known>,
    #[cfg(target_os = "linux")]
    layers: std::sync::Weak<Layers>,
}

impl Table {
    fn is(&self, other: &Table) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.known.ptr_eq(&other.known) && self.layers.ptr_eq(&other.layers)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = other;
            true
        }
    }
}

impl Beside {
    fn now() -> Beside {
        #[cfg(target_os = "linux")]
        {
            Beside { mounts: Mounts::now(), ..Beside::default() }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Beside::default()
        }
    }

    /// What the system said when what is mounted could not be looked up, if it
    /// could not: then no place is known not to be one that is held, and each is
    /// taken for one.
    fn unread(&self) -> Option<i32> {
        #[cfg(target_os = "linux")]
        {
            // (With the layers, which are asked of nearly every place.)
            if self.mounts.unread.is_none() {
                self.mounts.layers();
            }
            self.mounts.unread.or(self.mounts.spent.get())
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }

    /// What this look had, to tell whether a later one has the same: none where
    /// it could not be looked up ([`Beside::unread`]).
    fn table(&self) -> Option<Table> {
        if self.unread().is_some() {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            Some(Table { known: Arc::downgrade(&self.mounts.known), layers: Arc::downgrade(self.mounts.layers()) })
        }
        #[cfg(not(target_os = "linux"))]
        {
            Some(Table::default())
        }
    }

    /// Refused, in the system's own words, where what is mounted could not be
    /// looked up ([`Beside::unread`]): so of any path alike, asked for as
    /// `shown`.
    fn looked(&self, shown: &str) -> Result<(), String> {
        self.unread().map_or(Ok(()), |code| Err(os_failed(shown, std::io::Error::from_raw_os_error(code))))
    }

    /// Whether `path` (resolved, or a name in a resolved folder) is never read
    /// for where it lies, by another path than its own: in a folder that is
    /// never read, by a mount or an overlay's layer, or in what is mounted in
    /// one. With `own`, the thread's own folder it is in by its path, only by
    /// what is mounted below that one: that folder may lie in `~/.pill`. What
    /// its path says is [`denied`]'s.
    ///
    /// A project mounted in a thread's own folder is no more shut for it where
    /// it is from ([`in_a_threads_folder`]).
    fn shut(&self, path: &Path, own: Option<&Path>) -> bool {
        if self.unread().is_some() {
            return true;
        }
        #[cfg(target_os = "linux")]
        {
            let mounts = &self.mounts;
            if mounts.once(path) {
                return false;
            }
            let held = self.never.get_or_init(|| Held::of(mounts, never_read().iter().map(|never| (never.as_path(), Keeps::Never))));
            let own_lies = own.and_then(|own| mounts.lies(own));
            let kept = |lies: &Lies| !own_lies.as_ref().is_some_and(|(disk, at)| *disk == lies.0 && lies.1.starts_with(at)) && held.at(lies).next().is_some();
            let way = mounts.way(path);
            let stays_in_own = own.zip(own_lies.as_ref()).is_some_and(|(own, own_lies)| way.first().is_some_and(|(at, lies)| at == path && stays(path, lies, own, own_lies)));
            if way.iter().filter(|(above, lies)| passes(above, lies, own, own_lies.as_ref())).any(|(above, lies)| mounts.placed(path, above, lies).iter().any(&kept)) {
                return true;
            }
            let carried = |way: &Way| stays_in_own && own.is_some_and(|own| only_with(path, own, &way.on, &way.other));
            mounts.ways_to(path).iter().filter(|way| !carried(way) && !in_a_threads_folder(&way.on) && !mounts.wide(way)).any(|way| denied(&way.other) || mounts.placed_above(way).iter().any(kept))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (path, own);
            false
        }
    }

    /// `path`, and each other path that leads there by which it has another device
    /// and inode: a file has one in an overlay, and another in the layer that
    /// keeps it, where a hard link to it has that one.
    fn each_number(&self, path: &Path) -> Vec<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            if !self.mounts.once(&resolved) {
                let id = |path: &Path| std::fs::symlink_metadata(path).ok().map(|meta| identity(&meta));
                let mut seen: Vec<(u64, u64)> = id(&resolved).into_iter().collect();
                let mut all = vec![path.to_path_buf()];
                for (_, other) in self.mounts.others(&resolved) {
                    if let Some(id) = id(&other).filter(|id| !seen.contains(id)) {
                        seen.push(id);
                        all.push(other);
                    }
                }
                return all;
            }
        }
        vec![path.to_path_buf()]
    }

    #[cfg(unix)]
    fn root(&self, root: &Path) -> Rc<Root> {
        if let Some(known) = self.roots.borrow().get(root) {
            return known.clone();
        }
        let looked = Rc::new(Root {
            #[cfg(target_os = "linux")]
            lies: self.mounts.lies(&std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())),
            id: std::cell::OnceCell::new(),
        });
        self.roots.borrow_mut().insert(root.to_path_buf(), looked.clone());
        looked
    }
}

/// Folders whose every file is kept from everyone ([`Whereabouts::covered_in`]).
pub struct KeptFolders<'a> {
    /// Those known by their paths, there or not.
    pub folders: &'a [PathBuf],
    /// The name of any other,
    pub named: fn(&std::ffi::OsStr) -> bool,
    /// and the file that is beside one that is kept.
    pub record: &'a str,
}

impl Whereabouts {
    pub fn of(path: &Path) -> Whereabouts {
        Whereabouts::seen(path, Rc::new(Beside::now()))
    }

    /// As [`Whereabouts::of`], for `path` looked at beside this place, with
    /// what was looked up for it.
    pub fn beside(&self, path: &Path) -> Whereabouts {
        Whereabouts::seen(path, self.look.clone())
    }

    /// What was looked up for this place, for one read to be held to walls by.
    /// Where a read was already (what is kept of its walls is of those alone:
    /// [`Beside`]'s `walled`), all of it is looked up anew.
    fn look_for_a_read(&self) -> Rc<Beside> {
        #[cfg(target_os = "linux")]
        if self.look.walled.get().is_some() {
            return Rc::new(Beside::now());
        }
        self.look.clone()
    }

    fn seen(path: &Path, look: Rc<Beside>) -> Whereabouts {
        Whereabouts {
            path: path.to_path_buf(),
            named: one_name(path),
            #[cfg(unix)]
            above: folders_above(path),
            #[cfg(target_os = "linux")]
            by_mounts: look.mounts.of(path),
            look,
        }
    }

    /// Refused, in the system's own words, where what is mounted could not be
    /// looked up: by what other names any place goes is then not known, and none
    /// is changed or told of. Said of the path asked for (`shown`).
    pub fn looked(&self, shown: &str) -> Result<(), String> {
        self.look.looked(shown)
    }

    /// The place, as it was given.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What of this place is below the folder `root` (empty: `root` itself),
    /// by any name; none when it is not inside it.
    pub fn below(&self, root: &Path) -> Option<PathBuf> {
        below_named(&self.named, &one_name(root), FOLDS_CASE).or_else(|| self.below_on_disk(root, None))
    }

    /// [`Whereabouts::below`], by each name that says so, not by one alone: a
    /// place may be in `root` by its path, and in another folder of `root`'s by
    /// what is mounted on the way. With `past`, a folder it is in by its path,
    /// only by way of what is mounted below that one.
    pub fn every_below(&self, root: &Path, past: Option<&Path>) -> Vec<PathBuf> {
        let named = past.is_none().then(|| below_named(&self.named, &one_name(root), FOLDS_CASE)).flatten();
        let mut all: Vec<PathBuf> = named.into_iter().collect();
        #[cfg(unix)]
        {
            let known = self.look.root(root);
            #[cfg(target_os = "linux")]
            if let Some(lies) = &known.lies {
                all.extend(self.rests_in(lies, past));
            }
            all.extend(self.rests_by_id(root, &known, past));
        }
        let mut seen = std::collections::HashSet::new();
        all.retain(|rest| seen.insert(rest.clone()));
        all
    }

    /// The other paths that lead to this place, but by a mount of the whole
    /// machine, or of a folder that holds the very place it is mounted on
    /// ([`Mounts::wide`]): `/` bound at `/etc/chroot` makes `/work` no folder of
    /// the system's.
    pub fn other_names(&self) -> impl Iterator<Item = &Path> {
        #[cfg(target_os = "linux")]
        {
            self.apart().iter().map(|(_, other)| other.as_path())
        }
        #[cfg(not(target_os = "linux"))]
        {
            std::iter::empty()
        }
    }

    /// [`Whereabouts::other_names`], for a place in the folder `own` by its path:
    /// not those it has only as `own` itself has another, in a folder mounted
    /// elsewhere with `own` in it: those are [`Whereabouts::carried_from`]'s. By
    /// `own`'s own mount, or by one of what is in it, it is found there for
    /// itself.
    pub fn names_past(&self, own: &Path) -> impl Iterator<Item = &Path> {
        #[cfg(target_os = "linux")]
        {
            let own = own.to_path_buf();
            let stays = self.stays_in(&own);
            self.apart().iter().filter(move |(on, other)| !(stays && self.carried_with(&own, on, other))).map(|(_, other)| other.as_path())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = own;
            std::iter::empty()
        }
    }

    /// Every other path that leads to this place, by a mount of the whole
    /// machine too.
    pub fn all_names(&self) -> impl Iterator<Item = &Path> {
        #[cfg(target_os = "linux")]
        {
            self.others().iter().map(|(_, other)| other.as_path())
        }
        #[cfg(not(target_os = "linux"))]
        {
            std::iter::empty()
        }
    }

    /// Whether `other`, a path that leads here by what is mounted at `on`, does
    /// only as what is mounted there holds `own`, which this place is in with
    /// nothing mounted between.
    #[cfg(target_os = "linux")]
    fn carried_with(&self, own: &Path, on: &Path, other: &Path) -> bool {
        only_with(&self.path, own, on, other)
    }

    /// Where the folder `own` is found too, for a place in it with nothing
    /// mounted between, only as a folder that holds `own` is mounted there: each
    /// after where that is mounted ([`Whereabouts::names_past`] leaves these
    /// out). What is saved in `own` is saved there, so whose that makes it is
    /// for the caller to say, by the folder found there
    /// ([`Whereabouts::found_with`]).
    pub fn carried_from(&self, own: &Path) -> Vec<(PathBuf, PathBuf)> {
        #[cfg(target_os = "linux")]
        {
            let Some(rest) = self.path.strip_prefix(own).ok().filter(|_| self.stays_in(own)) else { return Vec::new() };
            let carried = self.apart().iter().filter(|(on, other)| self.carried_with(own, on, other));
            each_once(carried.filter_map(|(on, other)| Some((on.clone(), before(other, rest)?.to_path_buf()))))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = own;
            Vec::new()
        }
    }

    /// The folder highest up that `there`, another path to the folder `own`, is
    /// found by with it: each folder between is the one of that name above `own`
    /// (`/mnt/home` for `/mnt/home/.pill/node/threads/x`, the home mounted
    /// there). So what is below it on the way says no more than `own`'s own path
    /// does. `there` itself, where `own` alone is mounted there, or where it is
    /// not known what the folder above is.
    ///
    /// By a layer that only may be one ([`Mounts::layers_looked_for`]), no higher
    /// than where the disk `there` is on is mounted, and only where `there` is
    /// `own` itself in a layer of the overlay that is on, or the other way round:
    /// each folder up to that is then `own`'s too. What is mounted at `there` from
    /// elsewhere is lifted out of no folder by it.
    pub fn found_with(&self, there: &Path, own: &Path) -> PathBuf {
        #[cfg(target_os = "linux")]
        {
            let mounts = &self.look.mounts;
            let lies = |path: &Path| mounts.lies(path).map(|lies| mounts.aliases_for_certain(&lies)).unwrap_or_default();
            let same = |one: &Path, other: &Path| {
                let (one, other) = (lies(one), lies(other));
                one.first().is_some_and(|at| other.contains(at)) || other.first().is_some_and(|at| one.contains(at))
            };
            let all = &mounts.layers().all;
            let copy = |one: &Lies, of: &Lies| one != of && (all.made_from(of).contains(one) || all.made_from(one).contains(of));
            let top = mounts.passed(there).last().map(|(at, _)| *at);
            let mut copied = mounts.lies(there).zip(mounts.lies(own)).filter(|(there, own)| copy(there, own));
            let (mut there, mut own) = (there, own);
            while let (Some(above), Some(own_above)) = (there.parent(), own.parent()) {
                if there.file_name() != own.file_name() {
                    break;
                }
                // One folder up on both disks, with nothing mounted between.
                let up = |lies: Lies| Some((lies.0, lies.1.parent()?.to_path_buf()));
                copied = copied
                    .and_then(|(there, own)| up(there).zip(up(own)))
                    .filter(|(there, own)| top.is_some_and(|top| above.starts_with(top)) && mounts.lies(above).as_ref() == Some(there) && mounts.lies(own_above).as_ref() == Some(own));
                if copied.is_none() && !same(above, own_above) {
                    break;
                }
                (there, own) = (above, own_above);
            }
            there.to_path_buf()
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = own;
            there.to_path_buf()
        }
    }

    /// What of this place is below each of `roots` that it is in
    /// ([`Whereabouts::every_below`]), by its own path and by every other one
    /// that leads here: so where a disk mounted in one is mounted elsewhere too.
    pub fn below_by_any_path(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut all: Vec<PathBuf> = roots.iter().flat_map(|root| self.every_below(root, None)).collect();
        #[cfg(target_os = "linux")]
        if !self.look.mounts.once(&self.path) {
            let mounts = &self.look.mounts;
            let kept: Vec<Lies> = roots.iter().filter_map(|root| self.look.root(root).lies.clone()).collect();
            let others = mounts.ways_to(&self.path).into_iter().flat_map(|way| mounts.placed_above(&way)).collect::<Vec<_>>();
            all.extend(others.iter().flat_map(|(disk, at)| kept.iter().filter(move |(theirs, _)| theirs == disk).filter_map(move |(_, root)| Some(at.strip_prefix(root).ok()?.to_path_buf()))));
        }
        all
    }

    /// What the file here is on disk, a link to it followed: its device and
    /// inode, and those it has in each layer it is kept in. Empty when none is
    /// here.
    #[cfg(unix)]
    pub fn numbers(&self) -> Vec<(u64, u64)> {
        self.look.each_number(&self.path).iter().filter_map(|path| std::fs::metadata(path).ok()).map(|meta| identity(&meta)).collect()
    }

    /// Whether `inner` is this place or lies inside it, by any name, mounted
    /// in it from elsewhere too.
    pub fn holds(&self, inner: &Path) -> bool {
        let inner = self.beside(inner);
        #[cfg(target_os = "linux")]
        if inner.others().iter().any(|(_, other)| other.starts_with(&self.path)) {
            return true;
        }
        below_named(&inner.named, &self.named, FOLDS_CASE).is_some() || inner.lies_in(self)
    }

    /// The other paths that lead to this place, each after where what it lies
    /// in is mounted for it ([`Mounts::others`]).
    #[cfg(target_os = "linux")]
    fn others(&self) -> &[(PathBuf, PathBuf)] {
        self.by_mounts.others.get_or_init(|| self.look.mounts.others(&self.path))
    }

    /// [`Whereabouts::others`], but those by a wide mount ([`Mounts::wide`]).
    #[cfg(target_os = "linux")]
    fn apart(&self) -> &[(PathBuf, PathBuf)] {
        self.by_mounts.apart.get_or_init(|| {
            let mounts = &self.look.mounts;
            each_once(mounts.ways_to(&self.path).into_iter().filter(|way| !mounts.wide(way)).map(|way| (way.on, way.other)))
        })
    }

    /// Where what this place lies in is mounted too, for each other path that
    /// leads here; and where a disk passed on the way is, when this place is
    /// found there with it (a disk mounted in a folder that is one itself). Not
    /// where only the disk passed is: what is mounted on `/` is not where `/`
    /// alone is mounted. Nor by a mount of the whole machine, or of a folder
    /// that holds the very place it is mounted on ([`Mounts::wide`]): that says
    /// nothing of whose all on it is. With `past`, a folder it is in by its path,
    /// only by what is mounted below that one ([`Whereabouts::leaves_for`]), and
    /// by where that one, or a folder in it, is mounted itself: not a folder
    /// that holds it ([`Whereabouts::carried_from`]).
    /// Whose that makes it, is the caller's to say.
    pub fn mounted_at(&self, past: Option<&Path>) -> Vec<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            match past {
                None => self.by_mounts.mounted.get_or_init(|| self.mounted_past(None)).clone(),
                Some(_) => self.mounted_past(past),
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = past;
            Vec::new()
        }
    }

    #[cfg(target_os = "linux")]
    fn mounted_past(&self, past: Option<&Path>) -> Vec<PathBuf> {
        let mounts = &self.look.mounts;
        let own = past.filter(|own| self.stays_in(own));
        let mut on: Vec<PathBuf> = self.apart().iter().filter(|(on, other)| !own.is_some_and(|own| self.carried_with(own, on, other))).map(|(on, _)| on.clone()).collect();
        let own_lies = past.and_then(|own| mounts.lies(own));
        // The folders of the disks passed, each with this place's path from it.
        let passed = self.by_mounts.way.iter().filter(|(above, lies)| *above != self.path && passes(above, &lies[0], past, own_lies.as_ref()));
        let passed: Vec<(&Path, Vec<Told>, &Path)> = passed.filter_map(|(above, lies)| Some((above.as_path(), mounts.told(&lies[0]), self.path.strip_prefix(above).ok()?))).collect();
        if self.lies().is_some() {
            // One of them is found with this place in it only at a path that
            // leads here: so those are looked at, never each place it is
            // mounted (a folder may be mounted at hundreds without this disk).
            for (_, name) in self.others() {
                for (above, lies, rest) in &passed {
                    let Some(other) = before(name, rest).filter(|other| other != above) else { continue };
                    let way = mounts.passed(other);
                    let leads = |(at, mount): &(&Path, &Mount)| mount.lies(at, other).is_some_and(|theirs| lies.iter().any(|(lies, _)| *lies == theirs));
                    let apart = |(at, mount): &(&Path, &Mount)| mount.lies(at, other).is_some_and(|theirs| lies.iter().filter(|(lies, _)| *lies == theirs).any(|(_, from)| !mounts.wide(&Way::by(at, other, from))));
                    if way.last().is_some_and(leads) {
                        // (Each of them, where one is mounted on itself.)
                        on.extend(way.into_iter().filter(apart).map(|(at, _)| at.to_path_buf()));
                    }
                }
            }
        } else if let Some(here) = mounts.folder(&self.path) {
            // (Its own disk is not known: by the same folder of it.)
            for (above, _, rest) in passed {
                on.extend(mounts.ways_to(above).into_iter().filter(|way| !mounts.wide(way) && mounts.folder(&way.other.join(rest)).as_ref() == Some(&here)).map(|way| way.on));
            }
        }
        each_once(on)
    }

    /// Where something is mounted below this folder, by its path: what goes
    /// with it when it is moved.
    pub fn mounts_inside(&self) -> Vec<PathBuf> {
        self.mounts_inside_each([self.path.as_path()])
    }

    /// Where something is mounted below any of `folders`, as
    /// [`Whereabouts::mounts_inside`] says it of each: looked through once,
    /// however many they are.
    pub fn mounts_inside_each<'a>(&self, folders: impl IntoIterator<Item = &'a Path>) -> Vec<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let folders: std::collections::HashSet<&Path> = folders.into_iter().collect();
            let inside = |on: &&PathBuf| on.ancestors().skip(1).any(|above| folders.contains(above));
            self.look.mounts.seen().values().flatten().map(|(on, _)| on).filter(inside).cloned().collect()
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = folders;
            Vec::new()
        }
    }

    /// Where something is mounted that lies in one of `folders`, by what any
    /// folder on the way there is on its disk ([`Mounts::placed_above`]): over a
    /// folder mounted as one of them, which its path leads to no more. Where it
    /// is mounted over one that such a folder is in, where that would be in it.
    /// By any path that leads to one of these, a place is below one of `folders`
    /// ([`Whereabouts::below_by_any_path`]).
    pub fn mounts_lying_in_each(&self, folders: &[&Path]) -> Vec<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let mounts = &self.look.mounts;
            let kept: std::collections::HashSet<Lies> = folders.iter().filter_map(|folder| mounts.lies(folder)).collect();
            let mut all = Vec::new();
            // (Of any disk, one that is not known too: what is on the way says it.)
            for on in mounts.known.on.keys().filter(|on| mounts.passed(on).last().is_some_and(|(at, _)| at == on)) {
                for (disk, at) in mounts.way(on).iter().filter(|(above, _)| above != on).flat_map(|(above, lies)| mounts.placed(on, above, lies)) {
                    let there = kept.iter().filter(|(theirs, _)| *theirs == disk);
                    all.extend(there.filter_map(|(_, folder)| if at.starts_with(folder) { Some(on.clone()) } else { Some(joined(on, folder.strip_prefix(&at).ok()?)) }));
                }
            }
            each_once(all)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = folders;
            Vec::new()
        }
    }

    /// Each of `places` (resolved), and every other path that leads to one of
    /// them ([`Whereabouts::all_names`]). Those that lie at one place have the
    /// same names, and are asked of once: a folder may be mounted at hundreds.
    pub fn names_of_each(&self, places: impl IntoIterator<Item = PathBuf>) -> std::collections::BTreeSet<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let mounts = &self.look.mounts;
            let (mut all, mut asked) = (std::collections::BTreeSet::new(), std::collections::HashSet::new());
            for place in places {
                if mounts.lies(&place).is_some_and(|lies| asked.insert(lies)) {
                    all.extend(mounts.ways_to(&place).into_iter().map(|way| way.other));
                }
                all.insert(place);
            }
            all
        }
        #[cfg(not(target_os = "linux"))]
        {
            places.into_iter().collect()
        }
    }

    /// Each path something is mounted on that is in a folder `named` so by that
    /// path, or by where what is mounted there lies: with [`Whereabouts::all_names`]
    /// of each, wherever such a folder is that a mount leads into.
    pub fn mounts_named(&self, named: impl Fn(&std::ffi::OsStr) -> bool) -> Vec<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let mounts = &self.look.mounts;
            let is = |path: &Path| path.iter().any(&named);
            let from = |disk: &String, root: &Path| is(root) || mounts.aliases(&(disk.clone(), root.to_path_buf())).iter().any(|(_, at)| is(at));
            mounts.seen().iter().flat_map(|(disk, seen)| seen.iter().filter(move |(on, root)| is(on) || from(disk, root))).map(|(on, _)| on.clone()).collect()
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = named;
            Vec::new()
        }
    }

    /// Whether this place lies in a folder of `kept` that no path leads to as it
    /// is, or to all of it: something is mounted over it, over one it is in, or
    /// over one in it. What was there is still found where it was mounted before,
    /// and its disk says what it is. So is what was mounted in such a folder, and
    /// is covered there or with it.
    ///
    /// Of a folder known by its record alone, only while a path leads to that
    /// record: with both covered, nothing here tells it from any other of its name.
    pub fn covered_in(&self, kept: &KeptFolders) -> bool {
        #[cfg(target_os = "linux")]
        {
            let covered = Covered::of(&self.look.mounts, kept);
            let here = self.look.mounts.passed(&self.path).pop();
            self.lies().is_some_and(|lies| covered.aliases(lies).iter().any(|lies| covered.keeps(lies))) || here.is_some_and(|(at, mount)| covered.took(at, mount, &joined(&mount.root, self.path.strip_prefix(at).unwrap_or(Path::new("")))))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = kept;
            false
        }
    }

    /// Each path by which a place is [`Whereabouts::covered_in`] one of `kept`:
    /// all such places are at or below one of these, or below a folder of that
    /// name. More may be.
    pub fn names_covered_in(&self, kept: &KeptFolders) -> Vec<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let mounts = &self.look.mounts;
            let covered = Covered::of(mounts, kept);
            let took: Vec<(&Path, &Mount)> = covered.by_id.values().copied().filter(|(at, mount)| covered.took(at, mount, &mount.root)).collect();
            let beside = mounts.seen().iter().flat_map(|(disk, seen)| seen.iter().map(move |(on, root)| (on, (disk.clone(), root.clone()))));
            let beside = beside.filter(|(_, lies)| covered.aliases(lies).iter().any(|lies| covered.beside_record(lies))).map(|(on, _)| on.clone());
            let lies = covered.folders.iter().cloned().chain(took.iter().filter_map(|(at, mount)| mount.lies(at, at)));
            let found = mounts.found_from(lies.flat_map(|lies| covered.holds(&lies)));
            each_once(took.iter().map(|(at, _)| at.to_path_buf()).chain(beside).chain(found))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = kept;
            Vec::new()
        }
    }

    /// Where each of `folders`, or a part of it, is found, as it is under what is
    /// mounted over it too ([`Whereabouts::covered_in`]): none of what is mounted
    /// in one, nor an overlay made of a part of one, which has more in it.
    pub fn names_of_covered(&self, folders: &[PathBuf]) -> Vec<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let kept = KeptFolders { folders, named: |_| false, record: "" };
            let covered = Covered::of(&self.look.mounts, &kept);
            self.look.mounts.found_from(covered.folders.iter().flat_map(|lies| covered.aliases(lies)))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = folders;
            Vec::new()
        }
    }

    /// Where this folder, or one in it, is mounted, by any path: what is found
    /// there is moved from under it with this one. So too of each disk mounted
    /// in it, and of an overlay with a layer in it. But not where the whole
    /// machine is mounted, or a folder that holds the very place it is mounted
    /// on ([`Mounts::wide`]).
    pub fn mounts_of(&self) -> Vec<PathBuf> {
        self.mounts_of_each(&[self.path.as_path()])
    }

    /// Where any of `folders` is mounted, or a folder in it, as
    /// [`Whereabouts::mounts_of`] says it of each: looked through once, however
    /// many they are.
    pub fn mounts_of_each(&self, folders: &[&Path]) -> Vec<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let mounts = &self.look.mounts;
            let inside = self.mounts_inside_each(folders.iter().copied()).into_iter().filter_map(|on| Some((mounts.lies(&on)?, on))).filter(|(lies, on)| !mounts.says_nothing(lies, on));
            let moved: std::collections::BTreeSet<Lies> = folders.iter().filter_map(|folder| mounts.lies(folder)).chain(inside.map(|(lies, _)| lies)).collect();
            let mut held: std::collections::HashMap<Lies, std::collections::BTreeSet<Lies>> = std::collections::HashMap::new();
            for (at, from) in moved.iter().flat_map(|lies| mounts.holds(lies)) {
                held.entry(at).or_default().insert(from);
            }
            // What is mounted there is judged by what of the folder moved it
            // is, never by another layer of an overlay's: one made over the
            // whole machine keeps its changes in this folder alone.
            let of = |on: &Path, disk: &String, root: &Path| {
                let above = root.ancestors().filter_map(|at| Some((at, held.get(&(disk.clone(), at.to_path_buf()))?)));
                let mut from = above.flat_map(|(at, from)| from.iter().filter_map(move |(of, base)| Some((of.clone(), joined(base, root.strip_prefix(at).ok()?)))));
                from.any(|from| !mounts.says_nothing(&from, on))
            };
            mounts.seen().iter().flat_map(|(disk, seen)| seen.iter().filter(move |(on, root)| of(on, disk, root))).map(|(on, _)| on.clone()).collect()
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = folders;
            Vec::new()
        }
    }

    /// Where this place itself lies.
    #[cfg(target_os = "linux")]
    fn lies(&self) -> Option<&Lies> {
        self.all_lies().first()
    }

    /// Where this place itself lies, and by an overlay's layers
    /// ([`Mounts::aliases`]); empty where it is not known.
    #[cfg(target_os = "linux")]
    fn all_lies(&self) -> &[Lies] {
        self.by_mounts.way.first().filter(|(path, _)| *path == self.path).map_or(&[], |(_, lies)| lies)
    }

    /// Whether nothing is known to be mounted between `own` and this place, in
    /// it by its path: so what is `own`'s by its path is.
    pub fn stays_in(&self, own: &Path) -> bool {
        #[cfg(target_os = "linux")]
        if let (Some(lies), Some(own_lies)) = (self.lies(), self.look.mounts.lies(own)) {
            return stays(&self.path, lies, own, &own_lies);
        }
        self.path == own
    }

    /// Whether this place, inside `own` by its path, really lies in `root` by
    /// way of something mounted below `own`: so it is not `own`'s.
    pub fn leaves_for(&self, own: &Path, root: &Path) -> bool {
        !self.stays_in(own) && self.below_on_disk(root, Some(own)).is_some()
    }

    /// [`denied`], by any name.
    pub fn denied(&self) -> bool {
        denied(&self.path) || self.look.unread().is_some() || never_read().iter().any(|never| self.below_on_disk(never, None).is_some())
    }

    /// [`holds_denied`], by any name, mounted in it from elsewhere too.
    pub fn holds_denied(&self) -> bool {
        self.keeps_denied()
            || self.mounts_inside().iter().any(|on| {
                let here = self.beside(on);
                here.keeps_denied() || here.mounted_from_denied()
            })
    }

    /// Whether what is mounted at this place is from a folder that is never
    /// read: by where that lies alone, as the place may be in one by its path (a
    /// project in a thread's own folder, in `~/.pill`).
    fn mounted_from_denied(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.all_lies().iter().any(|(disk, at)| never_read().iter().any(|never| self.look.root(never).lies.as_ref().is_some_and(|(theirs, root)| theirs == disk && at.starts_with(root))))
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    /// [`holds_denied`], by any name, for what lies in this folder itself: not
    /// for what is only mounted in it.
    pub fn keeps_denied(&self) -> bool {
        let named = holds_denied(&self.path) || self.look.unread().is_some();
        #[cfg(unix)]
        {
            named || self.keeps_denied_on_disk()
        }
        #[cfg(not(unix))]
        {
            named
        }
    }

    /// [`Whereabouts::keeps_denied`], by what is on disk: one of them, or a
    /// folder above it, lies here or is this very folder.
    #[cfg(unix)]
    fn keeps_denied_on_disk(&self) -> bool {
        #[cfg(target_os = "linux")]
        if let Some((disk, at)) = self.lies() {
            let mounts = &self.look.mounts;
            if never_read_and_above().iter().filter_map(|above| mounts.lies(above)).any(|lies| mounts.aliases(&lies).iter().any(|(theirs, lies)| theirs == disk && lies.starts_with(at))) {
                return true;
            }
        }
        self.id().is_some_and(|id| never_read_and_above().iter().any(|above| folder_id(std::fs::symlink_metadata(above)) == Some(id)))
    }

    /// [`Whereabouts::leaves_for`] a folder that is never read ([`denied`]).
    pub fn leaves_for_denied(&self, own: &Path) -> bool {
        self.look.unread().is_some() || !self.stays_in(own) && never_read().iter().any(|never| self.below_on_disk(never, Some(own)).is_some())
    }

    /// What this place itself is on disk, when it is a folder.
    #[cfg(unix)]
    fn id(&self) -> Option<FolderId> {
        self.above.first().filter(|(path, _)| *path == self.path).map(|(_, id)| *id)
    }

    /// Whether this place lies in the folder `holder` by what is on disk: not
    /// followed when it is a link.
    fn lies_in(&self, holder: &Whereabouts) -> bool {
        #[cfg(target_os = "linux")]
        if holder.lies().is_some_and(|holder| self.below_lies(holder, None).is_some()) {
            return true;
        }
        #[cfg(unix)]
        {
            holder.id().is_some_and(|theirs| self.above.iter().any(|(_, id)| *id == theirs))
        }
        #[cfg(not(unix))]
        {
            let _ = holder;
            false
        }
    }

    /// What of this place is below `root` (a link to the folder meant
    /// followed) by what is on disk, whatever its name; with `past`, a folder
    /// it is in by its path, only by way of what is mounted below that one.
    #[cfg(unix)]
    fn below_on_disk(&self, root: &Path, past: Option<&Path>) -> Option<PathBuf> {
        let known = self.look.root(root);
        #[cfg(target_os = "linux")]
        if let Some(rest) = known.lies.as_ref().and_then(|lies| self.below_lies(lies, past)) {
            return Some(rest);
        }
        self.rests_by_id(root, &known, past).into_iter().next()
    }

    /// What of this place is below each folder above it that is the very
    /// folder `root` (`known`), by its device and inode, the nearest first;
    /// `past` as [`Whereabouts::below_on_disk`].
    #[cfg(unix)]
    fn rests_by_id(&self, root: &Path, known: &Root, past: Option<&Path>) -> Vec<PathBuf> {
        let mut above = self.above.iter().take_while(|(above, _)| past.is_none_or(|own| above != own && above.starts_with(own))).peekable();
        if above.peek().is_none() {
            return Vec::new();
        }
        let Some(theirs) = *known.id.get_or_init(|| folder_id(std::fs::metadata(root))) else { return Vec::new() };
        above.filter(|(_, id)| *id == theirs).filter_map(|(above, _)| self.path.strip_prefix(above).ok()).map(Path::to_path_buf).collect()
    }

    #[cfg(not(unix))]
    fn below_on_disk(&self, _root: &Path, _past: Option<&Path>) -> Option<PathBuf> {
        None
    }

    /// What of this place is below where a folder lies (`root`), by where it
    /// or a folder above it lies: so what is mounted in a folder of `root`'s is
    /// in it by that folder's other names too. With `past`, only by a folder
    /// below that one which is not its own.
    #[cfg(target_os = "linux")]
    fn below_lies(&self, root: &Lies, past: Option<&Path>) -> Option<PathBuf> {
        self.rests_in(root, past).next()
    }

    /// [`Whereabouts::below_lies`], by each folder on the way that says so.
    #[cfg(target_os = "linux")]
    fn rests_in<'a>(&'a self, (disk, root): &'a Lies, past: Option<&'a Path>) -> impl Iterator<Item = PathBuf> + 'a {
        let own_lies = past.and_then(|own| self.look.mounts.lies(own));
        let way = self.by_mounts.way.iter().filter(move |(above, lies)| passes(above, &lies[0], past, own_lies.as_ref()));
        way.flat_map(|(above, lies)| lies.iter().map(move |lies| (above, lies))).filter(move |(_, lies)| lies.0 == *disk).filter_map(move |(above, (_, at))| {
            let rest = at.strip_prefix(root).ok()?;
            Some(joined(rest, self.path.strip_prefix(above).ok()?))
        })
    }
}

/// Whether `other`, a path that leads to `path` by what is mounted at `on`,
/// does only as what is mounted there holds `own`, which `path` is in.
#[cfg(target_os = "linux")]
fn only_with(path: &Path, own: &Path, on: &Path, other: &Path) -> bool {
    path.strip_prefix(own).ok().and_then(|rest| before(other, rest)).is_some_and(|own| own != on && own.starts_with(on))
}

/// Whether `on`, where something is mounted, lies in a thread's own folder
/// (`threads/<thread>/...`), by its path: a project the thread works in, not
/// what its harnesses' homes are ([`THREAD_OVERLAYS`]), nor what holds secrets
/// there (`proj/.aws`).
#[cfg(target_os = "linux")]
fn in_a_threads_folder(on: &Path) -> bool {
    let parts: Vec<_> = on.components().map(|part| part.as_os_str().to_string_lossy()).collect();
    // The outermost: what is a secret's in there is so however it goes on.
    let first = (0..parts.len().saturating_sub(2)).find(|at| THREADS_FOLDERS.contains(&parts[*at].as_ref()) && pill_proto::ThreadId::parse(&parts[*at + 1]).is_ok());
    first.is_some_and(|at| !parts[at + 2].eq_ignore_ascii_case(THREAD_OVERLAYS) && !pill_proto::path_is_secret(&parts[at + 2..].join("/")))
}

/// Why a folder or file is held ([`Held`]).
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keeps {
    /// Pill's data, or the folders of its threads' own.
    Pills,
    /// A file of Pill's kept elsewhere: its key.
    Secret,
    /// The keys and logins of the machine's user.
    Vault,
    /// What is never read ([`never_read`]).
    Never,
}

/// Folders and files places are held to, by the disk each lies on and where on
/// it: found for a place by the folders above it alone, however many there are.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Held(std::collections::HashMap<String, std::collections::HashMap<PathBuf, Vec<(PathBuf, Keeps)>>>);

#[cfg(target_os = "linux")]
impl Held {
    /// Each of `all` (resolved), there or not.
    fn of<'a>(mounts: &Mounts, all: impl Iterator<Item = (&'a Path, Keeps)>) -> Held {
        let mut held = Held::default();
        for (path, why) in all {
            if let Some((disk, at)) = mounts.lies(path) {
                held.0.entry(disk).or_default().entry(at).or_default().push((path.to_path_buf(), why));
            }
        }
        held
    }

    /// Each of them that what lies at `lies` is, or is in: the place, by its
    /// path from that one, and why it is held.
    fn at<'a>(&'a self, (disk, at): &'a Lies) -> impl Iterator<Item = (PathBuf, Keeps)> + 'a {
        let on = self.0.get(disk);
        at.ancestors().filter_map(move |above| Some((on?.get(above)?, at.strip_prefix(above).ok()?))).flat_map(|(held, rest)| held.iter().map(move |(path, why)| (joined(path, rest), *why)))
    }
}

/// `rest` in `folder`: `folder` itself, with no `/` after it, when there is
/// none.
#[cfg(target_os = "linux")]
fn joined(folder: &Path, rest: &Path) -> PathBuf {
    if rest.as_os_str().is_empty() { folder.to_path_buf() } else { folder.join(rest) }
}

/// Each of `all` once, in the order they came.
#[cfg(target_os = "linux")]
fn each_once<T: Clone + Eq + std::hash::Hash>(all: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut seen = std::collections::HashSet::new();
    all.into_iter().filter(|one| seen.insert(one.clone())).collect()
}

/// `path` with each `.` left out, and each `..` with the name before it: as it
/// is read with no look at the disk.
#[cfg(target_os = "linux")]
fn without_dots(path: &Path) -> PathBuf {
    path.components().fold(PathBuf::new(), |mut way, part| {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(way.pop()),
            _ => way.push(part),
        }
        way
    })
}

/// The folder `path` is `rest` below, when it ends so.
#[cfg(target_os = "linux")]
fn before<'a>(path: &'a Path, rest: &Path) -> Option<&'a Path> {
    path.ancestors().nth(rest.components().count()).filter(|folder| path.strip_prefix(folder).is_ok_and(|below| below == rest))
}

/// Whether `above`, a folder on the way that lies at `lies`, says of whose a
/// place is: any does, but `past` a folder (at `own_lies`) only one below it
/// that is not its own.
#[cfg(target_os = "linux")]
fn passes(above: &Path, lies: &Lies, past: Option<&Path>, own_lies: Option<&Lies>) -> bool {
    past.is_none_or(|own| above != own && above.starts_with(own) && !own_lies.is_some_and(|own_lies| stays(above, lies, own, own_lies)))
}

/// Whether `path`, which lies at `lies`, is in `own` (at `own_lies`) with
/// nothing mounted between them.
#[cfg(target_os = "linux")]
fn stays(path: &Path, lies: &Lies, own: &Path, own_lies: &Lies) -> bool {
    path.strip_prefix(own).is_ok_and(|rest| lies.0 == own_lies.0 && lies.1 == own_lies.1.join(rest))
}

/// `path` and each folder above it that is there, by what it is on disk, the
/// nearest first: a link is none, and is never followed.
#[cfg(unix)]
fn folders_above(path: &Path) -> Vec<(PathBuf, FolderId)> {
    path.ancestors().filter_map(|above| Some((above.to_path_buf(), folder_id(std::fs::symlink_metadata(above))?))).collect()
}

/// What a folder is on disk: its device and inode. None for anything else: a
/// file has as many names as it has hard links, which are held to by what is
/// opened ([`Walls`]).
#[cfg(unix)]
fn folder_id(meta: std::io::Result<std::fs::Metadata>) -> Option<FolderId> {
    use std::os::unix::fs::MetadataExt;
    meta.ok().filter(std::fs::Metadata::is_dir).map(|meta| (meta.dev(), meta.ino()))
}

/// What is mounted where, as this process sees it (`/proc/self/mountinfo`):
/// which folder of which disk each path really is. Where it cannot be read,
/// nothing is known of any path, and none is let through
/// ([`Beside::unread`]).
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Mounts {
    known: Arc<Known>,
    /// What the system said when `mountinfo` could not be read.
    unread: Option<i32>,
    /// What it said when it had nothing left to look for a layer with
    /// ([`spent`]).
    spent: std::cell::Cell<Option<i32>>,
    /// [`Mounts::layers`], once asked for.
    layers: std::cell::OnceCell<Arc<Layers>>,
    /// The folder [`Mounts::once`] was last asked of a name in, and what it says
    /// of every name there: none where that is not the same of each.
    once: std::cell::RefCell<Option<(PathBuf, Option<bool>)>>,
    /// Where the folders something is mounted in lie, once asked for: most
    /// often hundreds are mounted in one.
    parents: std::cell::RefCell<std::collections::HashMap<PathBuf, Option<Lies>>>,
    /// [`Mounts::keeps_machine`], by the folder asked of, what of its disk it was
    /// looked for in, and where that is mounted: the same for all in the folder.
    keeps: std::cell::RefCell<std::collections::HashMap<(PathBuf, Lies, PathBuf), bool>>,
    /// [`Mounts::carried`], by where it was asked of.
    carried: std::cell::RefCell<std::collections::HashMap<PathBuf, bool>>,
    /// [`Mounts::of`], by the path.
    of: std::cell::RefCell<std::collections::HashMap<PathBuf, Rc<ByMounts>>>,
}

/// What one `mountinfo` says, and what was looked up of it: kept for every
/// order while it says the same ([`Mounts::now`]).
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Known {
    on: std::collections::HashMap<PathBuf, Vec<Mount>>,
    /// Where each folder named as an overlay's layer was found, links followed,
    /// and whether it is there ([`Mounts::found`]). Held only to look in it, never
    /// while the disk is looked at.
    found: std::sync::Mutex<std::collections::HashMap<PathBuf, (PathBuf, bool)>>,
    /// [`Mounts::layers`], once each layer was looked for and answered.
    layers: std::sync::OnceLock<Arc<Layers>>,
    /// [`Mounts::layers`], where all that was not answered is not for this user to
    /// look at, and when: gone by for [`DENIED_KEPT`].
    denied: std::sync::Mutex<Option<(Instant, Arc<Layers>)>>,
    /// [`Mounts::seen`], once asked for, and those of its paths that are in
    /// nothing mounted but `/`.
    seen: std::sync::OnceLock<(Seen, std::collections::HashSet<PathBuf>)>,
}

/// Where something lies, by an overlay's layers or by the overlays made of it,
/// and the folder on the layer's own disk that says so.
#[cfg(target_os = "linux")]
type Told = (Lies, Lies);

/// One other way to a place: by what is mounted at `on`, to `other`.
#[cfg(target_os = "linux")]
struct Way {
    on: PathBuf,
    other: PathBuf,
    /// Where the place lies on the disk it is found there from: an overlay's
    /// layer, where it is by one that the overlay is there.
    from: Lies,
    /// The folder of that disk that is there: none where that is not known.
    whole: Option<Lies>,
}

#[cfg(target_os = "linux")]
impl Way {
    fn by(on: &Path, other: &Path, from: &Lies) -> Way {
        let whole = other.strip_prefix(on).ok().and_then(|rest| before(&from.1, rest)).map(|whole| (from.0.clone(), whole.to_path_buf()));
        Way { on: on.to_path_buf(), other: other.to_path_buf(), from: from.clone(), whole }
    }
}

/// Each path something is mounted on, and which folder of its disk is there,
/// by the disk.
#[cfg(target_os = "linux")]
type Seen = std::collections::HashMap<String, Vec<(PathBuf, PathBuf)>>;

/// The overlays mounted, and where the layers each is made of lie: those that
/// are mounted where they can be reached too.
#[cfg(target_os = "linux")]
#[derive(Default, PartialEq, Eq)]
struct Layers {
    /// Every one that may be: by these a place is held.
    all: Links,
    /// Those that are for certain ([`Mounts::layers_looked_for`]): by these
    /// alone is anything let through.
    sure: Links,
    /// Every one that may be, and where its name led before something was mounted
    /// over that: an overlay made over the very folder a layer of it is in hides
    /// that one itself. For [`Covered`] alone.
    every: Links,
    /// Those of `sure` with nothing mounted on their name, nor on a folder on the
    /// way there: what is there may have been mounted over the layer since, and be
    /// none of it. But for the overlay that is `/` itself, only the very name is
    /// asked of: the disk its layers are on was there before it, and is mounted in
    /// it now. For [`Covered`] alone, to let anything through.
    bare: Links,
}

/// Overlays and layers, each by the other.
///
/// Followed from one to the next, no overlay is gone through twice: one is made of
/// what was there before it, so a way that comes back to it is none there ever
/// was. Names do lead round, where overlays are mounted over the folders each
/// other's layers are in, and by every turn there would be more places to look at.
#[cfg(target_os = "linux")]
#[derive(PartialEq, Eq)]
struct Links {
    /// How many overlays, each a layer of the next, a place is followed through.
    deep: usize,
    /// By an overlay's disk: its layers.
    of: std::collections::HashMap<String, Vec<Lies>>,
    /// By the disk a layer lies on, and where on it: the overlays made of it.
    on: std::collections::HashMap<String, std::collections::HashMap<PathBuf, Vec<String>>>,
}

#[cfg(target_os = "linux")]
impl Default for Links {
    fn default() -> Self {
        Links { deep: OVERLAYS_DEEP, of: Default::default(), on: Default::default() }
    }
}

#[cfg(target_os = "linux")]
impl Links {
    fn add(&mut self, overlay: &str, layers: Vec<Lies>) {
        for (disk, at) in &layers {
            self.on.entry(disk.clone()).or_default().entry(at.clone()).or_default().push(overlay.to_owned());
        }
        self.of.insert(overlay.to_owned(), layers);
    }

    /// Where what lies at `lies` lies, itself first, and in each layer of the
    /// overlay it is in.
    fn made_from(&self, lies: &Lies) -> Vec<Lies> {
        let mut all = vec![lies.clone()];
        let mut last = vec![(lies.clone(), vec![lies.0.clone()])];
        for _ in 0..self.deep {
            let mut next = Vec::new();
            for ((disk, at), through) in &last {
                let rest = at.strip_prefix("/").unwrap_or(at);
                for (disk, layer) in self.of.get(disk).into_iter().flatten().filter(|(disk, _)| !through.contains(disk)) {
                    next.push(((disk.clone(), joined(layer, rest)), and(through, disk)));
                }
            }
            last = each_once(next);
            all.extend(last.iter().map(|(lies, _)| lies.clone()));
        }
        each_once(all)
    }

    /// Each of `folders`, and where it lies in the overlays made of what it is
    /// in; with `holding`, those with a layer in it too, whole. Each with the
    /// folder, in one of `folders`, that is found there.
    fn made_of(&self, folders: Vec<Lies>, holding: bool) -> Vec<Told> {
        let on = &self.on;
        let mut all: Vec<Told> = folders.into_iter().map(|lies| (lies.clone(), lies)).collect();
        if on.is_empty() {
            return all;
        }
        let mut last: Vec<(Told, Vec<String>)> = all.iter().map(|told| (told.clone(), vec![told.0.0.clone()])).collect();
        for _ in 0..self.deep {
            let mut next = Vec::new();
            for (((disk, at), base), through) in &last {
                let Some(layers) = on.get(disk) else { continue };
                let within = at.ancestors().filter_map(|layer| Some((layers.get(layer)?, joined(Path::new("/"), at.strip_prefix(layer).ok()?), base.clone())));
                let held = layers.iter().filter(|(layer, _)| holding && *layer != at).filter_map(|(layer, overlays)| Some((overlays, PathBuf::from("/"), (base.0.clone(), base.1.join(layer.strip_prefix(at).ok()?)))));
                for (overlays, there, base) in within.chain(held) {
                    for overlay in overlays.iter().filter(|overlay| !through.contains(overlay)) {
                        next.push((((overlay.clone(), there.clone()), base.clone()), and(through, overlay)));
                    }
                }
            }
            last = each_once(next);
            all.extend(last.iter().map(|(told, _)| told.clone()));
        }
        each_once(all)
    }
}

/// The overlays gone `through`, and `one` more: in order, as by which they are is
/// all that is asked.
#[cfg(target_os = "linux")]
fn and(through: &[String], one: &str) -> Vec<String> {
    let mut all = [through, &[one.to_owned()]].concat();
    all.sort_unstable();
    all
}

/// A layer as an overlay was given it, and what is at that name here.
#[cfg(target_os = "linux")]
struct Given {
    name: PathBuf,
    /// Where what is there lies: none for the overlay's own disk.
    here: Option<Lies>,
    /// It may be where the first `/` was moved to ([`Mounts::moved`]), whatever is
    /// at its name here.
    moved: bool,
    /// Nothing is there, or a link.
    gone: bool,
    /// It is there by that very name, and no link.
    sure: bool,
}

/// How looks for overlays' layers were answered: of several, as the worst was.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Answer {
    /// It is there, or is not.
    Told,
    /// It is not for this user to look at, until someone lets him.
    Denied,
    /// It failed for now: the next look may not.
    Failed,
}

#[cfg(target_os = "linux")]
impl Answer {
    fn of(err: &std::io::Error) -> Answer {
        match err.kind() {
            std::io::ErrorKind::NotFound => Answer::Told,
            std::io::ErrorKind::PermissionDenied => Answer::Denied,
            _ => Answer::Failed,
        }
    }
}

/// How long layers this user may not look at are gone by before they are looked
/// for again: a node that is not root's, beside root's containers, has hundreds,
/// and would look for each of them at every order.
#[cfg(target_os = "linux")]
const DENIED_KEPT: std::time::Duration = std::time::Duration::from_secs(2);

/// How many overlays, each a layer of the next, a place is followed through:
/// Linux stacks two.
#[cfg(target_os = "linux")]
const OVERLAYS_DEEP: usize = 8;

/// And by where a layer's name led before something was mounted over that too
/// ([`Layers::every`]): no more than Linux stacks. A name may have led to many
/// places, each in an overlay whose layers' names did.
#[cfg(target_os = "linux")]
const OVERLAYS_STACKED: usize = 2;

/// One mount: the folder (or file) `root` of the disk `disk`, on `parent`.
#[cfg(target_os = "linux")]
struct Mount {
    id: u64,
    parent: u64,
    /// None where what is mounted does not say which folder of it is.
    disk: Option<String>,
    root: PathBuf,
    /// An overlay's layers, as it was given them ([`layers_named`]).
    layers: Vec<PathBuf>,
    /// Another machine's, over a network: a look at it may never end.
    far: bool,
    /// A program's, which anyone may be let mount in a folder of his own.
    fuse: bool,
}

/// The kinds of disk that are another machine's ([`Mount::far`]). A virtual
/// machine's share of its host's disk (`virtiofs`, `9p`) is none, nor is a
/// program's view of this machine's own (`fuse.overlayfs`, `fuseblk`).
#[cfg(target_os = "linux")]
const FAR: &[&[u8]] = &[
    b"nfs",
    b"nfs4",
    b"cifs",
    b"smb3",
    b"smbfs",
    b"ceph",
    b"afs",
    b"glusterfs",
    b"davfs",
    b"fuse.sshfs",
    b"fuse.rclone",
    b"fuse.s3fs",
    b"fuse.gcsfuse",
    b"fuse.goofys",
    b"fuse.davfs",
    b"fuse.curlftpfs",
    b"fuse.glusterfs",
    b"fuse.gvfsd-fuse",
    b"fuse.mount-s3",
    b"fuse.s3ql",
];

/// What the system said, where it had nothing left to look with (too many files
/// open, no memory): that says nothing of what was looked for, and a layer not
/// found for it would be open.
#[cfg(target_os = "linux")]
fn spent(err: &std::io::Error) -> Option<i32> {
    err.raw_os_error().filter(|code| [libc::EMFILE, libc::ENFILE, libc::ENOMEM].contains(code))
}

#[cfg(target_os = "linux")]
impl Mounts {
    fn now() -> Mounts {
        Mounts::of_text(std::fs::read("/proc/self/mountinfo"))
    }

    /// [`Mounts::now`], of what reading `mountinfo` gave.
    fn of_text(text: std::io::Result<Vec<u8>>) -> Mounts {
        // While nothing is mounted or taken off, all of this is as it was: an
        // overlay's layer is the folder it was as the overlay was made, whatever
        // a link to it leads to since.
        static LAST: std::sync::Mutex<Option<(Vec<u8>, Arc<Known>)>> = std::sync::Mutex::new(None);
        let unread = |code: i32| Mounts { unread: Some(code), ..Mounts::default() };
        let text = match text {
            Ok(text) => text,
            Err(err) => return unread(err.raw_os_error().unwrap_or(libc::EIO)),
        };
        let last = || LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(known) = last().as_ref().filter(|(was, _)| *was == text).map(|(_, known)| known.clone()) {
            return Mounts { known, ..Mounts::default() };
        }
        let mounts = Mounts::read(&text);
        // (At least what this was read from is mounted. In a plain `chroot` the
        // disk `/` is on is not named, as it is mounted at no path there: the
        // rest is, and goes by that, but a folder of that disk bound elsewhere in
        // there is known by its device and inode alone.)
        if mounts.known.on.is_empty() {
            return unread(libc::EIO);
        }
        *last() = Some((text, mounts.known.clone()));
        mounts
    }

    /// These mounts, for another thread of the same search.
    fn shared(&self) -> (Arc<Known>, Arc<Layers>) {
        (self.known.clone(), self.layers().clone())
    }

    /// The mounts `mountinfo` (proc(5)) names: `36 35 98:0 /root /at rw master:1 - ext4 /dev/sda rw`.
    fn read(mountinfo: &[u8]) -> Mounts {
        let mut known = Known::default();
        for line in mountinfo.split(|byte| *byte == b'\n') {
            let fields: Vec<&[u8]> = line.split(|byte| *byte == b' ').collect();
            let [id, parent, disk, root, at, rest @ ..] = fields.as_slice() else { continue };
            let number = |field: &[u8]| std::str::from_utf8(field).ok()?.parse::<u64>().ok();
            let (Some(id), Some(parent)) = (number(id), number(parent)) else { continue };
            let dash = rest.iter().position(|field| *field == b"-");
            let after = |nth: usize| dash.and_then(|dash| rest.get(dash + nth)).copied().unwrap_or_default();
            let (kind, disk, root) = (after(1), String::from_utf8_lossy(disk).into_owned(), unescaped(root));
            let (disk, root) = match kind.starts_with(b"nfs").then(|| nfs_folder(&disk, after(2), &root)) {
                Some(Some((server, folder))) => (Some(server), folder),
                Some(None) => (None, root),
                None => (Some(disk), root),
            };
            let layers = if kind == b"overlay" { layers_named(after(3)) } else { Vec::new() };
            known.on.entry(unescaped(at)).or_default().push(Mount { id, parent, disk, root, layers, far: FAR.contains(&kind), fuse: kind.starts_with(b"fuse") });
        }
        Mounts { known: Arc::new(known), ..Mounts::default() }
    }

    /// Each path something is mounted on, and where what is found there lies:
    /// none another mount hides.
    fn seen(&self) -> &Seen {
        &self.known.seen.get_or_init(|| {
            let (mut seen, mut on_top) = (Seen::new(), std::collections::HashSet::new());
            for on in self.known.on.keys() {
                let mut passed = self.passed(on);
                let Some((_, mount)) = passed.pop().filter(|(at, _)| *at == on) else { continue };
                if passed.iter().all(|(at, _)| at.parent().is_none()) {
                    on_top.insert(on.clone());
                }
                if let Some(disk) = &mount.disk {
                    seen.entry(disk.clone()).or_default().push((on.clone(), mount.root.clone()));
                }
            }
            (seen, on_top)
        }).0
    }

    /// The overlays mounted, by where their layers lie. A layer is named as it
    /// was where the overlay was made. One that lies on the overlay's own disk
    /// by that name here is none that can be reached: in a container, the host's
    /// path of a layer leads nowhere but into the container's own `/`. But for
    /// those found where the machine's first `/` was moved to ([`Mounts::moved`]).
    fn layers(&self) -> &Arc<Layers> {
        self.layers.get_or_init(|| self.layers_kept(|path| canonical(path).inspect_err(|err| self.spent.set(self.spent.get().or(spent(err))))))
    }

    /// [`Mounts::layers`], as they are kept for the orders that find the same
    /// mounts, or each found by `resolve`.
    fn layers_kept(&self, resolve: impl Fn(&Path) -> std::io::Result<PathBuf>) -> Arc<Layers> {
        if let Some(known) = self.known.layers.get() {
            return known.clone();
        }
        let denied = || self.known.denied.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let kept = denied().as_ref().filter(|(at, _)| at.elapsed() < DENIED_KEPT).map(|(_, layers)| layers.clone());
        if let Some(layers) = kept {
            return layers;
        }
        let (layers, answer) = self.layers_looked_for(resolve);
        let layers = Arc::new(layers);
        match answer {
            Answer::Told => self.known.layers.get_or_init(|| layers).clone(),
            Answer::Denied => {
                let mut denied = denied();
                // (The very ones from before, where they are alike: what was told
                // by those is so still, [`Table`].)
                let layers = denied.take().map(|(_, before)| before).filter(|before| *before == layers).unwrap_or(layers);
                *denied = Some((Instant::now(), layers.clone()));
                layers
            }
            // (It is made again by the next order.)
            Answer::Failed => layers,
        }
    }

    /// [`Mounts::layers`], each found by `resolve`, and how the looks were
    /// answered.
    ///
    /// Each place that may be a layer is one, however many answer to a name:
    /// what is in it is held as what is in the overlay, and one more holds only
    /// more. But only one that is at the very name the overlay was given, and
    /// nowhere else, is `sure`, and lets anything through ([`Mounts::spans`]): a
    /// folder in the `/` that was moved, or what a link leads to, may be of
    /// anyone's making.
    fn layers_looked_for(&self, resolve: impl Fn(&Path) -> std::io::Result<PathBuf>) -> (Layers, Answer) {
        let (mut layers, mut answer) = (Layers { every: Links { deep: OVERLAYS_STACKED, ..Links::default() }, ..Layers::default() }, Answer::Told);
        let below = std::cell::OnceCell::new();
        for mount in self.known.on.values().flatten().filter(|mount| !mount.layers.is_empty()) {
            let Some(overlay) = mount.disk.as_ref().filter(|disk| !layers.all.of.contains_key(*disk)) else { continue };
            let mut named: Vec<Given> = Vec::new();
            for layer in &mount.layers {
                let (layer, said) = self.given(layer, overlay, &resolve);
                answer = answer.max(said);
                named.push(layer);
            }
            let moved: Vec<&Path> = named.iter().filter(|layer| layer.moved).map(|layer| layer.name.as_path()).collect();
            let (first, said) = if moved.is_empty() { (Vec::new(), Answer::Told) } else { self.moved(&moved, overlay, below.get_or_init(|| self.mounted_below()), &resolve) };
            answer = answer.max(said);
            let (mut all, mut certain): (Vec<Lies>, Vec<(Lies, bool)>) = (Vec::new(), Vec::new());
            let covered = named.iter().flat_map(|layer| self.lies_by_any(&layer.name, layer.name.ancestors())).filter(|(disk, _)| disk != overlay).collect::<Vec<_>>();
            let is_top = self.passed(Path::new("/")).last().is_some_and(|(_, top)| top.disk.as_ref() == Some(overlay));
            let mounted_over = |name: &Path| name.ancestors().take(if is_top { 1 } else { usize::MAX }).any(|above| above.parent().is_some() && self.known.on.contains_key(above));
            for layer in &named {
                let before = all.len();
                for old in &first {
                    let (at, said) = self.lies_there(old, &layer.name, overlay, &resolve);
                    answer = answer.max(said);
                    all.extend(at);
                }
                let (Some(here), there) = (&layer.here, all.len() > before) else { continue };
                // Nothing is at its name here, and it is where it was.
                if layer.gone && there {
                    continue;
                }
                all.push(here.clone());
                // (What the name leads to in the first `/`, where that is mounted
                // now, may be anything there.)
                if layer.sure && !there && !first.iter().any(|old| layer.name.starts_with(old)) {
                    certain.push((here.clone(), mounted_over(&layer.name)));
                }
            }
            layers.every.add(overlay, each_once(all.iter().cloned().chain(covered)));
            layers.all.add(overlay, each_once(all));
            let bare = certain.iter().filter(|(_, mounted_over)| !mounted_over).map(|(here, _)| here.clone());
            layers.bare.add(overlay, each_once(bare));
            layers.sure.add(overlay, each_once(certain.into_iter().map(|(here, _)| here)));
        }
        (layers, answer)
    }

    /// The layer of `overlay` it was given as `layer`, and what is at that name
    /// here; and how the look was answered.
    fn given(&self, layer: &Path, overlay: &String, resolve: impl Fn(&Path) -> std::io::Result<PathBuf>) -> (Given, Answer) {
        let name = without_dots(layer);
        let passed = self.passed(&name);
        let far = passed.last().is_some_and(|(_, mount)| mount.far);
        let through = passed.iter().any(|(_, mount)| mount.disk.as_ref() == Some(overlay));
        // Where the first `/` was moved to the very path of a layer in it, that
        // one is mounted in there.
        let twice = name.strip_prefix("/").ok().filter(|rest| !rest.as_os_str().is_empty()).map(|rest| name.join(rest));
        let inside = twice.is_some_and(|twice| self.known.on.contains_key(&twice) && self.is_another(&twice, overlay));
        if !through {
            let ((found, there), answer) = self.found(layer, resolve);
            let here = self.lies(&found);
            return (Given { here, moved: inside, gone: false, sure: there && !inside && found == name, name }, answer);
        }
        // A name that goes through the overlay itself is read as it is written: a
        // link there is one that whoever may write in the overlay may have made.
        let here = self.lies(&name).filter(|(disk, _)| disk != overlay);
        let (there, answer) = match &here {
            // On a disk mounted there, only if it is there: that may have been
            // mounted since (a new `/run`).
            Some(_) if !far => match resolve(&name) {
                Ok(real) => (real == name, Answer::Told),
                // (Not for this user to look at, or not for now: taken for there.)
                Err(err) => (err.kind() != std::io::ErrorKind::NotFound, Answer::of(&err)),
            },
            _ => (true, Answer::Told),
        };
        (Given { here, moved: true, gone: !there, sure: there && !inside, name }, answer)
    }

    /// The folder a layer named `layer` is, links followed, with whether it is
    /// there, and how that was answered: looked for once ([`Mounts::now`]), and as it is named where it
    /// is not there (a container is told its layers by the host's paths), or
    /// where it is another machine's, which may never answer. A look that failed
    /// for any other reason may not the next time: it is not kept. (What was not
    /// looked at, or not for this user to, is taken for there.)
    fn found(&self, layer: &Path, resolve: impl Fn(&Path) -> std::io::Result<PathBuf>) -> ((PathBuf, bool), Answer) {
        let named = without_dots(layer);
        if self.passed(&named).last().is_some_and(|(_, mount)| mount.far) {
            return ((named, true), Answer::Told);
        }
        let known = || self.known.found.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(found) = known().get(layer) {
            return (found.clone(), Answer::Told);
        }
        let real = match resolve(layer) {
            Ok(real) => (real, true),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (named, false),
            Err(err) => return ((named, true), Answer::of(&err)),
        };
        (known().entry(layer.to_path_buf()).or_insert(real).clone(), Answer::Told)
    }

    /// Each mount in another that is not at `/`, by its path from that one (as
    /// if that were `/`), and where those are. Not a program's
    /// ([`Mount::fuse`]): anyone may be let make one, wherever he likes.
    fn mounted_below(&self) -> std::collections::HashMap<PathBuf, Vec<PathBuf>> {
        let mut below: std::collections::HashMap<PathBuf, Vec<PathBuf>> = std::collections::HashMap::new();
        for on in self.known.on.keys() {
            let mut passed = self.passed(on);
            if !passed.pop().is_some_and(|(at, mount)| at == on && !mount.fuse) {
                continue;
            }
            let holders = passed.iter().filter(|(at, mount)| *at != on && at.parent().is_some() && !mount.fuse);
            for at in each_once(holders.map(|(at, _)| at.to_path_buf())) {
                if let Ok(rest) = on.strip_prefix(&at) {
                    below.entry(Path::new("/").join(rest)).or_default().push(at);
                }
            }
        }
        below
    }

    /// Where the `/` that `overlay` was made in is now, when a `pivot_root` made
    /// the overlay `/` and moved the first to a folder (`/rom`, `/oldroot`), and
    /// how the looks were answered: where one of `layers`, as it was given
    /// them, is found by its name from there, on a disk that is mounted there
    /// just as it was, whatever is at that name here (`below`,
    /// [`Mounts::mounted_below`]). A mount is what tells: a plain folder of the
    /// layer's name anyone may make, wherever he may write. One in a disk that is
    /// mounted so may be of his making too: so each place that answers is one,
    /// every layer is looked for in each ([`Mounts::lies_there`]), and none is
    /// for certain.
    ///
    /// So these layers are not found, and what they keep is open by their paths:
    ///
    /// - of a first `/` with none of them on a disk mounted in it: all plain
    ///   folders of its own, or that disk moved out of it since;
    /// - in a container given the host's `/` (`-v /:/host`), those that are on
    ///   the host's root disk: nothing is mounted at them there, and by name
    ///   `/host/var/lib/docker/...` is any folder;
    /// - those named by way of a link, in the first `/` or in the overlay.
    fn moved(&self, layers: &[&Path], overlay: &str, below: &std::collections::HashMap<PathBuf, Vec<PathBuf>>, resolve: impl Fn(&Path) -> std::io::Result<PathBuf>) -> (Vec<PathBuf>, Answer) {
        let (mut first, mut answer) = (Vec::new(), Answer::Told);
        for (name, mounted) in layers.iter().flat_map(|name| name.ancestors().filter(|above| above.parent().is_some()).map(move |above| (name, above))) {
            for old in below.get(mounted).into_iter().flatten() {
                let on = old.join(mounted.strip_prefix("/").unwrap_or(mounted));
                if !self.is_another(old, overlay) || !self.is_another(&on, overlay) {
                    continue;
                }
                let (at, said) = self.lies_there(old, name, overlay, &resolve);
                answer = answer.max(said);
                first.extend(at.map(|_| old.clone()));
            }
        }
        (each_once(first), answer)
    }

    /// Whether `path` lies on a disk that is not `overlay`, nor a program's, nor
    /// another machine's.
    fn is_another(&self, path: &Path, overlay: &str) -> bool {
        self.passed(path).last().is_some_and(|(_, mount)| !mount.far && !mount.fuse && mount.disk.as_deref().is_some_and(|disk| disk != overlay))
    }

    /// Where the layer of `overlay` named `name` in the `/` that is at `old` now
    /// lies, and how the look was answered: none where it is not there, or is
    /// only by way of a link. That may lead up to the top of its disk, and all of
    /// it would then pass for the layer.
    fn lies_there(&self, old: &Path, name: &Path, overlay: &str, resolve: impl Fn(&Path) -> std::io::Result<PathBuf>) -> (Option<Lies>, Answer) {
        let there = joined(old, name.strip_prefix("/").unwrap_or(name));
        if !self.is_another(&there, overlay) {
            return (None, Answer::Told);
        }
        match resolve(&there) {
            Ok(real) => (self.lies(&there).filter(|_| real == there), Answer::Told),
            Err(err) => (None, Answer::of(&err)),
        }
    }

    /// Whether `path` is found by no other path, by what is mounted, nor in an
    /// overlay's layer, nor is a folder on the way there: so is most of most
    /// machines, and nothing more is then looked at. Most often the same of every
    /// name in one folder: remembered for the last.
    fn once(&self, path: &Path) -> bool {
        if self.unread.is_some() || self.spent.get().is_some() {
            return false;
        }
        let Some(folder) = path.parent().filter(|_| !self.known.on.contains_key(path)) else { return !self.twice(path).0 };
        let known = self.once.borrow().as_ref().filter(|(last, _)| last == folder).map(|(_, once)| *once);
        let all = known.unwrap_or_else(|| {
            let all = match self.twice(folder) {
                (true, _) => Some(false),
                (false, true) => None,
                (false, false) => Some(true),
            };
            *self.once.borrow_mut() = Some((folder.to_path_buf(), all));
            all
        });
        all.unwrap_or_else(|| !self.twice(path).0)
    }

    /// Whether `path`, or a folder on the way there, is found by another path or
    /// is in an overlay's layer or an overlay made of any; and whether something
    /// in it may be, though it is not.
    fn twice(&self, path: &Path) -> (bool, bool) {
        let layers = &self.layers().all;
        let mut inside = false;
        for (above, (disk, at)) in self.way(path) {
            let on = layers.on.get(&disk);
            if layers.of.get(&disk).is_some_and(|layers| !layers.is_empty()) || on.is_some_and(|on| at.ancestors().any(|at| on.contains_key(at))) {
                return (true, true);
            }
            let here = above == path;
            inside |= here && on.is_some_and(|on| on.keys().any(|layer| layer.starts_with(&at)));
            for (on, root) in self.seen().get(&disk).into_iter().flatten() {
                match at.strip_prefix(root) {
                    Ok(rest) if joined(on, rest) != above => return (true, true),
                    Ok(_) => {}
                    Err(_) => inside |= here && root.starts_with(&at),
                }
            }
        }
        (false, inside)
    }

    /// What the mounts say of `path`.
    fn of(&self, path: &Path) -> Rc<ByMounts> {
        if let Some(known) = self.of.borrow().get(path) {
            return known.clone();
        }
        let way = self.way(path).into_iter().map(|(above, lies)| (above, self.aliases(&lies))).collect();
        let of = Rc::new(ByMounts { way, others: Default::default(), apart: Default::default(), mounted: Default::default() });
        self.of.borrow_mut().insert(path.to_path_buf(), of.clone());
        of
    }

    /// Where what lies at `lies` lies, itself first, by the layers overlays are
    /// made of: what is in an overlay is in its layers, and what is in a layer
    /// is in each overlay made of it. There or not: what is made in a layer is
    /// found in the overlay from then on. But never from one layer up to an
    /// overlay and down into another: what is in a project's folder is not in
    /// the folder that takes the changes made over it.
    fn aliases(&self, lies: &Lies) -> Vec<Lies> {
        each_once(self.told(lies).into_iter().map(|(lies, _)| lies))
    }

    /// [`Mounts::aliases`], each with the layer's own folder that says so: more
    /// than once, where more than one does.
    fn told(&self, lies: &Lies) -> Vec<Told> {
        let layers = &self.layers().all;
        layers.made_of(layers.made_from(lies), false)
    }

    /// [`Mounts::aliases`], by the layers that are for certain alone.
    fn aliases_for_certain(&self, lies: &Lies) -> Vec<Lies> {
        let layers = &self.layers().sure;
        each_once(layers.made_of(layers.made_from(lies), false).into_iter().map(|(lies, _)| lies))
    }

    /// Where all that is in the folder that lies at `lies` lies: that folder
    /// ([`Mounts::told`]), and each overlay with a layer in it, whole.
    fn holds(&self, lies: &Lies) -> Vec<Told> {
        let layers = &self.layers().all;
        layers.made_of(layers.made_from(lies), true)
    }

    /// Where `path` lies in each mount on one of `above`, of the folders it is in
    /// and itself: in one that another hides too.
    fn lies_by_any<'p>(&self, path: &Path, above: impl Iterator<Item = &'p Path>) -> Vec<Lies> {
        let on = above.filter_map(|above| Some((above, self.known.on.get(above)?)));
        on.flat_map(|(above, here)| here.iter().filter_map(move |mount| mount.lies(above, path))).collect()
    }

    /// The paths by which what lies in `folders` is found: of each mount, where it
    /// is, for one of a part of a folder, or where the folder is in it.
    fn found_from(&self, folders: impl IntoIterator<Item = Lies>) -> Vec<PathBuf> {
        let all = each_once(folders);
        let at = |(disk, folder): &Lies| {
            let seen = self.seen().get(disk).into_iter().flatten();
            seen.filter_map(|(on, root)| if root.starts_with(folder) { Some(on.clone()) } else { Some(joined(on, folder.strip_prefix(root).ok()?)) }).collect::<Vec<_>>()
        };
        each_once(all.iter().flat_map(at))
    }

    /// Every other path that leads where `path` (resolved) does, there or not,
    /// each after where what it lies in is mounted for it: but by a mount
    /// another hides.
    fn others(&self, path: &Path) -> Vec<(PathBuf, PathBuf)> {
        each_once(self.ways_to(path).into_iter().map(|way| (way.on, way.other)))
    }

    /// [`Mounts::others`], each with what of which disk says so ([`Way`]): more
    /// than once, where more than one does.
    fn ways_to(&self, path: &Path) -> Vec<Way> {
        let Some(lies) = self.lies(path) else { return Vec::new() };
        let mut all = Vec::new();
        for (lies, from) in self.told(&lies) {
            let named = self.seen().get(&lies.0).into_iter().flatten().filter_map(|(on, root)| Some((on, joined(on, lies.1.strip_prefix(root).ok()?))));
            all.extend(named.filter(|(_, other)| other != path && self.lies(other).as_ref() == Some(&lies)).map(|(on, other)| Way::by(on, &other, &from)));
        }
        all
    }

    /// Whether the way `way` to a place says nothing of whose that is: what is
    /// mounted there is the whole machine (`/`), or a folder that holds the very
    /// place it is mounted on, or it is there only as it was mounted in one of
    /// those. All that is Pill's in there is Pill's by its own path; all else is
    /// no more so than it was. So too where it is a disk that keeps the layer
    /// such a machine is made of, for what is in that layer: all else on that
    /// disk is in no machine.
    ///
    /// Judged by what of the place's own disk is there, not by the overlay it is
    /// found through: that may be made over the whole machine as well.
    fn wide(&self, way: &Way) -> bool {
        let Some(whole) = &way.whole else { return self.carried(&way.on) };
        self.says_nothing(whole, &way.on) || (self.layers().sure.on.contains_key(&whole.0) && self.keeps_machine(&way.from.1, whole, &way.on))
    }

    /// Whether `folder` (of the disk `whole` is of), or one it is in below
    /// `whole`, is a layer of the machine, or of what the folder `on` is in:
    /// [`Mounts::spans`], as mounted at `on`.
    fn keeps_machine(&self, folder: &Path, whole: &Lies, on: &Path) -> bool {
        if folder == whole.1 || !folder.starts_with(&whole.1) {
            return false;
        }
        let above = folder.parent().is_some_and(|above| {
            let key = (above.to_path_buf(), whole.clone(), on.to_path_buf());
            if let Some(known) = self.keeps.borrow().get(&key) {
                return *known;
            }
            let keeps = self.keeps_machine(above, whole, on);
            let mut known = self.keeps.borrow_mut();
            // (A walk of a whole disk goes through no few folders.)
            if known.len() >= 4096 {
                known.clear();
            }
            known.insert(key, keeps);
            keeps
        });
        above || self.spans(&(whole.0.clone(), folder.to_path_buf()), on)
    }

    /// [`Mounts::wide`], of the folder that lies at `whole` alone.
    fn says_nothing(&self, whole: &Lies, on: &Path) -> bool {
        self.spans(whole, on) || self.carried(on)
    }

    /// Whether the folder that lies at `whole`, mounted at `on`, is the whole
    /// machine, holds it (the top of a disk that `/` is a folder of), or holds
    /// the folder `on` is in: itself, or as a layer those are made of. (What is
    /// at `/` is mounted in nothing.) Never by the layers `whole` is made of
    /// itself: a folder is not all an overlay with it is made over. Nor by one
    /// that only may be a layer.
    fn spans(&self, whole: &Lies, on: &Path) -> bool {
        let Some(parent) = on.parent() else { return false };
        let held = [self.lies_kept(Path::new("/")), self.lies_kept(parent)];
        self.layers().sure.made_of(vec![whole.clone()], false).iter().any(|((disk, whole), _)| held.iter().flatten().any(|(theirs, at)| theirs == disk && at.starts_with(whole)))
    }

    /// Whether what is mounted at `on` is so only with a folder it is in, by
    /// one that [`Mounts::spans`]: it is mounted at that folder's own path too
    /// (`mount --rbind / /mnt/host` puts `/work`'s disk at `/mnt/host/work`).
    fn carried(&self, on: &Path) -> bool {
        if self.known.seen.get().is_some_and(|(_, on_top)| on_top.contains(on)) {
            return false;
        }
        if let Some(known) = self.carried.borrow().get(on) {
            return *known;
        }
        let carried = self.passed(on).into_iter().filter(|(at, _)| *at != on && at.parent().is_some()).any(|(at, mount)| {
            let (Some(lies), Ok(rest)) = (mount.lies(at, at), on.strip_prefix(at)) else { return false };
            self.spans(&lies, at) && at.ancestors().skip(1).any(|above| self.lies(above).as_ref() == Some(&lies) && self.folder(on).is_some_and(|here| self.folder(&above.join(rest)) == Some(here)))
        });
        self.carried.borrow_mut().insert(on.to_path_buf(), carried);
        carried
    }

    /// [`Mounts::lies`], looked up once ([`Mounts::parents`]).
    fn lies_kept(&self, folder: &Path) -> Option<Lies> {
        if let Some(known) = self.parents.borrow().get(folder) {
            return known.clone();
        }
        let lies = self.lies(folder);
        self.parents.borrow_mut().insert(folder.to_path_buf(), lies.clone());
        lies
    }

    /// The folder of its disk `path` leads to, the disk as it is known, or not:
    /// two that are alike are one place.
    fn folder(&self, path: &Path) -> Option<(Option<String>, PathBuf)> {
        let (at, mount) = self.passed(path).pop()?;
        Some((mount.disk.clone(), joined(&mount.root, path.strip_prefix(at).ok()?)))
    }

    /// The disk `path` (resolved) lies on and where on it, there or not.
    fn lies(&self, path: &Path) -> Option<Lies> {
        let (at, mount) = self.passed(path).pop()?;
        mount.lies(at, path)
    }

    /// Where `path` lies ([`Mounts::lies`]), and the last folder on the way
    /// there of each disk passed before its own, the nearest first.
    fn way(&self, path: &Path) -> Vec<(PathBuf, Lies)> {
        let passed = self.passed(path);
        let mut last = Some(path);
        let mut way = Vec::new();
        for (at, mount) in passed.into_iter().rev() {
            // (None of one that is mounted over whole.)
            if let Some(last) = last.filter(|last| last.starts_with(at)) {
                way.extend(mount.lies(at, last).map(|lies| (last.to_path_buf(), lies)));
            }
            last = at.parent();
        }
        way
    }

    /// Where `path` lies, as `above`, a folder on the way there, does at `lies`
    /// ([`Mounts::way`]), by an overlay's layers too.
    fn placed(&self, path: &Path, above: &Path, lies: &Lies) -> Vec<Lies> {
        let rest = path.strip_prefix(above).unwrap_or(Path::new(""));
        self.aliases(lies).into_iter().map(|(disk, at)| (disk, joined(&at, rest))).collect()
    }

    /// Where the other path of `way` lies by the folders it goes through before
    /// what is mounted there: in whose folder that is mounted.
    fn placed_above(&self, way: &Way) -> Vec<Lies> {
        let above = self.way(&way.other).into_iter().filter(|(above, _)| *above != way.on && way.on.starts_with(above));
        above.flat_map(|(above, lies)| self.placed(&way.other, &above, &lies)).collect()
    }

    /// The mounts passed on the way to `path`, each by where it is: walked
    /// from `/` as the system walks it, onto each mount on the way that lies on
    /// the one before, so one another hides is never taken.
    fn passed<'a>(&'a self, path: &'a Path) -> Vec<(&'a Path, &'a Mount)> {
        let mut passed: Vec<(&Path, &Mount)> = Vec::new();
        let mut way: Vec<&Path> = path.ancestors().collect();
        way.reverse();
        for at in way {
            let Some(here) = self.known.on.get(at) else { continue };
            let next = |on: Option<&(&Path, &Mount)>| {
                here.iter().rev().find(|mount| match on {
                    Some((_, on)) => mount.parent == on.id && mount.id != on.id,
                    None => !here.iter().any(|other| other.id == mount.parent && other.id != mount.id),
                })
            };
            while let Some(mount) = next(passed.last()) {
                passed.push((at, mount));
            }
        }
        passed
    }
}

#[cfg(target_os = "linux")]
impl Mount {
    /// Where `path`, on this mount (at `at`), lies.
    fn lies(&self, at: &Path, path: &Path) -> Option<Lies> {
        Some((self.disk.clone()?, joined(&self.root, path.strip_prefix(at).ok()?)))
    }
}

/// Where the folders of [`KeptFolders`] lie, by every mount `mountinfo` names:
/// those another hides too ([`Mounts::passed`] takes none of these).
#[cfg(target_os = "linux")]
struct Covered<'a> {
    mounts: &'a Mounts,
    kept: &'a KeptFolders<'a>,
    /// Where each that is known by its path lies, in each mount on a folder
    /// above it.
    folders: Vec<Lies>,
    by_id: std::collections::HashMap<u64, (&'a Path, &'a Mount)>,
    /// [`Covered::mounted_in_one`], by the mount, and [`Covered::has_record`], by
    /// the folder: each asked again of every place looked at, where overlays made
    /// of one another give one place a great many.
    in_one: std::cell::RefCell<std::collections::HashMap<u64, bool>>,
    records: std::cell::RefCell<std::collections::HashMap<Lies, bool>>,
}

#[cfg(target_os = "linux")]
impl<'a> Covered<'a> {
    fn of(mounts: &'a Mounts, kept: &'a KeptFolders<'a>) -> Covered<'a> {
        let named = kept.folders.iter().flat_map(|folder| [Some(folder.clone()), as_far_as_there(folder)]).flatten();
        // (What is mounted on the folder itself is for `took` to say: it may be
        // the whole machine.)
        let folders = each_once(each_once(named).iter().flat_map(|folder| mounts.lies_by_any(folder, folder.ancestors().skip(1))));
        let by_id = mounts.known.on.iter().flat_map(|(at, here)| here.iter().map(move |mount| (mount.id, (at.as_path(), mount)))).collect();
        Covered { mounts, kept, folders, by_id, in_one: Default::default(), records: Default::default() }
    }

    /// Whether what lies at `lies` is in one of the folders, or in what was
    /// mounted in one.
    fn keeps(&self, lies: &Lies) -> bool {
        let took = |(at, mount): &(&Path, &Mount)| mount.disk.as_ref() == Some(&lies.0) && lies.1.starts_with(&mount.root) && self.took(at, mount, &lies.1);
        self.in_known(lies) || self.beside_record(lies) || self.by_id.values().any(took)
    }

    /// [`Mounts::aliases`], by the layers something is mounted over too.
    fn aliases(&self, lies: &Lies) -> Vec<Lies> {
        let links = &self.mounts.layers().every;
        each_once(links.made_of(links.made_from(lies), false).into_iter().map(|(lies, _)| lies))
    }

    /// [`Mounts::holds`], so.
    fn holds(&self, lies: &Lies) -> Vec<Lies> {
        let links = &self.mounts.layers().every;
        links.made_of(links.made_from(lies), true).into_iter().map(|(lies, _)| lies).collect()
    }

    fn in_known(&self, lies: &Lies) -> bool {
        self.folders.iter().any(|(disk, folder)| *disk == lies.0 && lies.1.starts_with(folder))
    }

    /// Whether `lies` is in a folder of that name, by its path on its disk, whose
    /// record a path leads to: in the folder it is in, or mounted by itself.
    fn beside_record(&self, lies: &Lies) -> bool {
        let holders = lies.1.ancestors().filter(|above| above.file_name().is_some_and(self.kept.named)).filter_map(Path::parent);
        holders.map(|holder| (lies.0.clone(), holder.to_path_buf())).any(|holder| {
            let known = self.records.borrow().get(&holder).copied();
            known.unwrap_or_else(|| {
                let has = self.has_record(&holder);
                self.records.borrow_mut().insert(holder, has);
                has
            })
        })
    }

    /// Whether a path leads to a record in the folder that lies at `holder`.
    fn has_record(&self, holder: &Lies) -> bool {
        let mounts = self.mounts;
        // (An overlay may have the record from one layer and the folder from
        // another, or be all that leads to either.)
        self.aliases(holder).into_iter().any(|(disk, holder)| {
            let record = holder.join(self.kept.record);
            let leads = |path: &Path, to: &Path| mounts.lies(path).is_some_and(|(theirs, at)| theirs == disk && at == to);
            mounts.seen().get(&disk).into_iter().flatten().any(|(on, root)| {
                let at = |place: &Path| place.strip_prefix(root).ok().map(|rest| joined(on, rest)).filter(|path| leads(path, place));
                at(&holder).is_some_and(|path| path.join(self.kept.record).is_file()) || at(&record).is_some_and(|path| path.is_file())
            })
        })
    }

    /// Whether `place`, a folder or file of the disk of `mount` (at `at`) that is
    /// there, is kept for where that is mounted: in one of the folders, or in what
    /// is mounted in one. What is in it is then kept as what is in the folder is.
    /// By where it was mounted, whatever is over that now. In a folder known by
    /// its record alone, only where the path it is at says so: what is mounted in
    /// another mount of that one alone is read.
    ///
    /// Not what is mounted over all that another mount shows, which hides that and
    /// is not in it: it is where that one is mounted ([`Covered::under`]). Not the
    /// whole machine, nor a folder that holds the one it is mounted in, as for
    /// [`Mounts::wide`]: that says nothing of what is in it. Nor what is mounted in
    /// one of those only with it: that is so where each mount on the way from
    /// `place` up to that one is ([`Covered::carried`]). Where any was mounted there
    /// by itself, `place` is in the folder that one is in. Of a disk with a layer of
    /// those, only what is in the layer is let through for it: where any place on
    /// `mount` is kept, so is its top.
    fn took(&self, at: &Path, mount: &Mount, place: &Path) -> bool {
        let Some(under) = self.under(at, mount) else { return false };
        let known = self.in_one.borrow().get(&mount.id).copied();
        let in_one = known.unwrap_or_else(|| {
            let in_one = self.mounted_in_one(at, mount);
            self.in_one.borrow_mut().insert(mount.id, in_one);
            in_one
        });
        in_one && !self.holds_its_place((at, mount), under, place)
    }

    /// [`Covered::took`], of all on `mount` (at `at`) but what
    /// [`Covered::holds_its_place`] says of a place on it: the same for each.
    fn mounted_in_one(&self, at: &Path, mount: &Mount) -> bool {
        let (mut at, mut mount) = (at, mount);
        // Each mount gone through on the way up, the last the one at `place`.
        let mut inner: Vec<(&Path, &Mount)> = Vec::new();
        // (No more often than there are mounts, whatever `mountinfo` says.)
        for _ in 0..self.by_id.len() {
            let Some((above, parent)) = self.under(at, mount) else { return false };
            let by_path = at.iter().any(self.kept.named);
            if parent.lies(above, at).is_some_and(|lies| self.aliases(&lies).iter().any(|lies| self.in_known(lies) || (by_path && self.beside_record(lies)))) {
                return true;
            }
            let place = joined(&parent.root, at.strip_prefix(above).unwrap_or(Path::new("")));
            inner.push((at, mount));
            (at, mount) = (above, parent);
            if self.under(at, mount).is_some_and(|under| self.holds_its_place((at, mount), under, &place)) && self.carried(&inner, (at, mount), &place) {
                return false;
            }
        }
        false
    }

    /// Whether the last of `inner`, mounted at `place` of the disk of `whole`, and
    /// each before it, mounted in the one after it, are so only with that one, which
    /// holds the folder they are in, as for [`Mounts::carried`]: each is mounted by
    /// that folder's own path too, hidden now or not. The last there on a mount
    /// `whole` is itself in, and each other on the very one found for the one it is
    /// in. Not by any other path: two such mounts in one folder would each speak for
    /// the other. Nor by that path on another mount: that may be `whole` again,
    /// mounted over the folder with all that is in it.
    fn carried(&self, inner: &[(&Path, &Mount)], (at, whole): (&Path, &Mount), place: &Path) -> bool {
        let holders: Vec<u64> = std::iter::successors(self.under(at, whole), |(at, mount)| self.under(at, mount)).take(self.by_id.len()).map(|(_, mount)| mount.id).collect();
        at.ancestors().skip(1).any(|above| {
            // Those the next is to be on one of.
            let mut on = holders.clone();
            inner.iter().rev().enumerate().all(|(n, (there, mount))| {
                let own = there.strip_prefix(at).ok().and_then(|rest| self.mounts.known.on.get_key_value(&above.join(rest)));
                let same = own.into_iter().flat_map(|(own, here)| here.iter().map(move |other| (own, other))).filter(|(_, other)| other.disk.is_some() && (&other.disk, &other.root) == (&mount.disk, &mount.root));
                let found = same.filter(|(own, other)| {
                    let under = self.under(own, other).filter(|(_, parent)| on.contains(&parent.id));
                    under.is_some_and(|(above, parent)| n > 0 || parent.lies(above, own).is_some_and(|(disk, folder)| whole.disk.as_ref() == Some(&disk) && folder == place))
                });
                on = found.map(|(_, other)| other.id).collect();
                !on.is_empty()
            })
        })
    }

    /// The mount `mount` is mounted in, and where that is.
    fn above(&self, mount: &Mount) -> Option<(&'a Path, &'a Mount)> {
        self.by_id.get(&mount.parent).copied().filter(|(_, parent)| parent.id != mount.id)
    }

    /// The mount the folder `at` is in, that `mount` is mounted on, and where that
    /// one is: under any other mounted at the very same path, which `mount` hides,
    /// and which says nothing of it.
    fn under(&self, at: &Path, mount: &Mount) -> Option<(&'a Path, &'a Mount)> {
        let mut under = self.above(mount)?;
        for _ in 0..self.by_id.len() {
            if under.0 != at {
                return Some(under);
            }
            under = self.above(under.1)?;
        }
        None
    }

    /// Whether `mount` (at `at`, in the mount `under`) is the whole machine, or
    /// holds it or the folder `at` is in ([`Mounts::spans`]); or is a disk with a
    /// layer of those that `place`, on that disk, is in ([`Mounts::keeps_machine`]).
    /// But by no layer whose name something is mounted on, or over
    /// ([`Layers::bare`]): a disk of keys, mounted there since, would be taken for
    /// the layer.
    fn holds_its_place(&self, (at, mount): (&Path, &Mount), (above, parent): (&Path, &Mount), place: &Path) -> bool {
        let Some(disk) = &mount.disk else { return false };
        let held = [self.mounts.lies_kept(Path::new("/")), at.parent().and_then(|folder| parent.lies(above, folder))];
        let folders = place.ancestors().take_while(|folder| folder.starts_with(&mount.root)).map(|folder| (disk.clone(), folder.to_path_buf())).collect();
        self.mounts.layers().bare.made_of(folders, false).iter().any(|((disk, whole), _)| held.iter().flatten().any(|(theirs, at)| theirs == disk && at.starts_with(whole)))
    }
}

/// `path` with the links followed of as much of it as is there.
#[cfg(target_os = "linux")]
fn as_far_as_there(path: &Path) -> Option<PathBuf> {
    path.ancestors().find_map(|above| Some(joined(&std::fs::canonicalize(above).ok()?, path.strip_prefix(above).ok()?)))
}

/// The bytes of a field as `mountinfo` writes it, a space, a tab, a line's end
/// and a `\` (in options a `,`, in a list a `:`) as `\` and three octal digits:
/// each with whether it was written so.
#[cfg(target_os = "linux")]
fn unescaped_bytes(field: &[u8]) -> Vec<(u8, bool)> {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((byte, after)) = rest.split_first() {
        let octal = (*byte == b'\\').then(|| after.get(..3)).flatten().filter(|digits| digits.iter().all(|digit| matches!(digit, b'0'..=b'7'))).and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok());
        out.push((octal.unwrap_or(*byte), octal.is_some()));
        rest = if octal.is_some() { &after[3..] } else { after };
    }
    out
}

/// A path as `mountinfo` writes it ([`unescaped_bytes`]).
#[cfg(target_os = "linux")]
fn unescaped(field: &[u8]) -> PathBuf {
    path_of(unescaped_bytes(field).into_iter().map(|(byte, _)| byte))
}

#[cfg(target_os = "linux")]
fn path_of(bytes: impl Iterator<Item = u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(std::ffi::OsString::from_vec(bytes.collect()))
}

/// `bytes` cut at each `at` that stands for itself: not one written as octal
/// digits, nor one a `\` is before (that `\` written plainly; or, `any`, as
/// octal digits too).
#[cfg(target_os = "linux")]
fn cut(bytes: &[(u8, bool)], at: u8, any: bool) -> Vec<&[(u8, bool)]> {
    let (mut out, mut start, mut taken) = (Vec::new(), 0, false);
    for (index, (byte, octal)) in bytes.iter().enumerate() {
        if taken {
            taken = false;
        } else if *byte == b'\\' && (any || !octal) {
            taken = true;
        } else if *byte == at && !octal {
            out.push(&bytes[start..index]);
            start = index + 1;
        }
    }
    out.push(&bytes[start..]);
    out
}

/// The layers an overlay's `options` name: its `upperdir`, and each `lowerdir`
/// (one after another, a `:` between, or each by a `lowerdir+` or `datadir+` of
/// its own). A path is written with a `\` before a `\`, `:` or `,` in it by some
/// kernels, as it was given, and without by others: it is taken both ways, as
/// one that leads nowhere says nothing. So is a `\` before the `:` between two
/// layers, which one kernel writes for a `:` in a name and another at the end of
/// one. One that is not absolute was named from a folder no longer known.
#[cfg(target_os = "linux")]
fn layers_named(options: &[u8]) -> Vec<PathBuf> {
    let options = unescaped_bytes(options);
    let mut layers: Vec<PathBuf> = Vec::new();
    for option in cut(&options, b',', false) {
        let Some(equals) = option.iter().position(|(byte, _)| *byte == b'=') else { continue };
        let name: Vec<u8> = option[..equals].iter().map(|(byte, _)| *byte).collect();
        let value = &option[equals + 1..];
        let named = match name.as_slice() {
            b"lowerdir" => [cut(value, b':', true), cut(value, b':', false)].concat(),
            b"upperdir" | b"lowerdir+" | b"datadir+" => vec![value],
            _ => continue,
        };
        for layer in named {
            let mut plain = Vec::with_capacity(layer.len());
            let mut bytes = layer.iter().map(|(byte, _)| *byte).peekable();
            while let Some(byte) = bytes.next() {
                let escaped = (byte == b'\\').then(|| bytes.next_if(|next| matches!(next, b'\\' | b':' | b','))).flatten();
                plain.push(escaped.unwrap_or(byte));
            }
            for path in [path_of(plain.into_iter()), path_of(layer.iter().map(|(byte, _)| *byte))] {
                if path.is_absolute() && !layers.contains(&path) {
                    layers.push(path);
                }
            }
        }
    }
    layers
}

/// The disk an NFS mount of `source` (`server:/folder`) is of, and which folder
/// of it is mounted. Linux says `/` of any folder of a server's, one bound
/// elsewhere too, and names the folder in `source` alone; two the server shares
/// may have one device number. None where `source` names none.
#[cfg(target_os = "linux")]
fn nfs_folder(device: &str, source: &[u8], root: &Path) -> Option<Lies> {
    let source: Vec<u8> = unescaped_bytes(source).into_iter().map(|(byte, _)| byte).collect();
    if source.is_empty() || source == b"none" {
        return None;
    }
    let (server, folder) = match source.windows(2).position(|pair| pair == b":/") {
        Some(colon) => (&source[..colon], path_of(source[colon + 1..].iter().copied())),
        None => (source.as_slice(), PathBuf::from("/")),
    };
    Some((format!("nfs:{device}\0{}", String::from_utf8_lossy(server)), joined(&folder, root.strip_prefix("/").unwrap_or(root))))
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
    let look = Beside::now();
    let listed = look.looked(&order.path).and_then(|()| Places::in_state(&order.within, None, threads)).and_then(|places| list_inner(order, &places, &look));
    match listed {
        Ok((entries, after)) => {
            page.entries = entries;
            page.after = after;
        }
        Err(why) => page.error = Some(why),
    }
    page
}

/// As [`list_in`], for a thread's own listing: the folder this node gave it
/// (`own`) one of its places, and held to sealed compartments' `walls` too,
/// as [`read_in_walled`] is. Inside a place it may read, a folder of Pill's
/// own data or in a thread's folder it may not see is said to be missing
/// all the same, by its name and by what it really is; none of the
/// machine's keys and logins is listed, though a place holds it; and an
/// entry that is any of those is left out before the page is cut. Every
/// other entry is named, a dot folder and a build's own (`dist`) like the
/// rest, and a link as a link wherever it leads, never followed: what
/// copies a folder whole can then refuse it for one, never pass it over
/// unsaid. So can it for a key or a login left out: the page says one was
/// ([`FolderPage::withheld`]), never its name. Pill's own data and a sealed
/// compartment's is looked for first, and is never told of, even so.
pub fn list_in_walled(order: &ListFolder, own: Option<&Path>, threads: Option<&Path>, walls: Option<&Walls>) -> FolderPage {
    let mut page = FolderPage { id: order.id.clone(), path: order.path.clone(), ..FolderPage::default() };
    let withheld = std::cell::Cell::new(false);
    let look = Rc::new(Beside::now());
    let sight = walls.map(|walls| Sight::of(walls, look.clone()));
    let listed = looked(sight.as_ref(), &look, &order.path).and_then(|()| held_to_host(sight.as_ref(), &order.path, HostUse::List)).and_then(|()| {
        let places = Places::in_state(&order.within, own, threads)?;
        let folder = inside_and_there(&places, sight.as_ref(), &order.path, &look)?.1;
        let verdict = match &sight {
            Some(sight) => {
                let verdict = sight.verdict(&folder, false, &order.path)?;
                sight.host_folder(&folder, &order.path, HostUse::List)?;
                Some(verdict)
            }
            None => None,
        };
        list_entries(&folder, order, |path| {
            let link = path.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink());
            if let Some(sight) = &sight {
                let sealed = verdict == Some(Verdict::ThreadsParent) && path.file_name().is_some_and(|name| sight.walls.hides_entry(&name.to_string_lossy()));
                if sealed || if link { sight.by_place(path) == Verdict::Walled } else { sight.hides_pills_own(path) } {
                    return true;
                }
            }
            if places.hides(path, &look) {
                withheld.set(true);
                return true;
            }
            !link && sight.as_ref().is_some_and(|sight| sight.hides_host_entry(path))
        })
    });
    match listed {
        Ok((entries, after)) => {
            page.withheld = withheld.get();
            page.entries = entries;
            page.after = after;
        }
        Err(why) => page.error = Some(why),
    }
    page
}

fn list_inner(order: &ListFolder, places: &Places, look: &Beside) -> Result<(Vec<FolderEntry>, Option<String>), String> {
    let folder = places.inside_beside(&order.path, look)?.1;
    list_entries(&folder, order, |path| places.hides(path, look))
}

/// [`Beside::looked`], and as the walls a read is held to were made
/// ([`Sight::looked`]).
fn looked(sight: Option<&Sight<'_>>, look: &Beside, shown: &str) -> Result<(), String> {
    sight.map_or_else(|| look.looked(shown), |sight| sight.looked(shown))
}

/// [`Places::inside_beside`], for a read held to walls: what is Pill's own by
/// another path is said to be missing before a word of the places, as what lies
/// in one is refused in other words than what is not there.
fn inside_and_there(places: &Places, sight: Option<&Sight<'_>>, path: &str, look: &Beside) -> Result<(PathBuf, PathBuf), String> {
    let inside = places.inside_beside(path, look);
    if let (Err(_), Some(sight)) = (&inside, sight) {
        if std::fs::canonicalize(expand(path)).is_ok_and(|resolved| sight.walled_elsewhere(&resolved)) {
            return Err(sight.walls.missing(path));
        }
    }
    inside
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
    fn hides(&self, path: &Path, look: &Beside, folder: impl FnOnce() -> bool) -> bool {
        match self {
            Named::Whole(places) => places.hides(path, look),
            Named::Folders => !folder() || denied(path) || look.shut(path, None),
        }
    }
}

/// `allowed`: the places a fine-grained listing names whole (`Some(None)`:
/// none of them is on this machine); `None`, held to no such thing.
fn list_held(order: &ListFolder, walls: Option<&Walls>, allowed: Option<Option<Places>>) -> FolderPage {
    let mut page = FolderPage { id: order.id.clone(), path: order.path.clone(), ..FolderPage::default() };
    let look = Rc::new(Beside::now());
    let sight = walls.map(|walls| Sight::of(walls, look.clone()));
    // (A member's own is held to nothing that a mount could lead past.)
    let known = if walls.is_some() || allowed.is_some() { looked(sight.as_ref(), &look, &order.path) } else { Ok(()) };
    let listed = known.and_then(|()| held_to_host(sight.as_ref(), &order.path, HostUse::List)).and_then(|()| resolve_unrestricted(&order.path)).and_then(|folder| {
        let verdict = match &sight {
            Some(sight) => {
                let verdict = sight.verdict(&folder, false, &order.path)?;
                sight.host_folder(&folder, &order.path, HostUse::List)?;
                Some(verdict)
            }
            None => None,
        };
        let named = match &allowed {
            None => None,
            Some(Some(places)) if places.holds_beside(&folder, &look) => Some(Named::Whole(places)),
            Some(_) if denied(&folder) || look.shut(&folder, None) => return Err(format!("{} holds keys, logins or Pill's own state, and is never read", order.path)),
            Some(_) => Some(Named::Folders),
        };
        page.folders_only = named.as_ref().map(|named| matches!(named, Named::Folders));
        if !folder.is_dir() {
            return Err(format!("{} is not a folder", order.path));
        }
        let glob = order.glob.as_deref().filter(|glob| !glob.trim().is_empty()).map(glob::Glob::new).transpose()?;
        if order.depth.unwrap_or(1) > 1 {
            let root_parent = verdict == Some(Verdict::ThreadsParent);
            return Ok((folder.clone(), list_tree(&folder, order, (sight.as_ref(), &look), glob.as_ref(), root_parent, named.as_ref())?));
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
            if named.as_ref().is_some_and(|named| named.hides(path, &look, || path.symlink_metadata().is_ok_and(|meta| meta.is_dir()))) {
                return true;
            }
            match (&sight, verdict) {
                (Some(sight), Some(Verdict::ThreadsParent)) => sight.hides_in_threads(path),
                (Some(sight), Some(Verdict::Open)) => sight.hides_open_entry(path),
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
fn list_tree(folder: &Path, order: &ListFolder, (sight, look): (Option<&Sight<'_>>, &Beside), glob: Option<&glob::Glob>, root_parent: bool, named: Option<&Named<'_>>) -> Result<(Vec<FolderEntry>, Option<String>, bool), String> {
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
            if named.is_some_and(|named| named.hides(&path, look, || item.kind == FileKind::Folder)) {
                continue;
            }
            let mut parent_here = false;
            if let Some(sight) = sight {
                let verdict = if item.kind == FileKind::Folder {
                    sight.verdict(&path, false, &shown).ok()
                } else if in_parent {
                    None
                } else {
                    // A file by its name, and (on Unix) by what it really
                    // is: a hard link to a record file is walled as it is.
                    Some(sight.by_place(&path)).filter(|v| *v != Verdict::Walled && !(item.kind == FileKind::File && sight.walls.is_walled_identity(&path)))
                };
                let verdict = verdict.filter(|_| !sight.hides_host_entry(&path));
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
    read_in_held(order, own, threads, walls, || Rc::new(Beside::now()))
}

/// As [`read_in_walled`], with what was looked up for `at`, a place looked at
/// for this same read: what is mounted is then looked up once for both. Never
/// one kept from another read, as what is mounted may have changed since.
pub fn read_in_walled_beside(order: &ReadFile, own: Option<&Path>, threads: Option<&Path>, walls: Option<&Walls>, at: &Whereabouts) -> FilePiece {
    read_in_held(order, own, threads, walls, || at.look_for_a_read())
}

fn read_in_held(order: &ReadFile, own: Option<&Path>, threads: Option<&Path>, walls: Option<&Walls>, look: impl FnOnce() -> Rc<Beside>) -> FilePiece {
    let mut piece = FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, ..FilePiece::default() };
    if let Err(why) = read_inner(order, own, threads, walls, look, &mut piece) {
        piece.error = Some(why);
    }
    piece
}

fn read_inner(order: &ReadFile, own: Option<&Path>, threads: Option<&Path>, walls: Option<&Walls>, look: impl FnOnce() -> Rc<Beside>, piece: &mut FilePiece) -> Result<(), String> {
    let lines = lines::Lines::of(order).transpose()?;
    let look = look();
    let sight = walls.map(|walls| Sight::of(walls, look.clone()));
    looked(sight.as_ref(), &look, &order.path)?;
    held_to_host(sight.as_ref(), &order.path, HostUse::Read)?;
    let (root, path) = inside_and_there(&Places::in_state(&order.within, own, threads)?, sight.as_ref(), &order.path, &look)?;
    if let Some(sight) = &sight {
        sight.verdict(&path, true, &order.path)?;
        sight.host_file(&path, &order.path)?;
    }
    let file = open_file_under(&root, &path, &order.path)?;
    if let Some(sight) = &sight {
        sight.opened(&path, &file, &order.path)?;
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
    read_unrestricted_held(order, walls, || Rc::new(Beside::now()))
}

/// As [`read_unrestricted_walled`], with what was looked up for `at`, a place
/// looked at for this same read, as [`read_in_walled_beside`].
pub fn read_unrestricted_walled_beside(order: &ReadFile, walls: Option<&Walls>, at: &Whereabouts) -> FilePiece {
    read_unrestricted_held(order, walls, || at.look_for_a_read())
}

/// `look`: asked for only where there are `walls`.
fn read_unrestricted_held(order: &ReadFile, walls: Option<&Walls>, look: impl FnOnce() -> Rc<Beside>) -> FilePiece {
    let mut piece = FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, ..FilePiece::default() };
    let lines = match lines::Lines::of(order).transpose() {
        Ok(lines) => lines,
        Err(why) => {
            piece.error = Some(why);
            return piece;
        }
    };
    let sight = walls.map(|walls| Sight::of(walls, look()));
    let known = sight.as_ref().map_or(Ok(()), |sight| sight.looked(&order.path));
    let read = known
        .and_then(|()| held_to_host(sight.as_ref(), &order.path, HostUse::Read))
        .and_then(|()| resolve_unrestricted(&order.path))
        .and_then(|path| match &sight {
            Some(sight) => {
                sight.verdict(&path, true, &order.path)?;
                sight.host_file(&path, &order.path)?;
                Ok(path)
            }
            None => Ok(path),
        })
        // Opened a part at a time from `/`, none of them a link: the very
        // file the resolved path was looked at as, never one swapped in.
        .and_then(|path| open_plain_file(&path, &order.path).map(|file| (path, file)))
        .and_then(|(path, file)| match &sight {
            Some(sight) => sight.opened(&path, &file, &order.path).map(|()| file),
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
///
/// On Linux, by where the mounts say a place lies too ([`Sight`]): a folder
/// below one of Pill's, or below one of the user's keys', mounted elsewhere;
/// a disk mounted in one, where it is mounted besides; and the layers an
/// overlay keeps them in, where what is there has other inodes.
#[derive(Clone, Debug)]
pub struct Walls {
    /// `<data>`, resolved, a part at a time.
    data: Vec<Vec<String>>,
    /// Pill's other data folders, resolved.
    roots: Vec<Vec<String>>,
    /// `<data>/threads` and `<data>/sandbox-packs`, resolved.
    folders: Vec<Vec<String>>,
    /// All of those as they are named on disk, `folders` last, to be found by
    /// where each lies ([`Sight`]).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    places: Vec<PathBuf>,
    /// The files of [`Walls::with_secret_files`], resolved.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    secrets: Vec<PathBuf>,
    /// The threads it may see, by id, lower-cased.
    allowed: Vec<String>,
    /// The keys and logins of the machine's user, by where they really lie.
    host: HostVaults,
    /// Pill's own files deeper in its data ([`Walls::with_nested`]).
    #[cfg_attr(not(any(unix, windows)), allow(dead_code))]
    nested: Nested,
    #[cfg(any(unix, windows))]
    ids: WallIds,
    /// What is mounted could not be looked up as they were made
    /// ([`Beside::unread`]): what the files are in an overlay's layers is not
    /// known, so any file may be one of them.
    unread: Option<i32>,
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
            // Each folder in the layers it is kept in too, on a count of its own.
            let look = Beside::now();
            let mut out = VaultIds { truncated: look.unread().is_some(), ..VaultIds::default() };
            let numbered = |folders: &[PathBuf]| -> Vec<PathBuf> { folders.iter().flat_map(|folder| look.each_number(folder)).collect() };
            for secrets in numbered(&self.secrets) {
                out.truncated |= ids_below([secrets], NESTED_SEEN_MOST, &|_| false, &mut out.ids);
            }
            // More of these than are looked at refuses nothing: an ordinary
            // file with two names is changed as any other.
            for folder in numbered(&self.folders) {
                ids_below([folder], NESTED_SEEN_MOST, &shared_by_links, &mut out.ids);
            }
            let is_allowed = |thread: &Path| thread.file_name().is_some_and(|name| allowed.contains(&name.to_string_lossy().to_lowercase()));
            let in_each = |folders: &[PathBuf]| -> Vec<PathBuf> { folders.iter().flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten()).map(|thread| thread.path()).collect() };
            let threads = in_each(&numbered(&self.threads));
            // (Whether the thread is one it may see, and a home of its.)
            let mut homes: Vec<(bool, PathBuf)> = threads.iter().map(|thread| (is_allowed(thread), thread.join(THREAD_OVERLAYS))).collect();
            homes.extend(in_each(&numbered(&self.apart)).into_iter().map(|home| (is_allowed(&home), home)));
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
            let look = Beside::now();
            let mut out = VaultIds { truncated: look.unread().is_some(), ..VaultIds::default() };
            for vault in self.paths.iter().flat_map(|vault| look.each_number(vault)) {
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
fn held_to_host(sight: Option<&Sight<'_>>, asked: &str, using: HostUse) -> Result<(), String> {
    let Some(sight) = sight else { return Ok(()) };
    let named = named_path(asked);
    if sight.by_place(&named) == Verdict::Walled {
        return Ok(());
    }
    match using {
        HostUse::Read => (sight.host_read(&named) != HostRead::Never).then_some(()).ok_or_else(|| host_never_read(asked)),
        _ => sight.host_folder(&named, asked, using),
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
        let look = Beside::now();
        #[cfg(any(unix, windows))]
        let ids = {
            #[cfg(unix)]
            let id = |path: &Path| std::fs::metadata(path).ok().map(|meta| identity(&meta));
            #[cfg(windows)]
            let id = |path: &Path| pill_platform::sealed_root::FileIdentity::of_path(path).ok();
            let mut records = Vec::new();
            // Each folder by its other paths too, where it is another on disk:
            // a file there has its own number, and hard links by that one.
            let numbered = |dirs: &mut dyn Iterator<Item = &PathBuf>| -> Vec<PathBuf> { dirs.flat_map(|dir| look.each_number(dir)).collect() };
            let dirs = numbered(&mut std::iter::once(&resolved).chain(roots.iter()));
            for dir in &dirs {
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
            WallIds { walled: dirs.iter().filter_map(|dir| id(dir)).collect(), folders: numbered(&mut folders.iter()).iter().filter_map(|dir| id(dir)).collect(), records }
        };
        Walls {
            data: vec![folded_parts(&resolved)],
            roots: roots.iter().map(|root| folded_parts(root)).collect(),
            folders: folders.iter().map(|folder| folded_parts(folder)).collect(),
            places: std::iter::once(resolved).chain(roots).chain(folders).collect(),
            secrets: Vec::new(),
            allowed: allowed.iter().map(|thread| thread.trim().to_lowercase()).filter(|thread| !thread.is_empty()).collect(),
            host: HostVaults::of(&expand("~")),
            nested: Nested::default(),
            #[cfg(any(unix, windows))]
            ids,
            unread: look.unread(),
        }
    }

    /// These walls, with each of `files` (a node's own key file,
    /// `PILL_NODE_KEY_FILE`, wherever it lies) held as Pill's secrets are
    /// (on Unix, by what each really is): never read for an agent by that
    /// path or by any hard link to it, nor on Linux by any other path that
    /// leads there ([`Sight`]). A folder is passed over.
    pub fn with_secret_files(mut self, files: &[PathBuf]) -> Walls {
        #[cfg(unix)]
        {
            let look = Beside::now();
            self.unread = self.unread.or(look.unread());
            let is_file = |path: &PathBuf| std::fs::metadata(path).ok().filter(|meta| meta.is_file());
            for file in files.iter().filter(|file| is_file(file).is_some()) {
                for id in look.each_number(file).iter().filter_map(is_file).map(|meta| identity(&meta)) {
                    if !self.ids.records.contains(&id) {
                        self.ids.records.push(id);
                    }
                }
            }
        }
        for file in files.iter().filter(|file| !file.is_dir()).map(|file| resolved_as_far_as_there(file)) {
            if !self.secrets.contains(&file) {
                self.secrets.push(file);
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
        self
    }

    /// These walls, with `home` as the home folder whose keys and logins
    /// are never read: for a user whose home is kept elsewhere than this
    /// process's own says.
    pub fn with_home(mut self, home: &Path) -> Walls {
        self.host = HostVaults::of(home);
        self
    }

    /// Whether the file opened as `file` is one of the machine's keys and
    /// logins under another name (a hard link): on Unix looked for only where
    /// a file has more than one. Where a vault held more than was looked at,
    /// a file with more than one name may be one of its ([`VaultLink::Unsure`]);
    /// so may one that cannot be looked at.
    #[cfg(unix)]
    fn vault_link(&self, file: &std::fs::File) -> VaultLink {
        use std::os::unix::fs::MetadataExt;
        file.metadata().map_or(VaultLink::Unsure, |meta| self.vault_link_of(identity(&meta), meta.nlink()))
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

    /// The own folder of a thread this read may see that `path` is in, by its
    /// name.
    #[cfg(target_os = "linux")]
    fn own_folder_of(&self, path: &Path) -> Option<PathBuf> {
        // (Last among them, one for each of [`THREADS_FOLDERS`].)
        self.places.iter().rev().take(self.folders.len()).find_map(|folder| {
            let thread = path.strip_prefix(folder).ok()?.components().next()?;
            self.allowed.contains(&thread.as_os_str().to_string_lossy().to_lowercase()).then(|| folder.join(thread))
        })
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

    /// Whether the file opened as `file` is a record file of Pill's, by
    /// what it really is: on Windows a file whose identity cannot be read
    /// is taken for one (never read).
    #[cfg(unix)]
    fn is_record_file(&self, file: &std::fs::File) -> bool {
        self.unread.is_some() || file.metadata().is_ok_and(|meta| self.ids.records.contains(&identity(&meta)))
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
        if self.unread.is_some() {
            return Some(Kept::Unsure);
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
            if self.unread.is_some() {
                return true;
            }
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
    /// the machine's keys and logins ([`Sight::hides_host_entry`]). Of one
    /// entry alone: a listing looks at all of its own beside each other.
    pub fn hides_open_entry(&self, path: &Path) -> bool {
        Sight::now(self).hides_open_entry(path)
    }

    /// What a refused path is said as: the words of one not there
    /// (`ENOENT`, `ERROR_FILE_NOT_FOUND`: both 2), noted as the system's
    /// own failure ([`with_failure`]) as a missing one's is.
    pub fn missing(&self, shown: &str) -> String {
        os_failed(shown, std::io::Error::from_raw_os_error(2))
    }
}

/// [`Walls`], for the places of one read, one listing, or one thread of a
/// search's: with what is mounted, looked up once for all of them ([`Beside`]).
/// By a place's own path the walls say what it is ([`Walls::by_name`]); this
/// says it by every other path that leads there as well, a folder's mounted
/// elsewhere and those of the layers an overlay is made of, as if it were asked
/// for by Pill's own path or by the user's.
struct Sight<'a> {
    walls: &'a Walls,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    look: Rc<Beside>,
    /// The last place looked at: each is asked of more than once.
    #[cfg(target_os = "linux")]
    last: std::cell::RefCell<Option<(PathBuf, Rc<Stands>)>>,
}

/// What a place is by its other paths ([`Sight::stands`]).
#[cfg(target_os = "linux")]
#[derive(Debug)]
struct Stands {
    pills: Verdict,
    /// Whether a listing of a `threads` folder leaves it out: not for being no
    /// thread's, as a name there by its own path is not.
    hidden: bool,
    /// What it is of the machine's keys and logins, by the strictest of them.
    host: HostRead,
    /// It is the SSH folder, by every path that is one of the keys and logins.
    ssh: bool,
}

/// What a place is by one path to it, in Pill's data.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stand {
    /// In the folder of a thread this read may see.
    Own,
    /// A project mounted in the folder of one it may not.
    Project,
    /// A disk mounted in the folder of one it may not.
    Disk,
    Parent,
    /// Straight in a `threads` folder, and no thread's.
    Loose,
    Walled,
}

/// Where on another path to a place what leads there is mounted: how many
/// names the place is below that, and whether a whole disk is.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
struct Mounted {
    names: usize,
    disk: bool,
}

/// How strictly a read of one of the machine's keys and logins is held.
#[cfg(target_os = "linux")]
fn strictness(read: HostRead) -> u8 {
    match read {
        HostRead::Open => 0,
        HostRead::Env => 1,
        HostRead::PublicKey => 2,
        HostRead::Never => 3,
    }
}

impl<'a> Sight<'a> {
    fn now(walls: &'a Walls) -> Sight<'a> {
        Sight::of(walls, Rc::new(Beside::now()))
    }

    /// `look`: held to no other walls before.
    fn of(walls: &'a Walls, look: Rc<Beside>) -> Sight<'a> {
        Sight {
            walls,
            look,
            #[cfg(target_os = "linux")]
            last: std::cell::RefCell::default(),
        }
    }

    /// Refused, in the system's own words, where what is mounted could not be
    /// looked up, now or as the walls were made ([`Beside::looked`]).
    fn looked(&self, shown: &str) -> Result<(), String> {
        self.look.looked(shown)?;
        self.walls.unread.map_or(Ok(()), |code| Err(os_failed(shown, std::io::Error::from_raw_os_error(code))))
    }

    /// What `path` is by the names of its parts, and by every other path that
    /// leads there.
    fn by_place(&self, path: &Path) -> Verdict {
        let by_name = self.walls.by_name(path);
        #[cfg(target_os = "linux")]
        if by_name != Verdict::Walled {
            return self.stands(path).map_or(by_name, |stands| by_name.max(stands.pills));
        }
        by_name
    }

    /// Whether `path`, which is not walled by its name, is by another path.
    fn walled_elsewhere(&self, path: &Path) -> bool {
        #[cfg(target_os = "linux")]
        return self.stands(path).is_some_and(|stands| stands.pills == Verdict::Walled);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = path;
            false
        }
    }

    /// Whether a listing of a `threads` folder leaves out its entry `path`.
    fn hides_in_threads(&self, path: &Path) -> bool {
        let name = path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
        #[cfg(target_os = "linux")]
        let elsewhere = || self.stands(path).is_some_and(|stands| stands.hidden);
        #[cfg(not(target_os = "linux"))]
        let elsewhere = || false;
        self.walls.hides_entry(&name) || self.walls.is_walled_identity(path) || elsewhere()
    }

    /// What a read of `path` is to the machine's keys and logins
    /// ([`HostVaults::read`]), by every path that leads there.
    fn host_read(&self, path: &Path) -> HostRead {
        let by_name = self.walls.host.read(path);
        #[cfg(target_os = "linux")]
        if let Some(stands) = self.stands(path).filter(|stands| strictness(stands.host) > strictness(by_name)) {
            return stands.host;
        }
        by_name
    }

    /// Whether `path` is the SSH folder itself, by any path that leads there.
    fn is_ssh(&self, path: &Path) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(stands) = self.stands(path).filter(|stands| stands.host == HostRead::Never) {
            return stands.ssh;
        }
        self.walls.host.is_ssh(path)
    }

    /// What `path` is by its other paths: nothing where there are none
    /// ([`Mounts::once`]).
    #[cfg(target_os = "linux")]
    fn stands(&self, path: &Path) -> Option<Rc<Stands>> {
        // Not known: so it may be any of what is held.
        if self.look.unread().is_some() {
            return Some(Rc::new(Stands { pills: Verdict::Walled, hidden: true, host: HostRead::Never, ssh: false }));
        }
        if self.look.mounts.once(path) {
            return None;
        }
        if let Some((_, known)) = self.last.borrow().as_ref().filter(|(last, _)| last == path) {
            return Some(known.clone());
        }
        let stands = Rc::new(self.stands_by_mounts(path));
        *self.last.borrow_mut() = Some((path.to_path_buf(), stands.clone()));
        Some(stands)
    }

    /// [`Sight::stands`], looked up:
    ///
    /// - by where the place lies, and each folder on the way, an overlay's
    ///   layers too: what is in a folder of Pill's is so wherever that is
    ///   mounted;
    /// - by each other path that leads there: what is mounted in a folder of
    ///   Pill's is so where it is from. Not by a mount of the whole machine
    ///   ([`Mounts::wide`]), nor, in the folder of a thread it may see, by one
    ///   of a folder that holds that ([`only_with`]).
    #[cfg(target_os = "linux")]
    fn stands_by_mounts(&self, path: &Path) -> Stands {
        let (walls, mounts) = (self.walls, &self.look.mounts);
        let held = self.look.walled.get_or_init(|| {
            let of = |paths: &'a [PathBuf], why: Keeps| paths.iter().map(move |path| (path.as_path(), why));
            Held::of(mounts, of(&walls.places, Keeps::Pills).chain(of(&walls.secrets, Keeps::Secret)).chain(of(&walls.host.paths, Keeps::Vault)))
        });
        let mut pills: Vec<Stand> = Vec::new();
        let mut host: Vec<PathBuf> = Vec::new();
        let mut at = |lies: &Lies, on: Option<Mounted>| {
            let mut stand = None;
            for (named, why) in held.at(lies) {
                match why {
                    // By a `threads` folder, where it is in one, though that is
                    // in another folder of Pill's by another path.
                    Keeps::Pills => stand = stand.filter(|stand| *stand != Stand::Walled).or(self.stand(&named, on)),
                    Keeps::Secret => pills.push(Stand::Walled),
                    Keeps::Vault | Keeps::Never => host.push(named),
                }
            }
            pills.extend(stand);
        };
        let way = mounts.way(path);
        for (above, lies) in &way {
            mounts.placed(path, above, lies).iter().for_each(|lies| at(lies, None));
        }
        let own = self.walls.own_folder_of(path).filter(|own| match (way.first(), mounts.lies(own)) {
            (Some((at, lies)), Some(own_lies)) => at == path && stays(path, lies, own, &own_lies),
            _ => false,
        });
        let mut others = Vec::new();
        for way in mounts.ways_to(path) {
            if own.as_ref().is_some_and(|own| only_with(path, own, &way.on, &way.other)) || mounts.wide(&way) {
                continue;
            }
            let on = Mounted { names: way.other.components().count().saturating_sub(way.on.components().count()), disk: way.whole.as_ref().is_some_and(|(_, whole)| whole.parent().is_none()) };
            mounts.placed_above(&way).iter().for_each(|lies| at(lies, Some(on)));
            others.push(way.other);
        }
        host.extend(others);
        let any = |stand: Stand| pills.contains(&stand);
        // A disk mounted in a thread's folder is that thread's, but where one it
        // may see works in it too.
        let kept = any(Stand::Walled) || (any(Stand::Disk) && !any(Stand::Own));
        let verdict = if kept || any(Stand::Loose) {
            Verdict::Walled
        } else if any(Stand::Parent) {
            Verdict::ThreadsParent
        } else {
            Verdict::Open
        };
        let read = host.iter().map(|path| walls.host.read(path)).max_by_key(|read| strictness(*read));
        let read = read.unwrap_or(HostRead::Open);
        let ssh = || host.iter().map(PathBuf::as_path).chain([path]).filter(|path| walls.host.read(path) == HostRead::Never).all(|path| walls.host.is_ssh(path));
        Stands { pills: verdict, hidden: kept, host: read, ssh: read == HostRead::Never && ssh() }
    }

    /// What `named`, a path in Pill's data, is; `on`: where what leads there is
    /// mounted, for another path to a place.
    #[cfg(target_os = "linux")]
    fn stand(&self, named: &Path, on: Option<Mounted>) -> Option<Stand> {
        let parts = folded_parts(named);
        for folder in &self.walls.folders {
            let Some(rest) = parts.strip_prefix(folder.as_slice()) else { continue };
            let Some(thread) = rest.first() else { return Some(Stand::Parent) };
            let allowed = self.walls.allowed.contains(thread);
            if rest.get(1).is_some_and(|name| name == THREAD_OVERLAYS) {
                return Some(Stand::Walled);
            }
            // Mounted below the thread's own folder, not that folder itself.
            let mounted = on.filter(|on| rest.len().saturating_sub(on.names) > 1);
            return Some(match mounted {
                _ if allowed => Stand::Own,
                Some(on) if on.disk => Stand::Disk,
                Some(_) => Stand::Project,
                None if rest.len() == 1 && !self.walls.hides_entry(thread) => Stand::Loose,
                None => Stand::Walled,
            });
        }
        self.walls.by_name(named).eq(&Verdict::Walled).then_some(Stand::Walled)
    }

    /// Whether a file at `resolved`, named `asked`, may be read, held to the
    /// machine's keys and logins: never one of them, whatever link led there.
    /// A project's `.env` only by its own name, which is what the member is
    /// asked about; a public key only as a file of its own, no link.
    fn host_file(&self, resolved: &Path, asked: &str) -> Result<(), String> {
        let named = named_path(asked);
        let (as_named, as_is) = (self.host_read(&named), self.host_read(resolved));
        if as_named == HostRead::Never || as_is == HostRead::Never {
            return Err(host_never_read(asked));
        }
        if as_named == HostRead::PublicKey || as_is == HostRead::PublicKey {
            let plain = as_named == HostRead::PublicKey && as_is == HostRead::PublicKey && std::fs::symlink_metadata(&named).is_ok_and(|meta| meta.is_file());
            return if plain { Ok(()) } else { Err(host_never_read(asked)) };
        }
        // (By the name it was asked by: another path of the file's is none.)
        if as_is == HostRead::Env && self.walls.host.read(&named) != HostRead::Env {
            return Err(format!("{asked} leads to a project's .env file: read it by its own path, so its owner is asked"));
        }
        Ok(())
    }

    /// Whether the folder at `path` (as named, or resolved), asked as
    /// `asked`, may be listed or searched, held to the machine's keys and
    /// logins.
    fn host_folder(&self, path: &Path, asked: &str, using: HostUse) -> Result<(), String> {
        if using == HostUse::List && self.is_ssh(path) {
            return Ok(());
        }
        match self.host_read(path) {
            HostRead::Never => Err(host_never_read(asked)),
            _ => Ok(()),
        }
    }

    /// Whether a listing leaves out its entry `path` as one of the machine's
    /// keys and logins: by its name, by where a link leads, and in the SSH
    /// folder everything but a public key that is a file of its own. The SSH
    /// folder itself is named, as it is listed.
    fn hides_host_entry(&self, path: &Path) -> bool {
        match self.host_read(path) {
            HostRead::Never => !self.is_ssh(path),
            HostRead::PublicKey => !std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file()),
            HostRead::Open | HostRead::Env => self.link_to_vault(path),
        }
    }

    /// Whether `path` is a link that leads to one of the machine's keys and
    /// logins, looked at as [`leads_to_secret`] looks at one.
    fn link_to_vault(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
            && leads_via(path, &[], link_looks(), LINK_WAIT, Arc::new(canonical), &|to| matches!(self.host_read(to), HostRead::Never | HostRead::PublicKey))
    }

    /// Whether a search passes `path` over: one of the machine's keys and
    /// logins, a public key, a project's `.env`, or a link to any of them.
    fn unsearched(&self, path: &Path) -> bool {
        self.host_read(path) != HostRead::Open || self.link_to_vault(path)
    }

    /// Whether the file read as a public key at `resolved` holds a private
    /// one (a key renamed `.pub`), looked at whole. The file is left at its
    /// start; one that cannot be looked at, or is larger than any public key
    /// ([`KEY_PROBE`]), is taken for one.
    fn holds_private_key(&self, resolved: &Path, file: &std::fs::File) -> bool {
        if self.host_read(resolved) != HostRead::PublicKey {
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
        if self.walls.is_record_file(file) {
            return Err(self.walls.missing(asked));
        }
        match self.walls.vault_link(file) {
            VaultLink::Unsure => Err(host_link_unsure(asked)),
            VaultLink::No if !self.holds_private_key(resolved, file) => Ok(()),
            _ => Err(host_never_read(asked)),
        }
    }

    /// What `resolved` (a file when `file`, else a folder) is to this read,
    /// or why it is refused, as the request named it (`shown`): by its
    /// names first, so a walled path is said to be missing and never tells
    /// what the system would have said of it; then (on Unix) by what it
    /// really is, a failure to look being the system's own words (a
    /// permission wanted keeps its hint), never read past.
    fn verdict(&self, resolved: &Path, file: bool, shown: &str) -> Result<Verdict, String> {
        let by_name = match self.by_place(resolved) {
            Verdict::ThreadsParent if file => Verdict::Walled,
            other => other,
        };
        if by_name == Verdict::Walled {
            return Err(self.walls.missing(shown));
        }
        #[cfg(any(unix, windows))]
        let by_name = match self.walls.by_identity(resolved, file) {
            Ok(Verdict::Walled) => return Err(self.walls.missing(shown)),
            Ok(by_identity) => by_name.max(by_identity),
            Err(err) => return Err(os_failed(shown, err)),
        };
        // Nowhere else is what a file really is looked at: never read.
        #[cfg(not(any(unix, windows)))]
        return Err(self.walls.missing(shown));
        #[cfg(any(unix, windows))]
        Ok(by_name)
    }

    /// Whether a listing of a folder open to the read leaves out its entry
    /// `path` ([`Walls::hides_open_entry`]).
    fn hides_open_entry(&self, path: &Path) -> bool {
        self.hides_pills_own(path) || self.hides_host_entry(path)
    }

    /// The part of [`Sight::hides_open_entry`] that is never told of, not
    /// even that something was left out: Pill's own data and what a sealed
    /// compartment holds, never the machine's keys and logins.
    fn hides_pills_own(&self, path: &Path) -> bool {
        self.by_place(path) == Verdict::Walled || self.walls.is_walled_identity(path) || self.walls.is_overlays_identity(path)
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

/// Opens `resolved` (a path [`Places::inside_beside`] resolved inside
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
    let walk = Walk::new(&order.folder)?;
    let beside = walk.beside();
    let sight = walls.map(|walls| Sight::of(walls, beside.clone()));
    looked(sight.as_ref(), &beside, &order.folder)?;
    held_to_host(sight.as_ref(), &order.folder, HostUse::Search)?;
    let folder = match &places {
        None => resolve_unrestricted(&order.folder)?,
        Some(places) => inside_and_there(places, sight.as_ref(), &order.folder, &beside)?.1,
    };
    if let Some(sight) = &sight {
        root_verdict = Some(sight.verdict(&folder, false, &order.folder)?);
        sight.host_folder(&folder, &order.folder, HostUse::Search)?;
    }
    // What is never read: inside a thread's own folder, what holds secrets
    // there, though that folder lies in Pill's own state.
    let never = |path: &Path| match &places {
        Some(places) => places.hides(path, &walk.beside()),
        None => denied(path) || walk.beside().shut(path, None),
    };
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
                say_indexed(&folder, paths, &query, &tally, stop, &found, &never, passed);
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
    let look = Look { walls, walk: &walk, passed, glob: glob.as_ref(), context, parents: &parents };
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

/// What a name search says of `paths`, as the system's index has them: held to
/// what a walk that came to each is, so none that is `never` read, no file that
/// `passed` says, and nothing that is no longer there.
#[allow(clippy::too_many_arguments)]
fn say_indexed(folder: &Path, paths: Vec<PathBuf>, query: &Query, tally: &Tally, stop: &AtomicBool, found: &Sender<FileMatch>, never: &dyn Fn(&Path) -> bool, passed: &Passed<'_>) {
    for path in paths {
        if tally.stopping(stop) {
            break;
        }
        if never(&path) {
            continue;
        }
        tally.files.fetch_add(1, Ordering::Relaxed);
        let Some(relative) = relative(folder, &path) else { continue };
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if !query.names.is_match(&name) {
            continue;
        }
        let said = std::fs::symlink_metadata(&path).is_ok_and(|meta| !(meta.is_file() && passed(&path, &meta)));
        if said && tally.take(stop) {
            let _ = found.send(FileMatch { path: relative, ..FileMatch::default() });
        }
    }
}

/// One search, by whose threads its places are looked at: each thread with
/// what is mounted looked up once, as it is not to be shared by two.
struct Walk {
    id: u64,
    /// What is mounted, as it was when the search began: looked up once for all
    /// its threads, so that none goes on without it.
    #[cfg(target_os = "linux")]
    mounts: (Arc<Known>, Arc<Layers>),
}

impl Walk {
    /// Refused where what is mounted could not be looked up
    /// ([`Beside::looked`]), for a search of the folder asked for as `shown`.
    fn new(shown: &str) -> Result<Walk, String> {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let look = Beside::now();
        look.looked(shown)?;
        Ok(Walk {
            id: LAST.fetch_add(1, Ordering::Relaxed),
            #[cfg(target_os = "linux")]
            mounts: look.mounts.shared(),
        })
    }

    /// What is mounted, for one thread's places.
    fn look(&self) -> Beside {
        #[cfg(target_os = "linux")]
        {
            let (known, layers) = self.mounts.clone();
            Beside { mounts: Mounts { known, layers: layers.into(), ..Mounts::default() }, ..Beside::default() }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Beside::default()
        }
    }

    /// What this thread looks its places up beside. (The threads of a walk end
    /// with it; the one that asked for it keeps the last one's.)
    fn beside(&self) -> Rc<Beside> {
        thread_local! {
            static BESIDE: std::cell::RefCell<Option<(u64, Rc<Beside>)>> = const { std::cell::RefCell::new(None) };
        }
        BESIDE.with_borrow_mut(|had| match had {
            Some((walk, beside)) if *walk == self.id => beside.clone(),
            _ => {
                let beside = Rc::new(self.look());
                *had = Some((self.id, beside.clone()));
                beside
            }
        })
    }
}

/// What a search's walk is held to beside its query: the walls of an
/// agent's search, the files it never reads, its glob, and the lines of
/// context it gives.
struct Look<'a> {
    walls: Option<&'a Walls>,
    walk: &'a Walk,
    passed: &'a Passed<'a>,
    glob: Option<&'a glob::Glob>,
    context: usize,
    parents: &'a std::sync::Mutex<Vec<PathBuf>>,
}

impl Look<'_> {
    /// Whether the walk may go on with `path`: a folder held to the walls
    /// by what it really is, a file by its name and its folder.
    fn open(&self, path: &Path, is_dir: bool) -> bool {
        let Some(sight) = self.walls.map(|walls| Sight::of(walls, self.walk.beside())) else { return true };
        if sight.unsearched(path) {
            return false;
        }
        if is_dir {
            return match sight.verdict(path, false, "") {
                Ok(Verdict::ThreadsParent) => {
                    self.parents.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(path.to_path_buf());
                    true
                }
                Ok(_) => true,
                Err(_) => false,
            };
        }
        if sight.by_place(path) == Verdict::Walled {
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
            // Not opened (a permission): its name is the user's to see, but for
            // a file of Pill's.
            Err(_) => std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && !(self.passed)(path, &meta)) && !self.walls.is_some_and(|walls| walls.is_walled_identity(path)),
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
#[cfg(all(test, unix))]
mod whereabouts_tests {
    use super::*;

    fn below(path: &str, root: &str, fold: bool) -> Option<PathBuf> {
        below_named(&one_name(Path::new(path)), &one_name(Path::new(root)), fold)
    }

    /// A Mac's data volume names a place a second way, in any case, whichever
    /// of the two is named by it; another volume is another place.
    #[test]
    fn a_macs_data_volume_is_no_other_place() {
        let rest = Some(PathBuf::from("threads/x"));
        for (path, root) in [("/System/Volumes/Data/srv/node/threads/x", "/srv/node"), ("/system/volumes/DATA/srv/node/threads/x", "/srv/node"), ("/srv/node/threads/x", "/System/Volumes/Data/srv/node")] {
            assert_eq!(below(path, root, false), rest, "{path} in {root}");
        }
        assert_eq!(below("/srv/node", "/System/Volumes/Data", false), Some(PathBuf::from("srv/node")), "it holds all that is on it");
        for path in ["/Volumes/Data/srv/node/x", "/System/Volumes/Preboot/srv/node/x", "/System/Volumes/Database/srv/node/x", "/work/System/Volumes/Data/srv/node/x", "/srv/node2/x"] {
            assert_eq!(below(path, "/srv/node", true), None, "{path}");
        }
    }

    /// Where nothing is there to look at (a disk away), names are all there is
    /// to go by: in any case, and with the letters a drive folds, only where
    /// drives do. On Linux `THREADS` beside `threads` is another folder.
    #[test]
    fn names_are_one_in_any_case_only_where_drives_fold_it() {
        for path in ["/away/THREADS/thr/X", "/Away/threads/thr/X", "/away/thread\u{17f}/thr/X"] {
            assert_eq!(below(path, "/away/threads", true), Some(PathBuf::from("thr/X")), "{path}: the rest as it is named");
            assert_eq!(below(path, "/away/threads", false), None, "{path}");
        }
        assert_eq!(below("/away/threads/thr", "/away/threads", false), Some(PathBuf::from("thr")));
        assert_eq!(below("/away/THREADS2/thr", "/away/threads", true), None);
        let place = Whereabouts::of(Path::new("/pill-no-such-disk/THREADS/thr"));
        assert_eq!(place.below(Path::new("/pill-no-such-disk/threads")).is_some(), cfg!(target_os = "macos"));
        assert_eq!(Whereabouts::of(Path::new("/pill-no-such-disk/THREADS")).holds(Path::new("/pill-no-such-disk/threads/thr")), cfg!(target_os = "macos"));
    }

    /// A file named by its number is never read, whatever it is; a folder that
    /// is only named alike is.
    #[test]
    fn a_file_named_by_its_number_is_never_read() {
        for path in ["/.vol", "/.vol/16777220/12345", "/.VOL/1/2", "/System/Volumes/Data/.vol/1/2", "/system/volumes/data/.Vol/1/2"] {
            assert!(by_number(Path::new(path)) && denied(Path::new(path)) && Whereabouts::of(Path::new(path)).denied(), "{path}");
        }
        // By a `..` on the way there, or past one.
        for path in ["/../.vol/1/2", "/tmp/../.vol/1/2", "/tmp/./a/../../.VOL/1", "/System/Volumes/Data/../.vol/1/2", "/System/Volumes/Data/../../../.vol/1/2", "/System/Volumes/Data/srv/../.vol/1/2", "/x/../system/volumes/data/.vol/1", "/.vol/1/2/../../work/x", "/.vol/1/../../work/x", "/.vol/.."] {
            assert!(by_number(Path::new(path)) && denied(Path::new(path)), "{path}");
        }
        for path in ["/srv/x/../.vol/1/2", "/.volume/../srv/x", "/System/.vol/1", "/srv/System/Volumes/Data/.vol/1", "x/../.vol/1", "/../srv/x"] {
            assert!(!by_number(Path::new(path)), "{path}");
        }
        for path in ["/srv/vol/.vol-notes", "/srv/.vol/1/2", "/.volume/1", "/System/Volumes/Data/srv/work/file.txt", "/System/Volumes/Data"] {
            assert!(!by_number(Path::new(path)) && !denied(Path::new(path)), "{path}");
        }
    }

    /// What is never read is not by a Mac's second name either.
    #[test]
    fn what_is_never_read_is_not_by_the_data_volume() {
        assert!(denied(Path::new("/System/Volumes/Data/var/lib/pill-hub/record.db")) && holds_denied(Path::new("/System/Volumes/Data/var/lib")));
        // The system's password files too, whether or not they are there.
        for path in ["/System/Volumes/Data/private/etc/shadow", "/system/volumes/data/private/etc/sudoers.d/ana", "/System/Volumes/Data/private/etc/master.passwd"] {
            assert!(denied(Path::new(path)), "{path}");
        }
        assert!(!denied(Path::new("/System/Volumes/Data/private/etc/hosts")));
        assert!(!denied(Path::new("/System/Volumes/Data/var/lib/pill-hubs/a.txt")) && !holds_denied(Path::new("/System/Volumes/Data/var/lib/pill-hubs")));
    }

    /// Told what is mounted or not, a read says the same of any path: what is
    /// open, what is Pill's or another thread's, by a link and a hard link too,
    /// the user's keys, and what is not there.
    #[test]
    fn a_read_beside_a_place_is_held_as_one_that_looks_for_itself() {
        const OWN: &str = "thr_01JD0000000000000000000001";
        const OTHER: &str = "thr_01JD0000000000000000000002";
        let dir = std::env::temp_dir().join(format!("pill-read-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let data = dir.join("data");
        let (own, other, record) = (data.join("threads").join(OWN), data.join("threads").join(OTHER), data.join("node.sqlite3"));
        let work = dir.join("work");
        for path in [own.join("ok.txt"), own.join(".pill-overlays/codex/auth.json"), other.join("sealed.txt"), record.clone(), data.join("homes/token.txt"), work.join("plain.txt"), work.join(".env"), work.join(".ssh/id_ed25519")] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "body").unwrap();
        }
        std::os::unix::fs::symlink(other.join("sealed.txt"), work.join("link")).unwrap();
        std::os::unix::fs::symlink(&other, work.join("folder")).unwrap();
        std::fs::hard_link(&record, work.join("hard")).unwrap();
        let shown = |path: &Path| path.to_string_lossy().into_owned();
        let walls = Walls::of_roots(&data, &[], &[OWN.to_owned()]);
        let (mut open, mut shut) = (0, 0);
        for path in [own.join("ok.txt"), own.join(".pill-overlays/codex/auth.json"), other.join("sealed.txt"), other.join("gone.txt"), record, data.join("homes/token.txt"), work.join("plain.txt"), work.join(".env"), work.join(".ssh/id_ed25519"), work.join("link"), work.join("folder/sealed.txt"), work.join("hard"), work.join("gone"), work.clone()] {
            for walls in [None, Some(&walls)] {
                let order = ReadFile { id: "r".into(), path: shown(&path), within: vec![shown(&work)], ..ReadFile::default() };
                let threads = data.join("threads");
                for (alone, beside) in [
                    (read_in_walled(&order, Some(&own), Some(&threads), walls), read_in_walled_beside(&order, Some(&own), Some(&threads), walls, &Whereabouts::of(&data))),
                    (read_unrestricted_walled(&order, walls), read_unrestricted_walled_beside(&order, walls, &Whereabouts::of(&data))),
                ] {
                    assert_eq!((&alone.text, &alone.error), (&beside.text, &beside.error), "{}, walls: {}", path.display(), walls.is_some());
                    if alone.error.is_none() { open += 1 } else { shut += 1 }
                }
            }
        }
        assert!(open > 4 && shut > 20, "or this proves nothing: {open} open, {shut} shut");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link is never followed for what is said of it; one the folder it is
    /// held to is named by, is.
    #[test]
    fn a_place_that_is_a_link_is_not_where_it_leads() {
        let dir = std::env::temp_dir().join(format!("pill-whereabouts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("kept/in")).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let (kept, link) = (dir.join("kept"), dir.join("link"));
        std::os::unix::fs::symlink(&kept, &link).unwrap();
        let place = Whereabouts::of(&link);
        assert!(place.below(&kept).is_none() && !place.holds(&kept) && !place.holds(&kept.join("in")));
        assert_eq!(Whereabouts::of(&kept.join("in/new")).below(&link), Some(PathBuf::from("in/new")));
        assert!(Whereabouts::of(&kept).holds(&kept.join("in")) && Whereabouts::of(&kept).holds(&kept) && !Whereabouts::of(&kept.join("in")).holds(&kept));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where a path lies on its disk, by the mounts a system names: through a
    /// bind mount of any folder, the last of two on one spot, and never one
    /// another hides.
    #[cfg(target_os = "linux")]
    #[test]
    fn mounts_say_where_a_path_lies() {
        let mounts = Mounts::read(
            b"1 1 0:1 / / rw - rootfs rootfs rw\n\
              30 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw\n\
              31 30 8:2 / /disk rw - ext4 /dev/sdb1 rw\n\
              32 30 8:2 /node/threads/other /mnt/a\\040b rw master:1 - ext4 /dev/sdb1 rw\n\
              33 30 8:3 / /mnt/two rw - ext4 /dev/sdc1 rw\n\
              34 33 8:2 /free /mnt/two rw - ext4 /dev/sdb1 rw\n\
              35 30 8:4 / /hid/below rw - ext4 /dev/sdd1 rw\n\
              36 30 8:5 / /hid rw - ext4 /dev/sde1 rw\n\
              37 30 0:50 / /net rw - nfs4 none rw\n\
              not a mount\n",
        );
        let lies = |path: &str| mounts.lies(Path::new(path)).map(|(disk, at)| format!("{disk} {}", at.components().collect::<PathBuf>().display()));
        for (path, at) in [
            ("/", "8:1 /"),
            ("/srv/x", "8:1 /srv/x"),
            ("/disk/node/threads/other/new", "8:2 /node/threads/other/new"),
            ("/mnt/a b/new", "8:2 /node/threads/other/new"),
            ("/mnt/two/x", "8:2 /free/x"),
            ("/hid/below/x", "8:5 /below/x"),
        ] {
            assert_eq!(lies(path).as_deref(), Some(at), "{path}");
        }
        for (path, others) in [
            ("/disk/node/threads/other/new", vec![("/mnt/a b", "/mnt/a b/new")]),
            ("/mnt/a b", vec![("/disk", "/disk/node/threads/other")]),
            ("/mnt/two/x", vec![("/disk", "/disk/free/x")]),
            ("/disk/node/threads/otherwise", vec![]),
            ("/srv/x", vec![]),
            ("/net/x", vec![]),
        ] {
            assert_eq!(mounts.others(Path::new(path)), others.into_iter().map(|(on, other)| (PathBuf::from(on), PathBuf::from(other))).collect::<Vec<_>>(), "{path}");
        }
        // And the last folder of each disk passed on the way: none of one
        // mounted over whole.
        let way = |path: &str| mounts.way(Path::new(path)).into_iter().map(|(above, (disk, at))| format!("{} {disk} {}", above.display(), at.display())).collect::<Vec<_>>();
        assert_eq!(way("/disk/a/x"), ["/disk/a/x 8:2 /a/x", "/ 8:1 /"]);
        assert_eq!(way("/mnt/a b/new"), ["/mnt/a b/new 8:2 /node/threads/other/new", "/mnt 8:1 /mnt"]);
        assert_eq!(way("/mnt/two/x"), ["/mnt/two/x 8:2 /free/x", "/mnt 8:1 /mnt"]);
        assert_eq!(way("/net/x"), ["/ 8:1 /"], "its own is not known");
        let mut seen: Vec<String> = mounts.seen().iter().flat_map(|(disk, seen)| seen.iter().map(move |(on, root)| format!("{} {disk} {}", on.display(), root.display()))).collect();
        seen.sort();
        assert_eq!(seen, ["/ 8:1 /", "/disk 8:2 /", "/hid 8:5 /", "/mnt/a b 8:2 /node/threads/other", "/mnt/two 8:2 /free"]);
        assert_eq!(unescaped(b"/a\\040b\\134c"), PathBuf::from("/a b\\c"));
        assert_eq!(unescaped(b"/a\\+12b\\9"), PathBuf::from("/a\\+12b\\9"), "no digits of one");
        assert_eq!(lies("/net/x"), None, "a server that is not named may be any");
        assert_eq!(Mounts::read(b"").lies(Path::new("/srv")), None);
        assert!(Mounts::now().lies(Path::new("/proc/self")).is_some(), "this system's own are read");
    }

    /// The place `path`, where `mountinfo` says what is mounted.
    /// (A layer it names is there, and no link, though it is not on this one.)
    #[cfg(target_os = "linux")]
    fn place(mountinfo: &str, path: &str) -> Whereabouts {
        let there = |path: &Path| canonical(path).or_else(|_| Ok(without_dots(path)));
        at(Mounts::read(mountinfo.as_bytes()), there, path)
    }

    /// The place `path`, by `mounts`, whose layers are found by `resolve`.
    #[cfg(target_os = "linux")]
    fn at(mut mounts: Mounts, resolve: impl Fn(&Path) -> std::io::Result<PathBuf>, path: &str) -> Whereabouts {
        let (layers, answer) = mounts.layers_looked_for(resolve);
        assert_eq!(answer, Answer::Told);
        mounts.layers = Arc::new(layers).into();
        Whereabouts::seen(Path::new(path), Rc::new(Beside { mounts, ..Beside::default() }))
    }

    /// The layers there are of the overlay at `/` that `mountinfo` names, all of
    /// them and those that are for certain, where only `there` is, and no link.
    #[cfg(target_os = "linux")]
    fn layers_where(mountinfo: &str, there: &[&str]) -> [Vec<String>; 2] {
        let resolve = |path: &Path| if there.iter().any(|there| Path::new(there) == path) { Ok(path.to_path_buf()) } else { Err(std::io::ErrorKind::NotFound.into()) };
        let (layers, answer) = Mounts::read(mountinfo.as_bytes()).layers_looked_for(resolve);
        assert_eq!(answer, Answer::Told);
        [&layers.all, &layers.sure].map(|links| {
            let mut named: Vec<String> = links.of["0:40"].iter().map(|(disk, at)| format!("{disk} {}", at.display())).collect();
            named.sort();
            named
        })
    }

    #[cfg(target_os = "linux")]
    fn sorted(paths: Vec<PathBuf>) -> Vec<String> {
        let mut paths: Vec<String> = paths.iter().map(|path| path.display().to_string()).collect();
        paths.sort();
        paths
    }

    /// A disk mounted in one that is mounted elsewhere too is found there only
    /// when it is mounted there with it, its disk known or not.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_disk_is_mounted_where_the_one_it_is_in_is_only_with_it() {
        let there = |path: &str, more: &str| {
            let mounts = format!(
                "30 1 8:1 / / rw - ext4 /dev/a rw\n\
                 31 30 8:2 / /work rw - ext4 /dev/b rw\n\
                 32 30 8:3 / /third rw - ext4 /dev/c rw\n\
                 33 32 8:4 / /third/in/w rw - ext4 /dev/d rw\n\
                 34 32 0:50 / /third/net rw - nfs4 none rw\n\
                 {more}"
            );
            place(&mounts, path)
        };
        let on = |path: &str, more: &str, past: Option<&str>| {
            let mut on: Vec<String> = there(path, more).mounted_at(past.map(Path::new)).iter().map(|on| on.display().to_string()).collect();
            on.sort();
            on
        };
        let none: [&str; 0] = [];
        // `/` alone, then with all on it.
        let (alone, whole) = ("40 30 8:1 / /data/homes/x rw - ext4 /dev/a rw\n", "40 30 8:1 / /data/homes/x rw - ext4 /dev/a rw\n41 40 8:2 / /data/homes/x/work rw - ext4 /dev/b rw\n");
        // (And that is the whole machine: it says nothing of whose `/work` is.)
        assert_eq!(on("/work/file", alone, None), none);
        assert_eq!(on("/work/file", whole, None), none);
        // A thread's folder that is a disk, with what is mounted in it or not.
        let (alone, whole) = ("50 30 8:3 / /threads/x rw - ext4 /dev/c rw\n", "50 30 8:3 / /threads/x rw - ext4 /dev/c rw\n51 50 8:4 / /threads/x/in/w rw - ext4 /dev/d rw\n52 50 0:50 / /threads/x/net rw - nfs4 none rw\n");
        for path in ["/third/in/w/file", "/third/net/file"] {
            assert_eq!(on(path, alone, None), none, "{path}");
            assert!(on(path, whole, None).contains(&"/threads/x".to_owned()), "{path}");
        }
        assert_eq!(on("/third/file", alone, None), ["/threads/x"]);
        // Past a folder, only by what is mounted below it.
        assert!(!on("/third/in/w/file", whole, Some("/third")).contains(&"/threads/x".to_owned()), "its own way there");
        assert!(on("/third/in/w/file", whole, Some("/")).contains(&"/threads/x".to_owned()));
    }

    /// The layers an overlay names, however its kernel writes them: one path or
    /// many, a `:` or a `,` in one, and each of its own.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_overlay_names_its_layers() {
        for (options, layers) in [
            ("rw,lowerdir=/mnt/lower,upperdir=/mnt/rw/upper,workdir=/mnt/rw/work", vec!["/mnt/lower", "/mnt/rw/upper"]),
            ("rw,lowerdir=/l1:/l2:/l3::/data,upperdir=/up", vec!["/l1", "/l2", "/l3", "/data", "/up"]),
            ("rw,lowerdir+=/a:b,lowerdir+=/c,datadir+=/d,upperdir=/up:1", vec!["/a:b", "/c", "/d", "/up:1"]),
            // Octal digits: a space, a tab, a line's end, a `,`, a `:`.
            ("ro,lowerdir=/a\\040b:/c\\011d:/e\\012f:/g\\054h:/i\\072j", vec!["/a b", "/c\td", "/e\nf", "/g,h", "/i:j"]),
            // As it was given: a `\` before one, itself octal digits or not. (And
            // as another kernel writes a folder so named.)
            ("rw,lowerdir=/a\\134:b:/c\\134\\134d,upperdir=/e\\134\\054f", vec!["/a:b", "/a\\:b", "/c\\d", "/c\\\\d", "/a\\", "/e,f", "/e\\,f"]),
            // A folder whose own name ends in a `\`, before the next.
            ("rw,lowerdir=/a\\134:/b,upperdir=/up\\134,workdir=/w", vec!["/a:/b", "/a\\:/b", "/a\\", "/b", "/up\\"]),
            ("rw,lowerdir=/a\\:b:/c,upperdir=/e\\,f\\\\g,xino=off", vec!["/a:b", "/a\\:b", "/c", "/e,f\\g", "/e\\,f\\\\g"]),
            // None that is named from a folder no longer known, nor what is no layer.
            ("rw,lowerdir=l/ABC:l/DEF,upperdir=up,workdir=/work,index=off", vec![]),
            ("rw", vec![]),
            ("", vec![]),
        ] {
            assert_eq!(layers_named(options.as_bytes()), layers.into_iter().map(PathBuf::from).collect::<Vec<_>>(), "{options}");
        }
    }

    /// A cloud sandbox: `/` an overlay, the disk of its `upperdir` mounted, and
    /// that folder and one of the overlay's own bound elsewhere.
    #[cfg(target_os = "linux")]
    const SANDBOX: &str = "26 30 254:16 / /mnt/rw rw - ext4 /dev/vdb rw\n\
         30 1 0:23 / / rw - overlay overlay rw,lowerdir=/mnt/lower:/mnt/base,upperdir=/mnt/rw/upper,workdir=/mnt/rw/work\n\
         31 30 254:32 /base /mnt/base ro - ext4 /dev/vdc ro\n\
         34 30 254:16 /docker /var/lib/docker rw - ext4 /dev/vdb rw\n\
         35 30 254:16 /upper /mnt/up rw - ext4 /dev/vdb rw\n\
         36 30 0:23 /srv/data /mnt/data rw - overlay overlay rw,lowerdir=/mnt/lower:/mnt/base,upperdir=/mnt/rw/upper,workdir=/mnt/rw/work\n";

    /// What is in an overlay's layer is in the overlay, there yet or not, by any
    /// name of either, and the other way round.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_in_an_overlays_layer_is_in_the_overlay() {
        let below = |path: &str, root: &str| place(SANDBOX, path).below(Path::new(root));
        for base in ["/mnt/rw/upper", "/mnt/up", "/mnt/base", ""] {
            for name in ["srv/data/threads/new", "srv/data", "mnt/data/new"] {
                let path = format!("{base}/{name}");
                // (`/mnt/data` in a layer is what the mount on it hides.)
                let rest = name.strip_prefix("srv/data").map(|rest| rest.trim_start_matches('/')).or(base.is_empty().then_some("new"));
                for root in ["/srv/data", "/mnt/data"] {
                    assert_eq!(below(&path, root), rest.map(PathBuf::from), "{path} in {root}");
                }
            }
            // A layer is in the overlay by no other folder of it, nor is what
            // lies beside the layer on its disk.
            assert_eq!(below(&format!("{base}/work/a"), "/srv/data"), None);
        }
        assert_eq!(below("/mnt/rw/upper2/srv/data/x", "/srv/data"), None);
        assert_eq!(below("/var/lib/docker/srv/data/x", "/srv/data"), None);
        assert_eq!(below("/srv/data/x", "/mnt/rw/upper/srv"), Some(PathBuf::from("data/x")), "and the overlay's in its layer");
        assert_eq!(below("/mnt/lower/srv/data/x", "/srv/data"), None, "a layer that is not to be reached is any folder");
        // One layer is not another.
        assert_eq!(below("/mnt/base/srv/x", "/mnt/rw/upper/srv"), None);
        assert_eq!(below("/mnt/rw/upper/srv/x", "/mnt/base/srv"), None);
        // Each folder that holds it, by a layer too.
        for (holder, holds) in [("/mnt/rw", true), ("/mnt/rw/upper", true), ("/mnt/rw/upper/srv", true), ("/mnt/up/srv/data", true), ("/mnt/base", true), ("/mnt/rw/upper/work", false), ("/mnt/rw/docker", false), ("/work", false)] {
            assert_eq!(place(SANDBOX, holder).holds(Path::new("/srv/data")), holds, "{holder}");
        }
        for path in ["/mnt/rw/upper/etc/shadow", "/mnt/up/etc/shadow", "/mnt/base/etc/shadow"] {
            assert!(place(SANDBOX, path).denied(), "{path}");
        }
        for path in ["/mnt/rw", "/mnt/rw/upper", "/mnt/rw/upper/etc", "/mnt/up"] {
            assert!(place(SANDBOX, path).holds_denied(), "{path}");
        }
        for path in ["/mnt/rw/upper/etc/hosts", "/mnt/rw/upper/work/file", "/mnt/rw/docker", "/work/file"] {
            assert!(!place(SANDBOX, path).denied() && !place(SANDBOX, path).holds_denied(), "{path}");
        }
        assert_eq!(place(SANDBOX, "/mnt/rw/upper/etc/new").every_below(Path::new("/etc"), None), [PathBuf::from("new")]);
        // Where the folder of a layer is mounted, by the overlay too.
        assert_eq!(sorted(place(SANDBOX, "/mnt/rw/upper/srv").mounts_of()), ["/mnt/data"]);
        assert_eq!(place(SANDBOX, "/mnt/data/x").other_names().collect::<Vec<_>>(), [Path::new("/srv/data/x")]);
    }

    /// In a container, a layer is named by a path of the host's: here it leads
    /// into the container's own `/`, and says nothing.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_layer_that_is_named_in_another_place_is_none() {
        const CONTAINER: &str = "30 1 0:40 / / rw - overlay overlay rw,lowerdir=/var/lib/docker/overlay2/l/A:/var/lib/docker/overlay2/l/B,upperdir=/var/lib/docker/overlay2/c/diff,workdir=/var/lib/docker/overlay2/c/work\n\
             31 30 8:1 /home/ana/work /work rw - ext4 /dev/sda1 rw\n";
        let mounts = Mounts::read(CONTAINER.as_bytes());
        assert!(mounts.layers().all.on.is_empty() && mounts.layers().all.of.values().all(Vec::is_empty));
        for path in ["/var/lib/docker/overlay2/c/diff/etc/shadow", "/work/a"] {
            assert!(!place(CONTAINER, path).denied(), "{path}");
            assert_eq!(mounts.others(Path::new(path)), [], "{path}");
        }
    }

    /// An overlay made of another is followed through both, and one said to be
    /// made of itself is no way round for ever. A project's folder an overlay is
    /// made over is not the folder that takes the changes.
    #[cfg(target_os = "linux")]
    #[test]
    fn overlays_are_followed_each_through_the_next() {
        const STACKED: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n\
             31 30 8:2 / /disk rw - ext4 /dev/b rw\n\
             32 30 0:40 / /one rw - overlay overlay rw,lowerdir=/disk/low,upperdir=/disk/up,workdir=/disk/w\n\
             33 30 0:41 / /two rw - overlay overlay rw,lowerdir=/one/in:/work/repo,upperdir=/srv/state/up,workdir=/srv/state/w\n\
             34 30 0:42 / /x rw - overlay overlay rw,lowerdir=/y\n\
             35 30 0:43 / /y rw - overlay overlay rw,lowerdir=/x\n";
        let below = |path: &str, root: &str| place(STACKED, path).below(Path::new(root));
        for (path, root, rest) in [
            ("/disk/up/in/a", "/two", Some("a")),
            ("/two/a", "/disk/low/in", Some("a")),
            ("/two/a", "/disk/up", Some("in/a")),
            ("/two/a", "/srv/state", Some("up/a")),
            ("/srv/state/up/a", "/two", Some("a")),
            ("/work/repo/a", "/two", Some("a")),
            ("/work/repo/a", "/srv/state", None),
            ("/one/in/a", "/srv/state", None),
            ("/x/a", "/y", Some("a")),
            ("/x/a", "/srv", None),
        ] {
            assert_eq!(below(path, root), rest.map(PathBuf::from), "{path} in {root}");
        }
    }

    /// The whole machine mounted somewhere, or a folder in one of its own, says
    /// nothing of whose what is on it is; nor does what was mounted in it. A
    /// folder mounted there alone does.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_whole_machine_mounted_somewhere_says_nothing_of_whose_it_is() {
        const PLAIN: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n\
             31 30 8:2 / /space rw - ext4 /dev/b rw\n";
        let on = |more: &str, path: &str| sorted(place(&format!("{PLAIN}{more}"), path).mounted_at(None));
        let none: [&str; 0] = [];
        let whole = "40 30 8:1 / /srv/node/homes/x rw - ext4 /dev/a rw\n41 40 8:2 / /srv/node/homes/x/space rw - ext4 /dev/b rw\n";
        for path in ["/work/a", "/space/a", "/srv/other"] {
            assert_eq!(on(whole, path), none, "{path}");
        }
        assert_eq!(on("40 30 8:1 /srv /srv/node/homes/x rw - ext4 /dev/a rw\n", "/srv/work/a"), none);
        // By the disk of one that is mounted elsewhere too.
        assert_eq!(on("39 30 8:3 / /far rw - ext4 /dev/c rw\n40 39 8:3 /pill /far/pill/homes/x rw - ext4 /dev/c rw\n", "/far/pill/work"), none);
        assert_eq!(on("40 30 8:1 /vault /srv/node/kept rw - ext4 /dev/a rw\n", "/vault/a"), ["/srv/node/kept"]);
        assert_eq!(on("40 30 8:2 / /srv/node/kept rw - ext4 /dev/b rw\n", "/space/a"), ["/srv/node/kept"]);
        // One mounted in the whole machine there alone is there for itself.
        assert_eq!(on(&format!("{whole}42 40 8:1 /vault /srv/node/homes/x/mnt rw - ext4 /dev/a rw\n"), "/vault/a"), ["/srv/node/homes/x/mnt"]);
        // Where `/` is an overlay, by its layer's disk too.
        let on = |more: &str, path: &str| sorted(place(&format!("{SANDBOX}{more}"), path).mounted_at(None));
        for more in ["40 30 0:23 / /pill/x rw - overlay overlay rw\n", "40 30 254:16 /upper /pill/x rw - ext4 /dev/vdb rw\n", "40 30 0:60 / /pill/x rw - overlay overlay rw,lowerdir=/,upperdir=/var/lib/docker/up,workdir=/var/lib/docker/w\n"] {
            for path in ["/work/a", "/mnt/rw/upper/work/a"] {
                assert!(!on(more, path).contains(&"/pill/x".to_owned()), "{more}: {path}");
            }
        }
        for more in ["40 30 0:23 /vault /pill/x rw - overlay overlay rw\n", "40 30 254:16 /upper/vault /pill/x rw - ext4 /dev/vdb rw\n"] {
            for path in ["/vault/a", "/mnt/rw/upper/vault/a", "/mnt/up/vault/a"] {
                assert!(on(more, path).contains(&"/pill/x".to_owned()), "{more}: {path}");
            }
        }
        // The folder an overlay takes changes in is where it is mounted, though
        // it is made over the whole machine.
        assert!(on("40 30 0:60 / /pill/x rw - overlay overlay rw,lowerdir=/,upperdir=/var/lib/docker/up,workdir=/var/lib/docker/w\n", "/var/lib/docker/up/a").contains(&"/pill/x".to_owned()));
    }

    /// What an overlay's changes are kept on is where that is mounted, by the
    /// overlay too, though it is made over all else there is; and so is another
    /// overlay of the same layer.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_mounted_is_judged_by_what_of_it_is_there() {
        for lower in ["/", "/data"] {
            let mounts = format!(
                "30 1 8:1 / / rw - ext4 /dev/a rw\n\
                 31 30 8:2 / /vol rw - ext4 /dev/b rw\n\
                 32 30 8:2 / /data/kept rw - ext4 /dev/b rw\n\
                 33 30 0:60 / /ov rw - overlay overlay rw,lowerdir={lower},upperdir=/vol/nested/up,workdir=/vol/w\n\
                 34 30 0:61 / /data/sibling rw - overlay overlay rw,lowerdir=/vol/nested/up,upperdir=/rw/u,workdir=/rw/w\n\
                 35 30 0:62 / /data/homes rw - overlay overlay rw,lowerdir={lower},upperdir=/srv/parent/up,workdir=/srv/w\n"
            );
            let on = |path: &str| sorted(place(&mounts, path).mounted_at(None));
            for path in ["/ov/x", "/ov/kept/x", "/vol/nested/up/x"] {
                assert!(["/data/kept", "/data/sibling"].iter().all(|there| on(path).contains(&(*there).to_owned())), "{lower}: {path}: {:?}", on(path));
            }
            assert!(on("/srv/parent/up/x").contains(&"/data/homes".to_owned()));
            assert!(!on("/data/a").contains(&"/data/homes".to_owned()), "{lower}: what it is made over");
            // And moved with what holds the layer.
            for path in ["/srv/parent", "/srv/parent/up"] {
                assert_eq!(sorted(place(&mounts, path).mounts_of()), ["/data/homes"], "{lower}: {path}");
            }
            assert_eq!(sorted(place(&mounts, "/vol/nested").mounts_of()), ["/data/sibling", "/ov"], "{lower}");
        }
    }

    /// The disk a machine is kept on, mounted whole, is that machine there, for
    /// what is in it: where `/` is a folder of it, or a layer on it is what `/`
    /// is made of. What lies beside that layer is only there.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_disk_a_machine_is_kept_on_is_the_machine() {
        const SUBVOLUMES: &str = "30 1 0:30 /@ / rw - btrfs /dev/a rw\n\
             31 30 8:9 / /srv rw - ext4 /dev/b rw\n\
             40 31 0:30 / /srv/node/homes/x rw - btrfs /dev/a rw\n";
        assert_eq!(sorted(place(SUBVOLUMES, "/work/a").mounted_at(None)), Vec::<String>::new());
        let on = |path: &str| sorted(place(&format!("{SANDBOX}40 30 254:16 / /pill/x rw - ext4 /dev/vdb rw\n"), path).mounted_at(None));
        for path in ["/work/a", "/mnt/rw/upper/work/a", "/mnt/up/work/a"] {
            assert!(!on(path).contains(&"/pill/x".to_owned()), "{path}");
        }
        for path in ["/mnt/rw/docker/a", "/var/lib/docker/a", "/mnt/rw/a"] {
            assert!(on(path).contains(&"/pill/x".to_owned()), "{path}");
        }
    }

    /// A layer that cannot be looked at is where its name says, read as a path.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_layer_that_is_not_there_is_read_by_its_name() {
        const MOUNTS: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n\
             31 30 8:2 / /vol rw - ext4 /dev/b rw\n\
             32 30 0:60 / /ov rw - overlay overlay rw,lowerdir=/no-such-folder/../vol/./low,upperdir=/vol/up/../../vol/up2\n";
        for path in ["/vol/low/a", "/vol/up2/a"] {
            assert_eq!(place(MOUNTS, path).below(Path::new("/ov")), Some(PathBuf::from("a")), "{path}");
        }
    }

    /// Where a layer is, links followed, is looked for once while the mounts are
    /// the same: it is the folder it was as the overlay was made. On another
    /// machine's disk it is never looked for.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_layer_is_looked_for_once() {
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-files-layer-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for name in ["first", "then"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        let link = dir.join("link");
        std::os::unix::fs::symlink(dir.join("first"), &link).unwrap();
        let text = format!("30 1 8:1 / / rw - ext4 /dev/a rw\n32 30 0:60 / /ov rw - overlay overlay rw,lowerdir={}\n", link.display());
        let layer = |mounts: &Mounts| mounts.layers().all.of["0:60"].iter().map(|(_, at)| at.clone()).collect::<Vec<_>>();
        let first = Mounts::read(text.as_bytes());
        assert_eq!(layer(&first), [dir.join("first")]);
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(dir.join("then"), &link).unwrap();
        let mut again = Mounts::read(text.as_bytes());
        again.known = first.known.clone();
        assert_eq!(layer(&again), [dir.join("first")]);
        assert_eq!(layer(&Mounts::read(text.as_bytes())), [dir.join("then")]);
        let far = format!("{text}33 30 0:70 / {} rw - nfs4 server:/a rw\n", dir.display());
        assert_eq!(layer(&Mounts::read(far.as_bytes())), [PathBuf::from("/a/link")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Nor is a layer that is not there looked for again while the mounts are the
    /// same: a container is told tens of them by the host's paths.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_layer_that_is_not_there_is_looked_for_once() {
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-files-layer-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("then")).unwrap();
        let gone = dir.join("gone");
        let mounts = Mounts::read(b"30 1 8:1 / / rw - ext4 /dev/a rw\n");
        assert_eq!(mounts.found(&gone, canonical), ((gone.clone(), false), Answer::Told));
        std::os::unix::fs::symlink(dir.join("then"), &gone).unwrap();
        assert_eq!(mounts.found(&gone, canonical), ((gone.clone(), false), Answer::Told));
        assert_eq!(Mounts::read(b"30 1 8:1 / / rw - ext4 /dev/a rw\n").found(&gone, canonical), ((dir.join("then"), true), Answer::Told));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A look for a layer that failed for now, not for the layer not being
    /// there, is made again: neither where it is nor the overlays' layers are
    /// kept until each look was answered.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_look_for_a_layer_that_failed_is_made_again() {
        use std::io::ErrorKind;
        const MOUNTS: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n\
             31 30 8:2 / /vol rw - ext4 /dev/b rw\n\
             32 30 0:60 / /ov rw - overlay overlay rw,lowerdir=/link,upperdir=/vol/up\n";
        let mounts = Mounts::read(MOUNTS.as_bytes());
        let looks = std::cell::Cell::new(0);
        let said = |said: Result<&'static str, ErrorKind>| {
            let looks = &looks;
            move |path: &Path| {
                looks.set(looks.get() + 1);
                if path == Path::new("/link") { said.map(PathBuf::from).map_err(std::io::Error::from) } else { Ok(path.to_path_buf()) }
            }
        };
        for (failed, answer) in [(ErrorKind::PermissionDenied, Answer::Denied), (ErrorKind::TimedOut, Answer::Failed), (ErrorKind::Other, Answer::Failed)] {
            let before = looks.get();
            assert_eq!(mounts.found(Path::new("/link"), said(Err(failed))), ((PathBuf::from("/link"), true), answer), "{failed:?}");
            assert_eq!(mounts.layers_looked_for(said(Err(failed))).1, answer, "{failed:?}");
            assert!(looks.get() >= before + 2, "{failed:?}: looked for each time");
        }
        let (layers, answer) = mounts.layers_looked_for(said(Ok("/vol/low")));
        assert!(answer == Answer::Told && layers.all.on["8:2"].contains_key(Path::new("/low")), "found once it answers");
        let before = looks.get();
        assert_eq!(mounts.found(Path::new("/link"), said(Err(ErrorKind::Other))), ((PathBuf::from("/vol/low"), true), Answer::Told));
        assert_eq!(looks.get(), before, "and kept then");

        let gone = Mounts::read(MOUNTS.as_bytes());
        assert_eq!(gone.found(Path::new("/link"), said(Err(ErrorKind::NotFound))), ((PathBuf::from("/link"), false), Answer::Told));
        assert_eq!(gone.found(Path::new("/link"), said(Ok("/vol/low"))), ((PathBuf::from("/link"), false), Answer::Told), "not there: kept");
    }

    /// Layers that are not for this user to look at are gone by for a moment, by
    /// every order that finds the same mounts, and held as what they may be; then
    /// they are looked for again. Not so where any look failed for now.
    #[cfg(target_os = "linux")]
    #[test]
    fn layers_that_may_not_be_looked_at_are_looked_for_again_after_a_moment() {
        use std::io::ErrorKind;
        const MOUNTS: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n\
             32 30 0:60 / /ov rw - overlay overlay rw,lowerdir=/kept/low,upperdir=/kept/up\n";
        let looks = std::cell::Cell::new(0);
        let said = |low: Option<ErrorKind>, up: Option<ErrorKind>| {
            let looks = &looks;
            move |path: &Path| {
                looks.set(looks.get() + 1);
                let failed = if path.ends_with("low") { low } else { up };
                failed.map_or_else(|| Ok(path.to_path_buf()), |failed| Err(failed.into()))
            }
        };
        let denied = Some(ErrorKind::PermissionDenied);
        let first = Mounts::read(MOUNTS.as_bytes());
        // Another order, that finds the same mounts.
        let order = || Mounts { known: first.known.clone(), ..Mounts::default() };
        let layers = order().layers_kept(said(denied, denied));
        assert!(["/kept/low", "/kept/up"].iter().all(|layer| layers.all.on["8:1"].contains_key(Path::new(layer))), "held by their names");
        let before = looks.get();
        assert!(before > 0);
        assert!(Arc::ptr_eq(&layers, &order().layers_kept(said(denied, denied))));
        assert_eq!(looks.get(), before, "gone by");
        let past = || {
            let mut kept = first.known.denied.lock().unwrap();
            let (at, _) = kept.as_mut().unwrap();
            *at = at.checked_sub(DENIED_KEPT).unwrap();
        };
        past();
        assert!(Arc::ptr_eq(&layers, &order().layers_kept(said(denied, denied))), "the very ones, where they are alike");
        assert!(looks.get() > before, "though looked for again");
        past();
        // One that failed for now is not kept, whatever the other said.
        let failed = order().layers_kept(said(denied, Some(ErrorKind::TimedOut)));
        assert!(looks.get() > before && !Arc::ptr_eq(&layers, &failed));
        let before = looks.get();
        let again = order().layers_kept(said(None, denied));
        assert!(looks.get() > before && !Arc::ptr_eq(&failed, &again));
        past();
        let told = order().layers_kept(said(None, None));
        assert!(!Arc::ptr_eq(&again, &told) && Arc::ptr_eq(&told, &order().layers_kept(said(denied, denied))), "kept once each is answered");
    }

    /// So too a layer named by way of the overlay itself, on a disk that is
    /// mounted there: one not for this user to look at is taken for there, for a
    /// moment.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_layer_in_the_overlay_that_may_not_be_looked_at_is_looked_for_again() {
        use std::io::ErrorKind;
        const MOUNTS: &str = "30 1 0:40 / / rw - overlay overlay rw,lowerdir=/low,upperdir=/vol/up\n\
             31 30 8:2 / /vol rw - ext4 /dev/b rw\n";
        let said = |up: Option<ErrorKind>| move |path: &Path| up.filter(|_| path == Path::new("/vol/up")).map_or_else(|| Ok(path.to_path_buf()), |failed| Err(failed.into()));
        for (up, there, answer) in [(None, true, Answer::Told), (Some(ErrorKind::NotFound), false, Answer::Told), (Some(ErrorKind::PermissionDenied), true, Answer::Denied), (Some(ErrorKind::TimedOut), true, Answer::Failed)] {
            let mounts = Mounts::read(MOUNTS.as_bytes());
            let (given, was) = mounts.given(Path::new("/vol/up"), &"0:40".to_owned(), said(up));
            assert_eq!((!given.gone, was), (there, answer), "{up:?}");
            assert_eq!(mounts.layers_looked_for(said(up)).1, answer, "{up:?}");
            mounts.layers_kept(said(up));
            assert_eq!((mounts.known.layers.get().is_some(), mounts.known.denied.lock().unwrap().is_some()), (answer == Answer::Told, answer == Answer::Denied), "{up:?}");
        }
    }

    /// What is asked of many places at once is what is said of each: by the
    /// mounts of one folder, of what is in it, and of a disk mounted in it, in
    /// the whole machine mounted again and in an overlay made of it too.
    #[cfg(target_os = "linux")]
    #[test]
    fn many_places_asked_of_at_once_are_told_of_as_each_is() {
        use std::collections::BTreeSet;
        let mut text = "30 1 8:1 / / rw - ext4 /dev/a rw\n31 30 8:2 / /hub/keys/lent rw - ext4 /dev/b rw\n32 30 0:60 / /ov rw - overlay overlay rw,lowerdir=/hub/keys/one,upperdir=/up\n40 30 8:1 / /host rw - ext4 /dev/a rw\n".to_owned();
        for n in 0..20 {
            let from = ["/hub/keys", "/hub/keys/one", "/hub", "/other"][n % 4];
            for (up, top) in [(30, ""), (40, "/host")] {
                text += &format!("{} {up} 8:1 {from} {top}/at/{n} rw - ext4 /dev/a rw\n", 100 + 2 * n + usize::from(up == 40));
            }
        }
        text += "200 100 8:2 /sub /at/0/deep rw - ext4 /dev/b rw\n";
        let here = place(&text, "/");
        let mounted: Vec<PathBuf> = here.look.mounts.known.on.keys().cloned().collect();
        let more = ["/hub/keys", "/hub", "/hub/keys/one/a", "/ov/a", "/at/0/deep/x", "/hub/keys/lent/sub", "/none"].map(PathBuf::from);
        let all: Vec<PathBuf> = mounted.into_iter().chain(more).collect();
        assert!(all.len() > 45, "{}", all.len());
        // (All of them, then each few: what one says, another may too.)
        for places in std::iter::once(all.as_slice()).chain(all.chunks(3)) {
            let each = |of: &dyn Fn(&Whereabouts) -> Vec<PathBuf>| places.iter().flat_map(|path| of(&here.beside(path))).collect::<BTreeSet<_>>();
            let paths: Vec<&Path> = places.iter().map(PathBuf::as_path).collect();
            let names = each(&|at| at.all_names().chain([at.path()]).map(Path::to_path_buf).collect());
            assert_eq!(here.names_of_each(places.to_vec()), names, "{places:?}");
            assert_eq!(here.mounts_inside_each(paths.iter().copied()).into_iter().collect::<BTreeSet<_>>(), each(&Whereabouts::mounts_inside), "{places:?}");
            assert_eq!(here.mounts_of_each(&paths).into_iter().collect::<BTreeSet<_>>(), each(&Whereabouts::mounts_of), "{places:?}");
        }
        assert!(here.names_of_each([PathBuf::from("/at/0")]).contains(Path::new("/host/at/4")), "of the same folder");
    }

    /// What is mounted over a folder that is mounted elsewhere is found by where
    /// it lies, whichever disk it is of: in that folder, on it (and in what is
    /// mounted there), and on one it is in; not beside it.
    #[cfg(target_os = "linux")]
    #[test]
    fn mounts_are_found_by_where_they_lie() {
        let text = "30 1 8:1 / / rw - ext4 /dev/a rw\n31 30 8:1 /top/y /hub/keys rw - ext4 /dev/a rw\n32 30 8:1 /top /at rw - ext4 /dev/a rw\n\
                    33 30 8:1 /x /top/y rw - ext4 /dev/a rw\n34 32 8:2 /sub /at/y/in rw - ext4 /dev/b rw\n35 32 0:9 none /at/y/odd rw - odd odd rw\n\
                    36 30 8:1 /top /again rw - ext4 /dev/a rw\n37 36 8:1 /x /again rw - ext4 /dev/a rw\n38 30 8:1 /top /held/top rw - ext4 /dev/a rw\n\
                    39 30 8:1 /x /top/beside rw - ext4 /dev/a rw\n40 33 8:1 /x /top/y/more rw - ext4 /dev/a rw\n41 30 8:1 / /all rw - ext4 /dev/a rw\n\
                    42 41 8:1 /x /all/top rw - ext4 /dev/a rw\n";
        let here = place(text, "/");
        let sorted = |folders: &[&str]| {
            let mut all = here.mounts_lying_in_each(&folders.iter().map(Path::new).collect::<Vec<_>>());
            all.sort();
            all
        };
        assert_eq!(sorted(&["/hub/keys"]), ["/all/top/y", "/at/y/in", "/at/y/odd", "/top/y", "/top/y/more"].map(PathBuf::from));
        assert_eq!(sorted(&["/none"]), Vec::<PathBuf>::new());
    }

    /// Overlays' layers are looked for once for all the orders that find the
    /// same mounts, and never where another machine may not answer.
    #[cfg(target_os = "linux")]
    #[test]
    fn overlays_layers_are_kept_with_what_the_mounts_say() {
        let first = Mounts::read(b"30 1 8:1 / / rw - ext4 /dev/a rw\n32 30 0:60 / /ov rw - overlay overlay rw,lowerdir=/no-such-low,upperdir=/no-such-up\n");
        let layers = first.layers();
        let again = Mounts { known: first.known.clone(), ..Mounts::default() };
        assert!(Arc::ptr_eq(layers, again.layers()));
        let far = |kind: &str| Mounts::read(format!("30 1 8:1 / / rw - {kind} x rw\n").as_bytes()).known.on[Path::new("/")][0].far;
        for kind in ["nfs4", "cifs", "fuse.sshfs", "fuse.rclone", "fuse.s3fs", "fuse.gcsfuse", "fuse.goofys", "fuse.davfs", "fuse.curlftpfs", "fuse.glusterfs", "fuse.gvfsd-fuse", "fuse.mount-s3", "fuse.s3ql", "glusterfs", "davfs"] {
            assert!(far(kind), "{kind}");
        }
        for kind in ["ext4", "btrfs", "tmpfs", "overlay", "virtiofs", "9p", "fuse", "fuse.overlayfs", "fuseblk"] {
            assert!(!far(kind), "{kind}");
        }
        let asked = |kind: &str| {
            let looks = std::cell::Cell::new(0);
            Mounts::read(format!("30 1 8:1 / / rw - ext4 /dev/a rw\n31 30 0:70 / /far rw - {kind} x rw\n32 30 0:60 / /ov rw - overlay overlay rw,lowerdir=/far/low\n").as_bytes()).layers_looked_for(|path| {
                looks.set(looks.get() + 1);
                Ok(path.to_path_buf())
            });
            looks.get()
        };
        assert_eq!((asked("fuse.sshfs"), asked("virtiofs")), (0, 1));
    }

    /// An overlay made `/` by a `pivot_root` names its layers as they were
    /// before: they are found where the first `/` was moved to, only on a disk
    /// that is mounted there. A folder of a layer's name that anyone could make,
    /// or a program's mount in one, is no layer, and makes nothing wide.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_layer_is_found_where_the_first_top_was_moved_to() {
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-files-pivot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let old = dir.join("rom");
        let (disk, plain) = (old.join("overlay"), dir.join("shm"));
        for folder in [disk.join("upper"), old.join("lower"), plain.join("overlay/upper"), dir.join("other/overlay/upper")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let (old, shm, other) = (old.display(), plain.display(), dir.join("other").display().to_string());
        let machine = format!(
            "30 1 0:40 / / rw - overlay overlay rw,lowerdir=/lower,upperdir=/overlay/upper,workdir=/overlay/work\n\
             31 30 0:2 / {old} rw - rootfs rootfs rw\n\
             33 30 0:50 / {shm} rw - tmpfs tmpfs rw\n\
             34 30 8:9 / {other} rw - ext4 /dev/c rw\n"
        );
        let layers = |more: &str| {
            let mut layers = Mounts::read(format!("{machine}{more}").as_bytes()).layers().all.of["0:40"].clone();
            layers.sort();
            layers
        };
        let held = format!("32 31 8:1 / {}  rw - ext4 /dev/a rw\n", disk.display()).replace("  ", " ");
        // (`/lower`, a folder of the first `/`'s own disk, once the other told where that is.)
        let found = [("0:2".to_owned(), PathBuf::from("/lower")), ("8:1".to_owned(), PathBuf::from("/upper"))];
        assert_eq!(layers(&held), found);
        assert_eq!(Mounts::read(format!("{machine}{held}").as_bytes()).layers().sure.of["0:40"], [], "none for certain");
        let layer = disk.join("upper/etc/shadow");
        assert!(place(&format!("{machine}{held}"), &layer.display().to_string()).denied());
        assert_eq!(place(&format!("{machine}{held}"), "/etc/shadow").all_names().collect::<Vec<_>>(), [Path::new(&format!("{old}/lower/etc/shadow")), layer.as_path()]);
        // No disk there: only folders of that name.
        assert_eq!(layers(""), []);
        let mounts = Mounts::read(machine.as_bytes());
        assert!(!mounts.spans(&("0:50".to_owned(), PathBuf::from("/")), Path::new("/srv/x")), "a folder of that name in a disk makes it no machine");
        for (kind, more) in [
            ("a program's, which anyone may mount", format!("35 33 0:71 / {shm}/overlay rw - fuse.mine mine rw,user_id=1000\n")),
            ("in a program's", format!("35 30 0:72 / {shm} rw - fuse.mine mine rw\n36 35 0:73 / {shm}/overlay rw - tmpfs tmpfs rw\n")),
            ("the overlay itself, bound", format!("35 33 0:40 /overlay {shm}/overlay rw - overlay overlay rw,lowerdir=/lower,upperdir=/overlay/upper\n")),
            ("another machine's", format!("35 33 0:74 / {shm}/overlay rw - nfs4 server:/a rw\n")),
            ("a program's, in a disk that is there", format!("{held}35 32 0:75 / {}/upper rw - fuse.mine mine rw,user_id=1000\n", disk.display())),
        ] {
            assert_eq!(layers(&more), [], "{kind}");
        }
        // Where two could be it, each is: one that anyone made hides none.
        let both = [found[0].clone(), found[1].clone(), ("8:10".to_owned(), PathBuf::from("/upper"))];
        assert_eq!(layers(&format!("{held}35 34 8:10 / {other}/overlay rw - ext4 /dev/d rw\n")), both);
        // Where the two are one, mounted twice, it is that one.
        assert_eq!(layers(&format!("{held}35 34 0:2 / {other} rw - rootfs rootfs rw\n36 35 8:1 / {other}/overlay rw - ext4 /dev/a rw\n")), found);
        // Nor by a link of a layer's name, to the top of the disk or elsewhere on it.
        std::fs::create_dir_all(disk.join("else")).unwrap();
        for to in [".", "else"] {
            std::fs::remove_dir_all(disk.join("upper")).or_else(|_| std::fs::remove_file(disk.join("upper"))).unwrap();
            std::os::unix::fs::symlink(to, disk.join("upper")).unwrap();
            assert_eq!(layers(&held), [], "a link to {to}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where the first `/` was moved to a folder that is a layer's name too, or
    /// was a layer itself, each layer is what its name led to before.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_layer_named_as_the_folder_the_first_top_was_moved_to_is_not_that() {
        const MOVED: &str = "31 30 0:2 / /rom rw - tmpfs tmpfs rw\n33 31 8:2 / /rom/rom rw - squashfs /dev/b rw\n";
        let layers = |named: &str, more: &str| {
            let upper = if more.contains("/rom/overlay ") { ["/rom/overlay/upper", "/rom/overlay/root"] } else { ["/overlay/upper", "/overlay/root"] };
            layers_where(&format!("30 1 0:40 / / rw - overlay overlay rw,{named}\n{MOVED}{more}"), &[&["/", "/rom", "/rom/rom"], &upper[..]].concat())
        };
        let disk = "32 31 8:1 / /rom/overlay rw - ext4 /dev/a rw\n";
        // The first `/` may be one, but is not for certain: it is held as one, and
        // is not the machine.
        let none = Vec::<String>::new();
        assert_eq!(layers("lowerdir=/rom,upperdir=/overlay/upper", disk), [vec!["0:2 /".to_owned(), "8:1 /upper".into(), "8:2 /".into()], none.clone()]);
        assert_eq!(layers("lowerdir=/,upperdir=/overlay/root", disk), [vec!["0:2 /".to_owned(), "8:1 /root".into()], none.clone()]);
        assert_eq!(layers("lowerdir=/rom", disk), [vec!["0:2 /".to_owned(), "8:2 /".into()], none]);
        // With the other layer's disk moved out of there since: that one is at its
        // own name.
        let out = layers("lowerdir=/rom,upperdir=/overlay/upper", "32 30 8:1 / /overlay rw - ext4 /dev/a rw\n");
        assert_eq!(out, [vec!["0:2 /".to_owned(), "8:1 /upper".into(), "8:2 /".into()], vec!["8:1 /upper".to_owned()]]);
    }

    /// A layer whose name leads into a disk mounted there since the overlay was
    /// made (a new `/run`) is not there: it is where the first `/` was moved to.
    /// One that is at its name still is that one.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_layer_is_not_what_was_mounted_at_its_name_since() {
        const MOVED: &str = "31 30 0:2 / /oldroot rw - tmpfs tmpfs rw\n32 31 8:1 / /oldroot/overlay rw - ext4 /dev/a rw\n33 31 0:24 / /oldroot/run rw - tmpfs tmpfs rw\n34 30 0:25 / /run rw - tmpfs tmpfs rw\n";
        const THERE: [&str; 4] = ["/oldroot/run/rootfs", "/oldroot/overlay/upper", "/oldroot/run/overlay/upper", "/run/other"];
        let layers = |named: &str, there: &[&str]| layers_where(&format!("30 1 0:40 / / rw - overlay overlay rw,{named}\n{MOVED}"), there);
        let none = Vec::<String>::new();
        assert_eq!(layers("lowerdir=/run/rootfs,upperdir=/overlay/upper", &THERE), [vec!["0:24 /rootfs".to_owned(), "8:1 /upper".into()], none.clone()]);
        assert_eq!(layers("lowerdir=/run/rootfs,upperdir=/run/overlay/upper", &THERE), [vec!["0:24 /overlay/upper".to_owned(), "0:24 /rootfs".into()], none]);
        let kept = layers("lowerdir=/run/other,upperdir=/overlay/upper", &THERE);
        assert_eq!(kept, [vec!["0:25 /other".to_owned(), "8:1 /upper".into()], vec!["0:25 /other".to_owned()]]);
        // Made there by anyone, it is held as one beside the one that is.
        let made = layers("lowerdir=/run/rootfs,upperdir=/overlay/upper", &[&THERE[..], &["/run/rootfs"]].concat());
        assert_eq!(made, [vec!["0:24 /rootfs".to_owned(), "0:25 /rootfs".into(), "8:1 /upper".into()], vec![]]);
        // As where each of them was.
        let made = layers("lowerdir=/run/rootfs,upperdir=/run/overlay/upper", &[&THERE[..], &["/run/rootfs", "/run/overlay/upper"]].concat());
        assert_eq!(made, [vec!["0:24 /overlay/upper".to_owned(), "0:24 /rootfs".into(), "0:25 /overlay/upper".into(), "0:25 /rootfs".into()], vec![]]);
        // Nor is a whole disk mounted since at the very name of one the machine.
        let made = layers("lowerdir=/run,upperdir=/overlay/upper", &[&THERE[..], &["/run", "/oldroot/run"]].concat());
        assert_eq!(made, [vec!["0:24 /".to_owned(), "0:25 /".into(), "8:1 /upper".into()], vec![]]);
    }

    /// A folder that anyone may make in a disk, where another is mounted in it as
    /// a layer's was, is one more place that is held; it hides no layer, and does
    /// not make that disk the machine.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_made_as_a_layer_opens_nothing() {
        const WORK: &str = "40 30 8:5 / /work rw - ext4 /dev/w rw\n41 40 8:6 / /work/overlay rw - ext4 /dev/v rw\n";
        let moved = "31 30 0:2 / /oldroot rw - tmpfs tmpfs rw\n32 31 8:1 / /oldroot/overlay rw - ext4 /dev/a rw\n33 31 8:2 / /oldroot/rom rw - squashfs /dev/b rw\n";
        let machine = format!("30 1 0:40 / / rw - overlay overlay rw,lowerdir=/rom,upperdir=/overlay/upper\n{moved}{WORK}");
        let there = ["/oldroot/rom", "/oldroot/overlay/upper"];
        assert_eq!(layers_where(&machine, &there)[0], ["8:1 /upper", "8:2 /"]);
        let made = layers_where(&machine, &[&there[..], &["/work/overlay/upper"]].concat());
        assert_eq!(made, [vec!["8:1 /upper".to_owned(), "8:2 /".into(), "8:6 /upper".into()], vec![]]);

        let machine = format!("30 1 0:40 / / rw - overlay overlay rw,lowerdir=/,upperdir=/overlay/root\n{WORK}42 30 8:5 / /srv/node/homes/w rw - ext4 /dev/w rw\n");
        let there = |path: &Path| if ["/work", "/work/overlay/root"].iter().any(|there| Path::new(there) == path) { Ok(path.to_path_buf()) } else { Err(std::io::ErrorKind::NotFound.into()) };
        let mounted = at(Mounts::read(machine.as_bytes()), there, "/work/token").mounted_at(None);
        assert!(mounted.contains(&PathBuf::from("/srv/node/homes/w")), "{mounted:?}");
    }

    /// A layer whose name leads into the overlay itself is none, whatever is made
    /// there: a folder, or a link to another disk, which would make all of that
    /// the machine. A host's own overlays are found by the links it names.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_link_in_an_overlay_is_no_way_to_a_layer_of_it() {
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-files-layer-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("vol/inside")).unwrap();
        let (layer, vol) = (dir.join("layer"), dir.join("vol"));
        let line = |on: &str| format!("lowerdir=/no-such,upperdir={}\n31 {on} 8:2 / {} rw - ext4 /dev/b rw\n", layer.display(), vol.display());
        let container = format!("30 1 0:40 / / rw - overlay overlay rw,{}", line("30"));
        let host = format!("30 1 8:1 / / rw - ext4 /dev/a rw\n40 30 0:40 / /ov rw - overlay overlay rw,{}", line("30"));
        for to in ["vol", "vol/inside"] {
            let _ = std::fs::remove_file(&layer);
            std::os::unix::fs::symlink(dir.join(to), &layer).unwrap();
            let mounts = Mounts::read(container.as_bytes());
            assert_eq!(mounts.layers().all.of["0:40"], [], "{to}");
            assert!(!mounts.spans(&("8:2".to_owned(), PathBuf::from("/")), Path::new("/srv/x")), "{to}");
            let at = Path::new("/").join(Path::new(to).strip_prefix("vol").unwrap());
            let mounts = Mounts::read(host.as_bytes());
            assert!(mounts.layers().all.of["0:40"].contains(&("8:2".to_owned(), at.clone())), "{to}");
            // Which may be a link of anyone's all the same, in a container given an
            // overlay of its host's.
            assert!(!mounts.spans(&("8:2".to_owned(), at), Path::new("/ov/x")), "{to}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A host's layer that is not there is held by its name, but lets nothing
    /// through: what is mounted at that name here is no part of its machine.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_hosts_layer_that_is_not_there_is_none_for_certain() {
        const MOUNTS: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n31 30 8:2 / /vol rw - ext4 /dev/b rw\n32 30 0:40 / /ov rw - overlay overlay rw,upperdir=/vol/up\n";
        let up = vec!["8:2 /up".to_owned()];
        assert_eq!(layers_where(MOUNTS, &["/vol/up"]), [up.clone(), up.clone()]);
        assert_eq!(layers_where(MOUNTS, &[]), [up, vec![]]);
    }

    /// A thread's own folder in a layer of the overlay it is on is found by the
    /// whole of that layer, for certain a layer or not, but by nothing above where
    /// its disk is mounted. What is mounted from the overlay in a folder that
    /// anyone may have made a layer of is not lifted out of it.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_own_folder_in_a_layer_is_found_by_that_layer() {
        const OWN: &str = "/srv/node/threads/x";
        const MOVED: &str = "30 1 0:40 / / rw - overlay overlay rw,lowerdir=/rom,upperdir=/overlay/upper\n31 30 0:2 / /oldroot rw - tmpfs tmpfs rw\n32 31 8:1 / /oldroot/overlay rw - ext4 /dev/a rw\n33 31 8:2 / /oldroot/rom rw - squashfs /dev/b rw\n";
        let there = ["/oldroot/rom", "/oldroot/overlay/upper", "/work/overlay/upper"];
        let found = |mounts: &str, path: &str| {
            let resolve = |path: &Path| if there.iter().any(|there| Path::new(there) == path) { Ok(path.to_path_buf()) } else { Err(std::io::ErrorKind::NotFound.into()) };
            at(Mounts::read(mounts.as_bytes()), resolve, OWN).found_with(Path::new(path), Path::new(OWN)).display().to_string()
        };
        assert_eq!(found(MOVED, &format!("/oldroot/overlay/upper{OWN}")), "/oldroot/overlay/upper");
        assert_eq!(found(MOVED, &format!("/oldroot/rom{OWN}")), "/oldroot/rom");
        // A layer of another's making, and `threads` mounted in it.
        let made = format!("{MOVED}40 30 8:5 / /work rw - ext4 /dev/w rw\n41 40 8:6 / /work/overlay rw - ext4 /dev/v rw\n42 41 0:40 /srv/node/threads /work/overlay/upper/srv/node/threads rw - overlay overlay rw,lowerdir=/rom,upperdir=/overlay/upper\n");
        assert_eq!(found(&made, &format!("/work/overlay/upper{OWN}")), "/work/overlay/upper/srv/node/threads");
        // A folder of that layer mounted by itself is found by no more than that.
        let part = format!("{MOVED}40 30 8:1 /upper/srv/node /home/ana/.aws/node rw - ext4 /dev/a rw\n");
        assert_eq!(found(&part, "/home/ana/.aws/node/threads/x"), "/home/ana/.aws/node");
        // And the other way round: an overlay made over the folder that holds it.
        let over = "30 1 8:1 / / rw - ext4 /dev/a rw\n31 30 0:60 / /ov rw - overlay overlay rw,lowerdir=/link,upperdir=/rw/up\n";
        let to = |path: &Path| Ok(if path == Path::new("/link") { PathBuf::from("/srv") } else { path.to_path_buf() });
        let here = at(Mounts::read(over.as_bytes()), to, OWN);
        assert_eq!(here.found_with(Path::new("/ov/node/threads/x"), Path::new(OWN)), Path::new("/ov"));
    }

    /// What is mounted in a thread's folder is its project, but not at a
    /// secret's name there, nor in its harnesses' homes, however it goes on.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_threads_project_is_none_in_what_is_secret_in_its_folder() {
        const ONE: &str = "/srv/node/threads/thr_01JD0000000000000000000001";
        let another = "threads/thr_01JD0000000000000000000002/work";
        for (rest, is) in [("proj", true), ("proj/deep", true), (another, true), (".aws", false), ("proj/.aws", false), (".pill-overlays/x", false)] {
            assert_eq!(in_a_threads_folder(&Path::new(ONE).join(rest)), is, "{rest}");
        }
        for rest in [".aws", "proj/.ssh", ".pill-overlays"] {
            assert!(!in_a_threads_folder(&Path::new(ONE).join(rest).join(another)), "{rest}");
        }
        assert!(!in_a_threads_folder(Path::new(ONE)));
    }

    /// Where what is mounted cannot be read, or is read as nothing, or a layer
    /// cannot be looked for with too many files open, every place is taken for
    /// one that is held.
    #[cfg(target_os = "linux")]
    #[test]
    fn nothing_is_let_through_where_what_is_mounted_is_not_known() {
        let at = |mounts: Mounts| Whereabouts::seen(Path::new("/srv/plain"), Rc::new(Beside { mounts, ..Beside::default() }));
        for text in [Err(std::io::Error::from_raw_os_error(libc::EMFILE)), Ok(Vec::new())] {
            let at = at(Mounts::of_text(text));
            assert!(at.looked("asked").unwrap_err().starts_with("asked: "));
            assert!(at.denied() && at.holds_denied() && at.keeps_denied() && at.leaves_for_denied(Path::new("/srv")));
            assert!(at.look.shut(Path::new("/srv/plain"), None) && at.look.shut(Path::new("/srv/plain"), Some(Path::new("/srv"))));
        }
        let spent = Mounts::read(b"30 1 8:1 / / rw - ext4 /dev/a rw\n");
        assert!(at(Mounts { known: spent.known.clone(), ..Mounts::default() }).looked("asked").is_ok());
        spent.spent.set(super::spent(&std::io::Error::from_raw_os_error(libc::EMFILE)));
        assert!(!spent.once(Path::new("/srv/plain")));
        assert!(at(spent).looked("asked").is_err());
        assert_eq!(super::spent(&std::io::Error::from_raw_os_error(libc::EACCES)), None, "said of the layer alone");
        assert!(at(Mounts::now()).looked("asked").is_ok());
    }

    /// A read told what is mounted goes by that, and looks nothing up of its own:
    /// where that is not known, it is refused though it could be looked up now.
    /// One held to walls before is not gone by again, as it may keep those.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_read_beside_a_place_goes_by_what_was_looked_up_for_it() {
        let dir = std::env::temp_dir().join(format!("pill-read-beside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data")).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        std::fs::write(dir.join("a.txt"), "plain").unwrap();
        let shown = |path: &Path| path.to_string_lossy().into_owned();
        let order = ReadFile { id: "r".into(), path: shown(&dir.join("a.txt")), within: vec![shown(&dir)], ..ReadFile::default() };
        let walls = Walls::of_roots(&dir.join("data"), &[], &[]);

        let known = Whereabouts::of(&dir);
        assert!(Rc::ptr_eq(&known.look, &known.look_for_a_read()) && Rc::ptr_eq(&known.look, &known.beside(&dir.join("a.txt")).look));
        let unread = Whereabouts::seen(&dir, Rc::new(Beside { mounts: Mounts::of_text(Err(std::io::Error::from_raw_os_error(libc::EMFILE))), ..Beside::default() }));
        let refused = unread.looked(&order.path).unwrap_err();
        for walls in [None, Some(&walls)] {
            assert_eq!(read_in_walled_beside(&order, None, None, walls, &known).text.as_deref(), Some("plain"));
            assert_eq!(read_in_walled_beside(&order, None, None, walls, &unread).error.as_ref(), Some(&refused));
            assert_eq!(read_unrestricted_walled_beside(&order, walls, &known).text.as_deref(), Some("plain"));
            // (With no walls it is held to nothing a mount could lead past.)
            assert_eq!(read_unrestricted_walled_beside(&order, walls, &unread).error.as_ref(), walls.map(|_| &refused));
        }

        let held = Whereabouts::of(&dir);
        assert!(held.look.walled.set(Held::of(&held.look.mounts, std::iter::empty())).is_ok());
        assert!(!Rc::ptr_eq(&held.look, &held.look_for_a_read()) && held.look_for_a_read().walled.get().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where no disk on the way to a place is mounted twice, nor is an overlay's,
    /// nothing more is looked at: said of the names in one folder at once, but of
    /// one something is mounted on by itself.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_place_found_by_one_path_alone_is_known_for_one() {
        const TOP: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n31 30 8:2 / /home rw - ext4 /dev/b rw\n";
        let mounts = |more: &str| Mounts::read(format!("{TOP}{more}").as_bytes());
        let all = |mounts: &Mounts, paths: &[&str]| paths.iter().map(|path| mounts.once(Path::new(path))).collect::<Vec<_>>();
        assert_eq!(all(&mounts(""), &["/srv/a", "/home/a", "/"]), [true; 3]);
        // A file of a disk mounted elsewhere, as a container's `/etc/hosts` is:
        // it alone, and where it is from.
        let hosts = mounts("32 30 8:1 /srv/hosts /etc/hosts rw - ext4 /dev/a rw\n");
        assert_eq!(all(&hosts, &["/etc/hosts", "/etc/passwd", "/srv/hosts", "/srv/a", "/srv/hosts", "/srv", "/a", "/"]), [false, true, false, true, false, true, true, true]);
        // Two folders of a disk, neither in the other; and one in the other.
        let apart = mounts("32 30 8:3 /a /a rw - ext4 /dev/c rw\n33 30 8:3 /ab /b rw - ext4 /dev/c rw\n");
        assert_eq!(all(&apart, &["/a/x", "/b/x", "/srv/x"]), [true; 3]);
        let held = mounts("32 30 8:3 /a /a rw - ext4 /dev/c rw\n33 30 8:3 /a/b /b rw - ext4 /dev/c rw\n34 32 8:4 / /a/disk rw - ext4 /dev/d rw\n");
        assert_eq!(all(&held, &["/a/x", "/b/x", "/srv/x"]), [true, false, true]);
        // In a disk of its own, by the one it is in; asked in any order.
        assert_eq!(all(&held, &["/srv/x", "/a/disk/x", "/a/disk", "/srv/y", "/a", "/b", "/srv"]), [true, true, true, true, true, false, true]);
        assert_eq!(all(&held, &["/a/b", "/a/b/x", "/a/bc", "/b/x"]), [false, false, true, false]);
        // An overlay's layers, where they can be reached.
        let layered = mounts("32 30 0:60 / /ov rw - overlay overlay rw,upperdir=/home/no-such-up\n");
        assert_eq!(all(&layered, &["/ov/x", "/home/x", "/home/no-such-up", "/home/no-such-up/x", "/srv/x"]), [false, true, false, false, true]);
        assert_eq!(all(&mounts("32 30 0:60 / /ov rw - overlay overlay rw,lowerdir=/ov/none,upperdir=/ov/none2\n"), &["/ov/x", "/srv/x"]), [true; 2]);
        // What says so says there is no other path.
        for mounts in [&apart, &held, &layered, &hosts] {
            for path in ["/a/x", "/a/b", "/a/b/x", "/srv/hosts", "/etc/hosts", "/b/x", "/a/disk/x", "/srv/x", "/home/no-such-up/x", "/home/x", "/ov/x"].map(Path::new) {
                assert!(!mounts.once(path) || mounts.others(path).is_empty(), "{}", path.display());
            }
        }
    }

    /// What lies in a folder that is kept is so while another mount hides it, by
    /// what `mountinfo` says of each there is; and what was mounted in it, but for
    /// the whole machine, a folder that holds the one it is mounted in, and a disk
    /// with a layer of it. Nothing else is, and a `mountinfo` that goes round in a
    /// ring is no way round for ever.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_mounted_over_is_kept_as_what_lies_there() {
        const DISK: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n";
        let folders = [PathBuf::from("/pill-none/hub/keys")];
        let kept = KeptFolders { folders: &folders, named: |name| name == "keys", record: "record.db" };
        let is = |more: &str, path: &str| {
            let place = place(&format!("{DISK}{more}"), path);
            let is = place.covered_in(&kept);
            let named = place.names_covered_in(&kept);
            assert!(!is || named.iter().any(|name| Path::new(path).starts_with(name)), "{path}: {named:?}");
            is
        };
        const OVER: &str = "50 30 8:1 /work /pill-none/hub rw - ext4 /dev/a rw\n";
        // Its own folder, or a part of it, mounted elsewhere before, and over it.
        const PARTS: &str = "31 30 8:1 /pill-none/hub/keys/p/a /at rw - ext4 /dev/a rw\n32 30 8:1 /pill-none/hub/keys/p /pill-none/hub rw - ext4 /dev/a rw\n";
        for (path, held) in [("/at/b/k", true), ("/pill-none/hub/id", true), ("/work/x", false), ("/pill-none/hubs/keys/x", false), ("/atlas/x", false)] {
            assert_eq!(is(PARTS, path), held, "{path}");
        }
        assert!(is(&format!("31 30 8:1 /pill-none/hub/keys /at rw - ext4 /dev/a rw\n{OVER}"), "/at/p/k"));
        // What is mounted over all of it there is not in it, and in it there is.
        for (on, held) in [("/at", false), ("/at/b", true)] {
            assert_eq!(is(&format!("31 30 8:1 /pill-none/hub/keys/p/a /at rw - ext4 /dev/a rw\n32 31 8:1 /work {on} rw - ext4 /dev/a rw\n"), "/work/x"), held, "{on}");
        }
        assert!(!is(&format!("31 30 8:1 /else/keys /at rw - ext4 /dev/a rw\n{OVER}"), "/at/p/k"), "no hub's");
        // A disk mounted in it, and one in that: kept, where else they are too.
        let disks = format!("31 30 8:2 / /disk rw - ext4 /dev/b rw\n32 30 8:2 /v /pill-none/hub/keys/v rw - ext4 /dev/b rw\n33 32 8:3 / /pill-none/hub/keys/v/w rw - ext4 /dev/c rw\n34 30 8:3 / /third rw - ext4 /dev/c rw\n{OVER}");
        for (path, held) in [("/disk/v/k", true), ("/third/k", true), ("/disk/other", false), ("/work/x", false), ("/pill-none/hub/x", false)] {
            assert_eq!(is(&disks, path), held, "{path}");
        }
        // One over the whole machine, or a folder that holds the keys', at the very
        // same path: in the folder all the same.
        for hidden in ["/", "/pill-none"] {
            let stacked = format!("31 30 8:1 {hidden} /pill-none/hub/keys/p3 rw - ext4 /dev/a rw\n32 31 8:2 / /pill-none/hub/keys/p3 rw - ext4 /dev/b rw\n35 32 8:3 / /pill-none/hub/keys/p3/w rw - ext4 /dev/c rw\n33 30 8:2 / /at rw - ext4 /dev/b rw\n36 30 8:3 / /third rw - ext4 /dev/c rw\n{OVER}");
            for (path, held) in [("/at/k", true), ("/third/k", true), ("/work/x", false), ("/pill-none/other", false)] {
                assert_eq!(is(&stacked, path), held, "{path}: {hidden}");
            }
        }
        // One mounted in those, on the folder itself or in it: in the folder too, and
        // what is mounted in that one. Two of them do not speak for each other.
        for (hidden, on) in [("/pill-none/hub", ""), ("/", ""), ("/", "/p3"), ("/pill-none", "/p3")] {
            let (own, inside) = (joined(Path::new(hidden), Path::new("w")), format!("/pill-none/hub/keys{on}"));
            let within = format!("31 30 8:1 {hidden} {inside} rw - ext4 /dev/a rw\n32 31 8:2 / {inside}/w rw - ext4 /dev/b rw\n33 30 8:2 / /at rw - ext4 /dev/b rw\n35 32 8:3 / {inside}/w/v rw - ext4 /dev/c rw\n36 30 8:3 / /third rw - ext4 /dev/c rw\n");
            let twice = "37 30 8:1 /pill-none/hub /pill-none/hub/keys/two rw - ext4 /dev/a rw\n38 37 8:2 / /pill-none/hub/keys/two/w rw - ext4 /dev/b rw\n";
            for more in ["", twice] {
                for (path, held) in [("/at/k", true), ("/third/k", true), ("/work/x", false), ("/pill-none/other", false)] {
                    assert_eq!(is(&format!("{within}{more}{OVER}"), path), held, "{path}: {hidden} on {inside}: {more}");
                }
            }
            // But mounted by that folder's own path too, it is there only with the
            // other (`mount --rbind`), and says no more than that one.
            let carried = format!("{within}40 30 8:2 / {} rw - ext4 /dev/b rw\n{OVER}", own.display());
            for path in ["/at/k", "/work/x"] {
                assert!(!is(&carried, path), "{path}: {hidden} on {inside}");
            }
            // What is mounted in that one is so only where it is there in the other
            // too: that very one, and in that very one. So is what is in it in turn.
            let fourth = format!("37 35 8:6 / {inside}/w/v/u rw - ext4 /dev/f rw\n38 30 8:6 / /fourth rw - ext4 /dev/f rw\n");
            let (third_too, fourth_too) = (format!("44 40 8:3 / {}/v", own.display()), format!("45 44 8:6 / {}/v/u", own.display()));
            for (more, third, last) in [
                (vec![], true, true),
                (vec![third_too.clone()], false, true),
                (vec![third_too.clone(), fourth_too.clone()], false, false),
                (vec![fourth_too.replace("45 44", "45 40")], true, true),
                (vec![third_too.clone(), fourth_too.replace("45 44", "45 40")], false, true),
                (vec![third_too.replace("44 40", "44 30"), fourth_too.clone()], true, true),
                (vec![third_too.replace("8:3 /", "8:3 /part"), fourth_too.clone()], true, true),
                (vec![third_too.replace("8:3", "8:4"), fourth_too], true, true),
            ] {
                let more: String = more.iter().map(|mount| format!("{mount} rw - ext4 /dev/c rw\n")).collect();
                for (path, held) in [("/third/k", third), ("/fourth/k", last), ("/at/k", false), ("/work/x", false)] {
                    assert_eq!(is(&format!("{carried}{fourth}{more}"), path), held, "{path}: {hidden} on {inside}: {more}");
                }
            }
            // Nor is it so by a copy of the other, with it, over a folder that is in.
            let copied = format!("{within}41 30 8:1 {hidden} /pill-none rw - ext4 /dev/a rw\n42 41 8:2 / /pill-none/w rw - ext4 /dev/b rw\n");
            for (path, held) in [("/at/k", true), ("/pill-none/w/k", true), ("/work/x", false)] {
                assert_eq!(is(&copied, path), held, "{path}: {hidden} on {inside}");
            }
            // What is at that path then is that very one, or says nothing.
            for other in [format!("40 30 8:2 /part {}", own.display()), format!("40 30 8:4 / {}", own.display())] {
                assert!(is(&format!("{within}{other} rw - ext4 /dev/b rw\n{OVER}"), "/at/k"), "{other}: {hidden} on {inside}");
            }
        }
        // So where the one it is mounted in is the whole machine once more.
        let host = format!("31 30 8:1 / /pill-none/hub/keys/p3 rw - ext4 /dev/a rw\n32 31 8:1 / /pill-none/hub/keys/p3/mnt rw - ext4 /dev/a rw\n35 32 8:3 / /pill-none/hub/keys/p3/mnt/v rw - ext4 /dev/c rw\n36 30 8:3 / /third rw - ext4 /dev/c rw\n40 30 8:1 / /mnt rw - ext4 /dev/a rw\n{OVER}");
        for (more, held) in [("", true), ("44 40 8:3 / /mnt/v rw - ext4 /dev/c rw\n", false)] {
            for (path, held) in [("/third/k", held), ("/work/x", false), ("/pill-none/other", false)] {
                assert_eq!(is(&format!("{host}{more}"), path), held, "{path}: {more}");
            }
        }
        // The whole machine, and a folder that holds it.
        let machine = format!("31 30 8:1 / /pill-none/hub/keys/host rw - ext4 /dev/a rw\n32 30 8:1 /pill-none /pill-none/hub/keys/up rw - ext4 /dev/a rw\n{OVER}");
        for path in ["/work/x", "/pill-none/other", "/pill-none/hub/x"] {
            assert!(!is(&machine, path), "{path}");
        }
        // The disk that keeps a layer of it: what is in the layer, and no more.
        let layered = "30 1 0:40 / / rw - overlay overlay rw,lowerdir=/mnt/base,upperdir=/mnt/rw/upper,workdir=/mnt/rw/work\n\
             31 30 8:5 / /mnt/rw rw - ext4 /dev/e rw\n\
             32 30 8:5 / /pill-none/hub/keys/rw rw - ext4 /dev/e rw\n\
             33 30 8:5 /upper/pill-none/hub/keys/p /at rw - ext4 /dev/e rw\n\
             34 30 0:40 /work /pill-none/hub rw - overlay overlay rw,lowerdir=/mnt/base,upperdir=/mnt/rw/upper,workdir=/mnt/rw/work\n";
        for (path, held) in [("/work/x", false), ("/etc/x", false), ("/at/k", true), ("/mnt/rw/upper/pill-none/hub/keys/p/k", true), ("/mnt/rw/upper/work/x", false), ("/mnt/rw/other/k", true), ("/mnt/rw/k", true)] {
            assert_eq!(place(layered, path).covered_in(&kept), held, "{path}");
        }
        // An overlay made over the folder a layer of it is in: of a part of the one
        // kept, and of one that holds it, a part of which is mounted after.
        let over = |on: &str, low: &str| format!("31 30 0:41 / {on} rw - overlay overlay rw,lowerdir={low},upperdir=/rw/upper,workdir=/rw/work\n");
        for (more, path, held) in [
            (over("/pill-none", "/pill-none/hub/keys/p"), "/pill-none/k", true),
            (over("/pill-none", "/pill-none/hub/keys/p"), "/rw/upper/k", false),
            (over("/pill-none", "/pill-none/hub"), "/pill-none/plain", false),
            (over("/pill-none", "/pill-none/hub") + "32 31 0:41 /keys/p /pill-none rw - overlay overlay rw,lowerdir=/pill-none/hub,upperdir=/rw/upper,workdir=/rw/work\n", "/pill-none/k", true),
            (over("/docs", "/docs/keys/p"), "/docs/k", false),
            // Of the very folder the part is mounted on, and over that.
            ("32 30 8:1 /pill-none/hub/keys/p /at rw - ext4 /dev/a rw\n".to_owned() + &over("/at", "/at").replace("31 30", "31 32"), "/at/k", true),
            ("32 30 8:1 /docs/keys/p /at rw - ext4 /dev/a rw\n".to_owned() + &over("/at", "/at").replace("31 30", "31 32"), "/at/k", false),
        ] {
            assert_eq!(is(&more, path), held, "{path}: {more}");
        }
        // A disk of keys mounted, after, on the name of a layer of the overlay that
        // holds their folder, or of one that is mounted on such a name.
        let on_layer = |more: &str| {
            format!("31 30 0:41 / /pill-none rw - overlay overlay rw,lowerdir=/low,upperdir=/rw/upper,workdir=/rw/work\n32 31 8:2 / /pill-none/hub/keys/v rw - ext4 /dev/b rw\n33 30 8:2 / /volume rw - ext4 /dev/b rw\n{more}34 31 8:1 /work /pill-none/hub rw - ext4 /dev/a rw\n")
        };
        let over_it = "36 30 0:42 / /rw/upper rw - overlay overlay rw,lowerdir=/docs,upperdir=/rw/5/upper,workdir=/rw/5/work\n35 30 8:2 / /rw/5/upper rw - ext4 /dev/b rw\n";
        for (more, on) in [("", "/volume"), ("35 30 8:2 / /low rw - ext4 /dev/b rw\n", "/low"), ("35 30 8:2 / /rw/upper rw - ext4 /dev/b rw\n", "/rw/upper"), (over_it, "/rw/5/upper")] {
            for (path, held) in [(format!("{on}/k"), true), ("/volume/k".to_owned(), true), ("/work/x".to_owned(), false), ("/docs/x".to_owned(), false)] {
                assert_eq!(is(&on_layer(more), &path), held, "{path}: {more}");
            }
        }
        // Or on a folder such a name goes through, whatever is there by that name.
        for on in ["/rw", "/rw/upper"] {
            let more = format!("35 30 8:2 / {on} rw - ext4 /dev/b rw\n");
            for (path, held) in [("/volume/k", true), ("/volume/upper/k", true), ("/rw/k", on == "/rw"), ("/rw/upper/k", true), ("/work/x", false), ("/docs/x", false)] {
                assert_eq!(is(&on_layer(&more), path), held, "{path}: {more}");
            }
        }
        // The folder of its own disk a layer is in, mounted in it: the layer says
        // nothing, and what is beside it is in the folder.
        let beside = on_layer("35 31 8:1 /rw /pill-none/hub/keys/rw rw - ext4 /dev/a rw\n");
        for (path, held) in [("/rw/upper/x", false), ("/pill-none/x", false), ("/rw/k", true), ("/rw/upper/hub/keys/p/k", true)] {
            assert_eq!(is(&beside, path), held, "{path}");
        }
        // Two overlays, one a layer of the other, the lower one's folder covered since.
        let stacked = "31 30 0:41 / /one rw - overlay overlay rw,lowerdir=/pill-none/hub/keys/p,upperdir=/rw/1/upper,workdir=/rw/1/work\n\
             32 30 0:42 / /two rw - overlay overlay rw,lowerdir=/one,upperdir=/rw/2/upper,workdir=/rw/2/work\n\
             33 30 8:1 /work /one rw - ext4 /dev/a rw\n";
        assert!(is(&format!("{stacked}{OVER}"), "/two/k") && !is(&format!("{stacked}{OVER}"), "/work/x"));
        // Overlays each mounted over the folder the others' layers are in: their
        // names lead round, and are not followed for ever.
        let round: String = (0..6).map(|n| format!("{} 30 0:{} / /rw rw - overlay overlay rw,lowerdir=/rw/{n}/low,upperdir=/rw/{n}/upper,workdir=/rw/{n}/work\n", 60 + n, 60 + n)).collect();
        for (more, path, held) in [("", "/rw/x", false), ("59 30 8:1 /pill-none/hub/keys /rw/3/low rw - ext4 /dev/a rw\n", "/rw/x", true)] {
            let began = Instant::now();
            assert_eq!(is(&format!("{more}{round}{OVER}"), path), held, "{more}");
            assert!(began.elapsed() < std::time::Duration::from_secs(5), "{:?}", began.elapsed());
        }
        let links = place(&format!("{DISK}{round}"), "/rw/x");
        let every = &links.look.mounts.layers().every;
        let places = every.made_from(&("0:60".to_owned(), PathBuf::from("/x"))).len();
        assert!((3..=200).contains(&places), "{places}");
        assert!(!is("40 41 8:6 / /ring rw - ext4 /dev/f rw\n41 40 8:6 / /ring/in rw - ext4 /dev/f rw\n", "/work/x"));
        assert!(!is("40 41 8:1 /work /ring rw - ext4 /dev/a rw\n41 40 8:1 /work /ring/in rw - ext4 /dev/a rw\n", "/work/x"));
    }

    /// A folder known by its record alone is kept while a path leads to that, and
    /// what is mounted in it only where it is by that name.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_mounted_over_beside_a_record_is_kept() {
        let dir = std::env::temp_dir().join(format!("pill-covered-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("hub/keys")).unwrap();
        std::fs::create_dir_all(dir.join("docs/keys")).unwrap();
        std::fs::write(dir.join("hub/record.db"), "").unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let at = dir.display();
        let kept = KeptFolders { folders: &[], named: |name| name == "keys", record: "record.db" };
        let is = |more: &str, path: &str| place(&format!("30 1 8:1 / / rw - ext4 /dev/a rw\n{more}"), path).covered_in(&kept);
        let over = |folder: &str| format!("31 30 8:1 {at}/{folder}/keys/p /at rw - ext4 /dev/a rw\n32 30 8:1 /vol {at}/{folder}/keys/v rw - ext4 /dev/a rw\n33 30 8:1 /work {at}/{folder}/keys rw - ext4 /dev/a rw\n");
        for path in ["/at/k", "/vol/k"] {
            assert!(is(&over("hub"), path) && !is(&over("docs"), path), "{path}");
        }
        // (Nothing tells of the record there any more.)
        assert!(!is(&format!("{}34 30 8:1 /work {at} rw - ext4 /dev/a rw\n", over("hub")), "/at/k"));
        // In another mount of it alone: read, as it is where nothing is over it.
        assert!(!is(&format!("31 30 8:1 {at}/hub/keys /at rw - ext4 /dev/a rw\n32 31 8:2 / /at/v rw - ext4 /dev/b rw\n33 30 8:2 / /vol rw - ext4 /dev/b rw\n"), "/vol/k"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where a folder that holds another is mounted, that one is found too, by
    /// the folder highest up that is the same on both ways: with a disk of its
    /// own on the way, and by an overlay's layer.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_is_found_where_one_that_holds_it_is_mounted() {
        const DISK: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n";
        let carried = |more: &str, path: &str| {
            let (here, own) = (place(&format!("{DISK}{more}"), path), Path::new("/home/pill/threads/own"));
            let all = here.carried_from(own);
            assert_eq!(here.names_past(own).count(), 0, "{path}: {more}");
            let shown = |path: &Path| path.display().to_string();
            all.iter().map(|(on, there)| [shown(on), shown(there), shown(&here.found_with(there, own))]).collect::<Vec<_>>()
        };
        let none: [[&str; 3]; 0] = [];
        for path in ["/home/pill/threads/own", "/home/pill/threads/own/a/b"] {
            assert_eq!(carried("", path), none);
            for on in ["/home/pill/integrations", "/home/.aws/keys", "/etc/cron.d", "/mnt/x"] {
                // `threads`, by itself and as an overlay's layer; the data; the home.
                let own = format!("{on}/own");
                assert_eq!(carried(&format!("31 30 8:1 /home/pill/threads {on} rw - ext4 /dev/a rw\n"), path), [[on, &own, on]]);
                let made = format!("31 30 8:2 / /home/pill/threads rw - ext4 /dev/b rw\n32 30 0:60 / {on} rw - overlay overlay rw,lowerdir=/low,upperdir=/home/pill/threads,workdir=/w\n");
                assert_eq!(carried(&made, path), [[on, &own, on]]);
            }
            for (from, on, there) in [("/home/pill", "/home/.aws/keys", "/home/.aws/keys/threads/own"), ("/home", "/etc/cron.d", "/etc/cron.d/pill/threads/own"), ("/home", "/mnt/home", "/mnt/home/pill/threads/own")] {
                assert_eq!(carried(&format!("31 30 8:1 {from} {on} rw - ext4 /dev/a rw\n"), path), [[on, there, on]]);
                // `threads` a disk of its own, mounted there with the rest.
                let threads = there.strip_suffix("/own").unwrap();
                let disk = format!("31 30 8:2 / /home/pill/threads rw - ext4 /dev/b rw\n32 30 8:1 {from} {on} rw - ext4 /dev/a rw\n33 32 8:2 / {threads} rw - ext4 /dev/b rw\n");
                assert_eq!(carried(&disk, path), [[threads, there, on]]);
                // Or alone, where nothing else of the home is.
                let alone = format!("31 30 8:2 / /home/pill/threads rw - ext4 /dev/b rw\n33 30 8:2 / {threads} rw - ext4 /dev/b rw\n");
                assert_eq!(carried(&alone, path), [[threads, there, threads]]);
            }
            // The whole machine says nothing.
            assert_eq!(carried("31 30 8:1 / /mnt/host rw - ext4 /dev/a rw\n", path), none);
        }
        // Not of a place that is in the folder by its path alone.
        let given = "31 30 8:3 / /home/pill/threads/own/given rw - ext4 /dev/c rw\n32 30 8:1 /home /mnt/home rw - ext4 /dev/a rw\n";
        assert_eq!(carried(given, "/home/pill/threads/own/given/a"), none);
    }

    /// A folder in another has the names it is mounted by itself, or with a
    /// folder below that one, not those the other has.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_place_in_a_folder_is_not_named_by_where_that_is() {
        const MOUNTS: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n\
             31 30 8:1 /home /mnt/home rw - ext4 /dev/a rw\n\
             32 30 8:1 /home/own/sub /etc/cron.d rw - ext4 /dev/a rw\n\
             33 30 8:1 /home/own/sub /far/x/sub rw - ext4 /dev/a rw\n\
             34 30 8:1 /home/own /mnt/own rw - ext4 /dev/a rw\n\
             35 30 8:1 /srv/keys/given /home/own/given rw - ext4 /dev/a rw\n\
             36 30 8:1 /srv /vault/s rw - ext4 /dev/a rw\n";
        let own = Path::new("/home/own");
        let names = |path: &str| sorted(place(MOUNTS, path).names_past(own).map(Path::to_path_buf).collect());
        assert_eq!(names("/home/own/a"), ["/mnt/own/a"]);
        assert_eq!(names("/home/own/sub/a"), ["/etc/cron.d/a", "/far/x/sub/a", "/mnt/own/sub/a"]);
        assert_eq!(sorted(place(MOUNTS, "/home/own/sub/a").mounted_at(Some(own))), ["/etc/cron.d", "/far/x/sub", "/mnt/own"]);
        // (Not its by what is mounted on the way: each name counts.)
        assert_eq!(names("/home/own/given/a"), ["/srv/keys/given/a", "/vault/s/keys/given/a"]);
    }

    /// Moved with a folder goes what is mounted from it, and from a disk mounted
    /// in it, elsewhere; not what the whole machine mounted in it is.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_holds_what_is_mounted_from_a_disk_in_it() {
        const MOUNTS: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n\
             31 30 8:2 / /srv/parent/vol rw - ext4 /dev/b rw\n\
             32 30 8:2 /sub /pill/kept rw - ext4 /dev/b rw\n\
             33 30 8:1 /srv/parent/plain /mnt/plain rw - ext4 /dev/a rw\n\
             34 30 8:1 /far /mnt/far rw - ext4 /dev/a rw\n\
             35 30 8:1 / /host/in/machine rw - ext4 /dev/a rw\n";
        let of = |path: &str| sorted(place(MOUNTS, path).mounts_of());
        assert_eq!(of("/srv/parent"), ["/mnt/plain", "/pill/kept", "/srv/parent/vol"]);
        assert_eq!(of("/srv/parent/vol/sub"), ["/pill/kept"]);
        assert_eq!(of("/srv/parent/vol/other"), Vec::<String>::new());
        assert_eq!(of("/host"), Vec::<String>::new());
    }

    /// A folder of an NFS server's is known by its server and its name there:
    /// Linux says each is mounted whole, one bound elsewhere too. Two with one
    /// device number are two; one with no name may be any.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_nfs_folder_is_known_by_its_servers_name_for_it() {
        const MOUNTS: &str = "30 1 8:1 / / rw - ext4 /dev/a rw\n\
             31 30 0:50 / /a rw - nfs4 server:/a/ rw,vers=4.2\n\
             32 30 0:50 / /b rw - nfs4 server:/b rw,vers=4.2\n\
             33 30 0:50 / /mnt/sub rw - nfs4 server:/a/sub rw,vers=4.2\n\
             34 30 0:50 /sub /mnt/old rw - nfs server:/a rw,vers=3\n\
             35 30 0:51 / /whole rw - nfs4 [fe80::1]:/ rw\n\
             36 30 0:52 / /none rw - nfs4  rw\n\
             37 30 0:52 / /none2 rw - nfs4 none rw\n\
             38 30 0:53 / /elsewhere rw - nfs4 other:/a rw\n";
        let mounts = Mounts::read(MOUNTS.as_bytes());
        let others = |path: &str| sorted(mounts.others(Path::new(path)).into_iter().map(|(_, other)| other).collect());
        assert_eq!(others("/a/sub/x"), ["/mnt/old/x", "/mnt/sub/x"]);
        assert_eq!(others("/mnt/sub/x"), ["/a/sub/x", "/mnt/old/x"]);
        for path in ["/a/x", "/b/x", "/b/sub/x", "/elsewhere/sub/x", "/none/x", "/none2/x"] {
            assert_eq!(others(path), Vec::<String>::new(), "{path}");
        }
        assert_eq!(place(MOUNTS, "/mnt/sub/x").below(Path::new("/a")), Some(PathBuf::from("sub/x")));
        assert_eq!(place(MOUNTS, "/b/sub/x").below(Path::new("/a")), None);
        assert_eq!(mounts.lies(Path::new("/whole/x")), Some(("nfs:0:51\0[fe80::1]".to_owned(), PathBuf::from("/x"))));
        assert_eq!((mounts.lies(Path::new("/none/x")), mounts.lies(Path::new("/none2/x"))), (None, None));
    }

    /// Where a place is mounted with a disk passed on the way is found by the
    /// paths that lead to it, however many places that disk is mounted at: as it
    /// was by looking at each of those.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_mounted_many_times_is_looked_through_alike() {
        let mut text = "30 1 8:1 / / rw - ext4 /dev/a rw\n31 30 8:1 /work /work rw - ext4 /dev/a rw\n32 31 8:2 / /work/vol rw - ext4 /dev/b rw\n33 31 0:50 / /work/net rw - nfs4 none rw\n".to_owned();
        for n in 0..500 {
            let id = 1000 + 3 * n;
            text += &format!("{id} 30 8:1 /work /binds/{n} rw - ext4 /dev/a rw\n");
            // Each fiftieth with the disks in it.
            if n % 50 == 0 {
                text += &format!("{} {id} 8:2 / /binds/{n}/vol rw - ext4 /dev/b rw\n{} {id} 0:50 / /binds/{n}/net rw - nfs4 none rw\n", id + 1, id + 2);
            }
        }
        for (path, past) in [("/work/a", None), ("/work/vol/a", None), ("/work/net/a", None), ("/binds/50/vol/a", None), ("/work/vol/a", Some("/work")), ("/binds/50/vol/a", Some("/binds/50")), ("/binds/50/vol/a", Some("/binds")), ("/other/a", None)] {
            let (here, past) = (place(&text, path), past.map(Path::new));
            let mounts = &here.look.mounts;
            // Each place each disk passed is mounted at, looked at.
            let own_lies = past.and_then(|own| mounts.lies(own));
            let mut all: std::collections::BTreeSet<PathBuf> = here.others().iter().map(|(on, _)| on.clone()).collect();
            for (above, _) in mounts.way(&here.path).iter().filter(|(above, lies)| *above != here.path && passes(above, lies, past, own_lies.as_ref())) {
                let rest = here.path.strip_prefix(above).unwrap();
                all.extend(mounts.others(above).into_iter().filter(|(_, other)| mounts.folder(&other.join(rest)) == mounts.folder(&here.path)).map(|(on, _)| on));
            }
            assert_eq!(here.mounted_at(past).into_iter().collect::<std::collections::BTreeSet<_>>(), all, "{path} past {past:?}");
            assert_eq!(all.is_empty(), path == "/other/a", "{path}");
        }
    }
}
