//! What changed lately on a node, in one call: each thread's own folder
//! (`<node data>/threads/<thread>`), its newest entries first, files before
//! folders; and the newest files across Home, the volumes, project folders
//! and those threads' folders, from Quick Go-To's index
//! ([`crate::goto::QuickIndex`]).
//!
//! A thread's folder is looked at shallowly: what is in it and one folder
//! down, at most [`PER_THREAD_SCAN`] entries a thread and [`TOTAL_SCAN`] in
//! all, the newest threads first (in the order the hub names them, the most
//! lately active first, else by when each folder last changed), so the
//! threads agents work in now are never crowded out by old ones. Each
//! thread's look is kept ([`ThreadCache`]) and trusted for a moment, then
//! checked by the times its folders last changed: only a thread that changed
//! is looked at again. Git's folder, build output and anything that holds
//! secrets are never listed; dot names only when asked.
//!
//! Which threads a caller may see is the hub's to say: it names them
//! (`RecentFiles::threads`) and drops any other before it answers.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use pill_proto::wire::{RecentFiles, RecentFilesPage};
use pill_proto::{HitKind, RecentEntry, RecentFile, RecentScope, RecentThread, RECENT_FILES, RECENT_FILES_MOST, RECENT_PER_THREAD, RECENT_PER_THREAD_MOST};

/// The most entries looked at in one thread's folder, and in all.
pub const PER_THREAD_SCAN: usize = 400;
pub const TOTAL_SCAN: usize = 20_000;
/// The most threads' folders looked at when the hub names none: the newest.
pub const THREADS_SCANNED: usize = 400;
/// The most threads a `files.recent` looks at, of those the hub names.
const RECENT_THREADS_SCANNED: usize = 300;
/// How long a thread's look is trusted without checking its folders' times.
const TRUSTED: Duration = Duration::from_secs(2);
/// How long the threads' folders, newest first, are kept before they are
/// listed again, where no watcher covers them.
const ORDER_KEPT: Duration = Duration::from_secs(5);
/// How long a thread's look is kept, its folders unchanged, before it is
/// looked at again whole (a change deeper than its folders' times show).
const SCAN_KEPT: Duration = Duration::from_secs(60);
/// A thread's look no one asked for in this long is let go.
const UNUSED: Duration = Duration::from_secs(10 * 60);
/// The most thread groups a node says back; the hub keeps its `limit`.
const GROUPS_MOST: usize = 500;

/// Folders never walked into, wherever they are: version control, build
/// output, caches, the system's own bookkeeping.
pub const PRUNED: &[&str] = &[
    ".git", ".hg", ".svn", "node_modules", "target", ".next", ".nuxt", ".turbo", "dist", "build", "out", ".venv", "venv", "__pycache__", ".pytest_cache", ".mypy_cache", ".cache", ".Trash",
    ".Trashes", "$RECYCLE.BIN", "System Volume Information", ".Spotlight-V100", ".fseventsd", ".DocumentRevisions-V100", ".TemporaryItems", ".gradle", ".parcel-cache", ".svelte-kit",
];

/// Folders under these, relative to anywhere, never walked into.
pub const PRUNED_PATHS: &[&[&str]] = &[&["Library", "Caches"], &["Library", "Logs"]];

/// Whether a folder of this name is never walked into.
pub fn pruned(name: &str) -> bool {
    PRUNED.contains(&name)
}

/// File names that hold secrets wherever they are, beyond the folders
/// `pill_proto::path_is_secret` names: `.env` files (but their examples),
/// private keys and key stores, password files.
pub fn secret_name(name: &str) -> bool {
    pill_proto::node_files::is_private_key_or_vault_file(name)
        || pill_proto::node_files::is_project_env(name)
        || matches!(name.to_ascii_lowercase().as_str(), "credentials" | "credentials.json" | "secrets.yml" | "secrets.yaml" | "secrets.json")
}

/// One entry of a thread's folder, looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scanned {
    pub name: String,
    pub path: String,
    pub kind: HitKind,
    pub size: u64,
    pub modified: Option<i64>,
    pub hidden: bool,
}

/// One thread's folder, looked at: dot names included (each said hidden).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadScan {
    pub thread: String,
    pub folder: PathBuf,
    pub entries: Vec<Scanned>,
    /// The look stopped at its most before the folder's end.
    pub cut: bool,
}

/// The folders a look read, with when each last changed then.
type DirTimes = Vec<(PathBuf, Option<SystemTime>)>;

/// A thread's look, kept.
struct Kept {
    scan: Arc<ThreadScan>,
    /// The folders it read, with when each last changed then.
    dirs: DirTimes,
    scanned: Instant,
    checked: Instant,
    used: Instant,
    dirty: bool,
}

/// Threads' own folders on a node, each looked at once and kept: looked at
/// again only when it changed (its folders' times, or the node's watcher
/// saying so), or a minute passed.
pub struct ThreadCache {
    root: PathBuf,
    kept: Mutex<HashMap<String, Kept>>,
    /// The threads' folders, newest first, as last listed, and when.
    order: Mutex<Option<(Instant, Vec<String>)>>,
    /// The node's watcher covers the threads' folders: a look is trusted
    /// until the watcher says its thread changed.
    watched: AtomicBool,
}

impl ThreadCache {
    /// The cache of the threads' folders in `root` (`<node data>/threads`).
    pub fn new(root: PathBuf) -> Self {
        ThreadCache { root, kept: Mutex::new(HashMap::new()), order: Mutex::new(None), watched: AtomicBool::new(false) }
    }

    /// Whether the node's watcher covers the threads' folders now.
    pub fn set_watched(&self, watched: bool) {
        self.watched.store(watched, Ordering::Release);
    }

    fn watched(&self) -> bool {
        self.watched.load(Ordering::Acquire)
    }

    fn order(&self) -> std::sync::MutexGuard<'_, Option<(Instant, Vec<String>)>> {
        self.order.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, HashMap<String, Kept>> {
        self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The threads' folders, newest first: by when each folder last changed
    /// (a thread writing at its top changes it), then by id (a newer thread
    /// has the larger id); at most `most`.
    /// The list is kept, and listed again only when it is old ([`ORDER_KEPT`],
    /// or a minute where the watcher covers the folders) or the watcher saw
    /// a thread it does not hold.
    pub fn newest(&self, most: usize) -> Vec<String> {
        let kept_for = if self.watched() { SCAN_KEPT } else { ORDER_KEPT };
        if let Some((at, order)) = self.order().as_ref() {
            if at.elapsed() < kept_for {
                return order.iter().take(most).cloned().collect();
            }
        }
        let listed = self.list_newest();
        let out = listed.iter().take(most).cloned().collect();
        *self.order() = Some((Instant::now(), listed));
        out
    }

    /// The threads' folders, newest first, listed afresh.
    fn list_newest(&self) -> Vec<String> {
        let Ok(read) = std::fs::read_dir(&self.root) else { return Vec::new() };
        let mut found: Vec<(Option<SystemTime>, String)> = read
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_str()?.to_owned();
                pill_proto::ThreadId::parse(&name).ok()?;
                let meta = entry.metadata().ok().filter(|meta| meta.is_dir())?;
                Some((meta.modified().ok(), name))
            })
            .collect();
        found.sort_by(|a, b| b.cmp(a));
        found.into_iter().map(|(_, name)| name).collect()
    }

    /// The node's watcher saw something change in `thread`'s folder.
    /// It is looked at again on its next use; it is the newest now, and a
    /// thread the list does not hold yet has the folders listed again.
    pub fn mark_dirty(&self, thread: &str) {
        if let Some(kept) = self.kept().get_mut(thread) {
            kept.dirty = true;
        }
        let mut order = self.order();
        if let Some((_, names)) = order.as_mut() {
            match names.iter().position(|name| name == thread) {
                Some(at) => {
                    let name = names.remove(at);
                    names.insert(0, name);
                }
                None => *order = None,
            }
        }
    }

    /// The node's watcher lost changes: every thread's folder is looked at
    /// again on its next use, and the folders are listed again.
    pub fn mark_all_dirty(&self) {
        for kept in self.kept().values_mut() {
            kept.dirty = true;
        }
        *self.order() = None;
    }

    /// The thread a path inside one's folder is in.
    pub fn thread_of(&self, path: &Path) -> Option<String> {
        let rest = path.strip_prefix(&self.root).ok()?;
        let thread = rest.components().next()?.as_os_str().to_str()?;
        pill_proto::ThreadId::parse(thread).ok().map(|_| thread.to_owned())
    }

    /// `thread`'s folder, looked at, or as kept when nothing changed. `None`
    /// for no thread's folder (a name that is no thread's, a link, a file).
    pub fn scan(&self, thread: &str, most: usize) -> Option<Arc<ThreadScan>> {
        pill_proto::ThreadId::parse(thread).ok()?;
        let now = Instant::now();
        let held = {
            let mut kept = self.kept();
            kept.retain(|_, k| now.saturating_duration_since(k.used) < UNUSED);
            kept.get_mut(thread).map(|k| {
                k.used = now;
                (k.scan.clone(), k.dirs.clone(), k.scanned, k.checked, k.dirty)
            })
        };
        if let Some((scan, dirs, scanned, checked, dirty)) = held {
            // Where the watcher covers the folders, a look stands until it
            // says the thread changed; else for a moment, then checked.
            let trusted = if self.watched() { SCAN_KEPT } else { TRUSTED };
            if !dirty && now.saturating_duration_since(checked) < trusted {
                return Some(scan);
            }
            let same = dirs.iter().all(|(dir, at)| std::fs::metadata(dir).and_then(|m| m.modified()).ok() == *at);
            if !dirty && same && now.saturating_duration_since(scanned) < SCAN_KEPT {
                if let Some(k) = self.kept().get_mut(thread) {
                    k.checked = now;
                }
                return Some(scan);
            }
        }
        let folder = self.root.join(thread);
        // One folder straight inside, by its own name: never a link.
        let meta = std::fs::symlink_metadata(&folder).ok()?;
        if !meta.is_dir() {
            self.kept().remove(thread);
            return None;
        }
        let (entries, cut, dirs) = scan_one(&folder, most);
        let scan = Arc::new(ThreadScan { thread: thread.to_owned(), folder, entries, cut });
        self.kept().insert(thread.to_owned(), Kept { scan: scan.clone(), dirs, scanned: now, checked: now, used: now, dirty: false });
        Some(scan)
    }

    /// Whether an entry of a look, by its path, is never read for where it
    /// lies: what is mounted in a thread's folder from one that is
    /// ([`crate::Beside::shut`]). Asked each time a look is said, never kept with
    /// it: no folder's time tells that something was mounted in it.
    pub(crate) fn shut<'a>(&'a self, look: &'a crate::Beside) -> impl Fn(&Path) -> bool + 'a {
        // (What is mounted is told by resolved paths.)
        let real = crate::canonical(&self.root).unwrap_or_else(|_| self.root.clone());
        move |path| {
            let Ok(rest) = path.strip_prefix(&self.root) else { return look.shut(path, None) };
            let own = rest.components().next().map(|thread| real.join(thread));
            look.shut(&real.join(rest), own.as_deref())
        }
    }

    /// [`ThreadCache::scans`], with none of what is [`ThreadCache::shut`].
    fn open_scans(&self, threads: &[String], total: usize, look: &crate::Beside) -> Vec<Arc<ThreadScan>> {
        let shut = self.shut(look);
        let open = |scan: Arc<ThreadScan>| {
            let kept: Vec<Scanned> = scan.entries.iter().filter(|entry| !shut(Path::new(&entry.path))).cloned().collect();
            if kept.len() == scan.entries.len() { scan } else { Arc::new(ThreadScan { entries: kept, ..(*scan).clone() }) }
        };
        self.scans(threads, total).into_iter().map(open).collect()
    }

    /// The folders of `threads`, in that order, each to [`PER_THREAD_SCAN`]
    /// entries, until `total` entries in all: those past it are left out,
    /// never the first named.
    pub fn scans(&self, threads: &[String], total: usize) -> Vec<Arc<ThreadScan>> {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut left = total;
        let mut out = Vec::new();
        for thread in threads {
            if left == 0 {
                break;
            }
            if !seen.insert(thread.as_str()) {
                continue;
            }
            if let Some(scan) = self.scan(thread, PER_THREAD_SCAN) {
                left = left.saturating_sub(scan.entries.len());
                out.push(scan);
            }
        }
        out
    }
}

/// Each thread's own folder in `threads`, the newest first, or only those
/// `only` names in that order, looked at afresh: dot names only with
/// `include_hidden`. For one look; [`ThreadCache`] keeps them.
pub fn scan_threads(threads: &Path, only: Option<&[String]>, include_hidden: bool) -> Vec<ThreadScan> {
    let cache = ThreadCache::new(threads.to_path_buf());
    let names = match only {
        Some(only) => only.to_vec(),
        None => cache.newest(THREADS_SCANNED),
    };
    cache.open_scans(&names, TOTAL_SCAN, &crate::Beside::now()).into_iter().map(|scan| visible(&scan, include_hidden)).collect()
}

/// A thread's look with its dot names left out, unless asked for.
fn visible(scan: &ThreadScan, include_hidden: bool) -> ThreadScan {
    ThreadScan { entries: scan.entries.iter().filter(|e| include_hidden || !e.hidden).cloned().collect(), ..scan.clone() }
}

/// One thread's folder: its entries and those one folder down (dot names
/// included, said hidden), with the folders read and when each last
/// changed.
fn scan_one(folder: &Path, most: usize) -> (Vec<Scanned>, bool, DirTimes) {
    let mut out: Vec<Scanned> = Vec::new();
    let mut deeper: Vec<(PathBuf, bool)> = Vec::new();
    let mut dirs = vec![(folder.to_path_buf(), std::fs::metadata(folder).and_then(|m| m.modified()).ok())];
    let mut cut = list_into(folder, folder, false, most, &mut out, Some(&mut deeper));
    for (dir, hidden) in deeper {
        if out.len() >= most {
            cut = true;
            break;
        }
        dirs.push((dir.clone(), std::fs::metadata(&dir).and_then(|m| m.modified()).ok()));
        cut |= list_into(folder, &dir, hidden, most, &mut out, None);
    }
    (out, cut, dirs)
}

/// The entries of `dir` (inside the thread's `folder`) into `out`, up to
/// `most` in all; folders to look into next into `deeper`. Whether it
/// stopped at its most.
fn list_into(folder: &Path, dir: &Path, hidden_above: bool, most: usize, out: &mut Vec<Scanned>, mut deeper: Option<&mut Vec<(PathBuf, bool)>>) -> bool {
    let Ok(read) = std::fs::read_dir(dir) else { return false };
    for entry in read.flatten() {
        if out.len() >= most {
            return true;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        let is_dir = kind.is_dir();
        if is_dir && pruned(&name) {
            continue;
        }
        let hidden = hidden_above || name.starts_with('.');
        let rest = path.strip_prefix(folder).map(|rest| rest.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        // A link is held to where it leads as the thread's own folder holds it:
        // one to elsewhere inside that folder is listed as `files.list` lists
        // it, one out of it never to a secret or Pill's own state.
        if secret_name(&name) || pill_proto::path_is_secret(&rest) || (kind.is_symlink() && crate::leads_to_secret_in(&path, Some(folder))) {
            continue;
        }
        let meta = if kind.is_symlink() { None } else { entry.metadata().ok() };
        out.push(Scanned {
            path: path.to_string_lossy().into_owned(),
            kind: if is_dir { HitKind::Folder } else { HitKind::File },
            size: meta.as_ref().filter(|m| m.is_file()).map_or(0, std::fs::Metadata::len),
            modified: meta.as_ref().and_then(|m| crate::millis(m.modified())),
            hidden,
            name,
        });
        if let (true, Some(deeper)) = (is_dir, deeper.as_deref_mut()) {
            deeper.push((path, hidden));
        }
    }
    false
}

/// A thread's entries in the order a person reads them: files before
/// folders, then the newest first, then by name.
pub fn sort_entries(entries: &mut [Scanned]) {
    entries.sort_by(|a, b| {
        let folder = |e: &Scanned| e.kind == HitKind::Folder;
        folder(a).cmp(&folder(b)).then_with(|| b.modified.cmp(&a.modified)).then_with(|| a.path.cmp(&b.path))
    });
}

/// The groups `files.recent` says for these scans: each thread's newest
/// `per_thread` entries, its count and newest time; the groups newest first.
pub fn groups(scans: Vec<ThreadScan>, per_thread: usize) -> Vec<RecentThread> {
    let mut out: Vec<RecentThread> = scans
        .into_iter()
        .filter(|scan| !scan.entries.is_empty())
        .map(|mut scan| {
            sort_entries(&mut scan.entries);
            let total = scan.entries.len();
            let newest_at = scan.entries.iter().filter_map(|e| e.modified).max();
            RecentThread {
                thread_id: scan.thread,
                folder: scan.folder.to_string_lossy().into_owned(),
                newest_at,
                total_entries: total as u64,
                has_more: total > per_thread || scan.cut,
                entries: scan
                    .entries
                    .into_iter()
                    .take(per_thread)
                    .map(|e| RecentEntry { name: e.name, path: e.path, kind: e.kind, size: e.size, modified: e.modified, hidden: e.hidden })
                    .collect(),
                ..RecentThread::default()
            }
        })
        .collect();
    out.sort_by(|a, b| b.newest_at.cmp(&a.newest_at).then_with(|| a.thread_id.cmp(&b.thread_id)));
    out.truncate(GROUPS_MOST);
    out
}

/// `files.recent` on this node: threads' folders as `cache` keeps them (the
/// ones the hub names, in its order, else the newest), and the newest files
/// across what `index` holds and those threads' folders. Blocking, but
/// touches only the node's own threads' folders, each only when it changed.
/// Refused where what is mounted could not be looked up, as a read is: what of
/// those folders is from one that is never read is then not known.
pub fn recent(order: &RecentFiles, cache: Option<&ThreadCache>, index: Option<&crate::goto::QuickIndex>) -> RecentFilesPage {
    let began = Instant::now();
    let mut page = RecentFilesPage { id: order.id.clone(), ..RecentFilesPage::default() };
    if let Some(index) = index {
        index.note_places(&order.roots);
    }
    let per_thread = order.per_thread_limit.unwrap_or(RECENT_PER_THREAD).clamp(1, RECENT_PER_THREAD_MOST) as usize;
    let scans: Vec<Arc<ThreadScan>> = match cache {
        Some(cache) => {
            let mut names: Vec<String> = match &order.threads {
                Some(only) => only.clone(),
                None => cache.newest(THREADS_SCANNED),
            };
            names.truncate(RECENT_THREADS_SCANNED);
            let look = crate::Beside::now();
            if let Err(why) = look.looked(&cache.root().to_string_lossy()) {
                return RecentFilesPage { error: Some(why), ..page };
            }
            cache.open_scans(&names, TOTAL_SCAN, &look)
        }
        None => Vec::new(),
    };
    // A scope a newer hub names that this node does not know: all of it.
    if matches!(order.scope, RecentScope::Threads | RecentScope::All | RecentScope::Unknown) {
        page.threads = groups(scans.iter().map(|scan| visible(scan, order.include_hidden)).collect(), per_thread);
    }
    if matches!(order.scope, RecentScope::Volumes | RecentScope::All | RecentScope::Unknown) {
        let limit = order.limit.unwrap_or(RECENT_FILES).clamp(1, RECENT_FILES_MOST) as usize;
        let mut files: Vec<RecentFile> = index.map(|index| index.recent_files(limit)).unwrap_or_default();
        for scan in &scans {
            for entry in scan.entries.iter().filter(|e| e.kind == HitKind::File && !e.hidden && e.modified.is_some()) {
                let parent = Path::new(&entry.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                files.push(RecentFile { path: entry.path.clone(), name: entry.name.clone(), parent, kind: HitKind::File, volume_id: None, thread_id: Some(scan.thread.clone()), size: entry.size, modified: entry.modified });
            }
        }
        files.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
        files.dedup_by(|a, b| a.path == b.path);
        files.truncate(limit);
        page.files = files;
    }
    page.ms = began.elapsed().as_millis() as u64;
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "thr_01JD0000000000000000000001";
    const B: &str = "thr_01JD0000000000000000000002";

    fn touch(path: &Path, body: &str, age_s: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
        let at = std::time::SystemTime::now() - std::time::Duration::from_secs(age_s);
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(at).unwrap();
    }

    #[test]
    fn secrets_are_known_by_their_names() {
        for secret in [".env", ".env.local", ".ENV.production", "id_ed25519", "id_rsa", "server.pem", "tls.key", "store.p12", "vault.kdbx", "credentials", ".pgpass", ".npmrc"] {
            assert!(secret_name(secret), "{secret}");
        }
        for fine in [".env.example", ".env.sample", "id_ed25519.pub", "keys.md", "notes.txt", "keyboard.rs", "env.ts", "Sidebar.tsx"] {
            assert!(!secret_name(fine), "{fine}");
        }
    }

    #[test]
    fn a_threads_folder_is_read_files_first_newest_first_without_secrets_or_noise() {
        let dir = std::env::temp_dir().join(format!("pill-recent-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = dir.join(A);
        touch(&a.join("NOTES.md"), "n", 50);
        touch(&a.join("report.pdf"), "r", 10);
        touch(&a.join("old.txt"), "o", 5_000);
        touch(&a.join("out-dir/summary.txt"), "s", 20);
        touch(&a.join("repo/.git/HEAD"), "ref", 1);
        touch(&a.join("node_modules/x/index.js"), "x", 1);
        touch(&a.join(".env"), "SECRET=1", 1);
        touch(&a.join("deploy.pem"), "KEY", 1);
        touch(&a.join(".ssh/id_ed25519"), "KEY", 1);
        touch(&a.join(".hidden-notes.md"), "h", 1);
        touch(&dir.join(B).join("only.txt"), "b", 100_000);
        std::fs::create_dir_all(dir.join("not-a-thread")).unwrap();
        touch(&dir.join("not-a-thread/x.txt"), "x", 1);

        let scans = scan_threads(&dir, None, false);
        let mut threads: Vec<&str> = scans.iter().map(|s| s.thread.as_str()).collect();
        threads.sort();
        assert_eq!(threads, vec![A, B]);
        let scans: Vec<ThreadScan> = [A, B].iter().filter_map(|t| scans.iter().find(|s| s.thread == *t).cloned()).collect();
        let names: Vec<&str> = scans[0].entries.iter().map(|e| e.name.as_str()).collect();
        for never in [".env", "deploy.pem", "id_ed25519", ".ssh", ".git", "HEAD", "node_modules", "index.js", ".hidden-notes.md"] {
            assert!(!names.contains(&never), "{never} in {names:?}");
        }
        // One folder down is looked at.
        assert!(names.contains(&"summary.txt"), "{names:?}");

        let grouped = groups(scans, 3);
        assert_eq!(grouped[0].thread_id, A, "the newest thread first");
        let a_group = &grouped[0];
        let order: Vec<&str> = a_group.entries.iter().map(|e| e.name.as_str()).collect();
        // Files before folders, newest first.
        assert_eq!(order, vec!["report.pdf", "summary.txt", "NOTES.md"]);
        assert_eq!(a_group.total_entries, 6, "{:?}", a_group);
        assert!(a_group.has_more);
        assert!(a_group.newest_at.is_some());
        assert_eq!(grouped[1].total_entries, 1);
        assert!(!grouped[1].has_more);

        // Dot names when asked, secrets never.
        let shown = scan_threads(&dir, Some(&[A.to_owned()]), true);
        assert_eq!(shown.len(), 1);
        let names: Vec<&str> = shown[0].entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&".hidden-notes.md") && !names.contains(&".env") && !names.contains(&".ssh") && !names.contains(&".git"), "{names:?}");

        // Through the order: per-thread limit and only the threads named.
        let cache = ThreadCache::new(dir.clone());
        let page = recent(&RecentFiles { id: "r".into(), scope: RecentScope::Threads, per_thread_limit: Some(1), threads: Some(vec![B.into()]), ..RecentFiles::default() }, Some(&cache), None);
        assert_eq!(page.threads.len(), 1);
        assert_eq!(page.threads[0].thread_id, B);
        assert_eq!(page.threads[0].entries.len(), 1);
        assert!(page.files.is_empty());
        // The files of the threads named are among the newest files, by thread.
        let page = recent(&RecentFiles { id: "r".into(), scope: RecentScope::All, threads: Some(vec![A.into(), B.into()]), limit: Some(3), ..RecentFiles::default() }, Some(&cache), None);
        let newest: Vec<(&str, Option<&str>)> = page.files.iter().map(|f| (f.name.as_str(), f.thread_id.as_deref())).collect();
        assert_eq!(newest, vec![("report.pdf", Some(A)), ("summary.txt", Some(A)), ("NOTES.md", Some(A))]);
        assert!(page.files.iter().all(|f| f.name != ".hidden-notes.md" && f.name != ".env"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_huge_threads_folder_is_read_only_to_its_most() {
        let dir = std::env::temp_dir().join(format!("pill-recent-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = dir.join(A).join("many");
        std::fs::create_dir_all(&a).unwrap();
        for n in 0..(PER_THREAD_SCAN + 50) {
            std::fs::write(a.join(format!("f{n}.txt")), "x").unwrap();
        }
        let scans = scan_threads(&dir, None, false);
        assert_eq!(scans[0].entries.len(), PER_THREAD_SCAN);
        assert!(scans[0].cut);
        let grouped = groups(scans, 5);
        assert!(grouped[0].has_more && grouped[0].entries.len() == 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn thread(n: usize) -> String {
        format!("thr_01JD000000000000000000{n:04}")
    }

    /// More threads' folders than the budget holds: the newest are looked
    /// at, the oldest left out; and the hub's own order is kept.
    #[test]
    fn the_newest_threads_are_looked_at_first_when_there_are_more_than_the_budget_holds() {
        let dir = std::env::temp_dir().join(format!("pill-recent-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        for n in 0..60 {
            for f in 0..10 {
                touch(&dir.join(thread(n)).join(format!("f{f}.md")), "x", 0);
            }
        }
        let cache = ThreadCache::new(dir.clone());
        let newest = cache.newest(THREADS_SCANNED);
        assert_eq!(newest.len(), 60);
        assert_eq!(newest[0], thread(59), "{:?}", &newest[..5]);
        // A budget of 100 entries: the ten newest threads, whole.
        let scans = cache.scans(&newest, 100);
        let looked: Vec<String> = scans.iter().map(|s| s.thread.clone()).collect();
        assert_eq!(looked, (50..60).rev().map(thread).collect::<Vec<_>>());
        assert!(scans.iter().all(|s| s.entries.len() == 10));
        // In the hub's order (the most lately active first): an old thread
        // named first is looked at first.
        let named = vec![thread(3), thread(59), thread(7)];
        let page = recent(&RecentFiles { id: "r".into(), scope: RecentScope::Threads, threads: Some(named), ..RecentFiles::default() }, Some(&cache), None);
        let mut got: Vec<String> = page.threads.iter().map(|g| g.thread_id.clone()).collect();
        got.sort();
        assert_eq!(got, vec![thread(3), thread(7), thread(59)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's look is kept: trusted for a moment, looked at again when
    /// the watcher says it changed, or when its folders' times do.
    #[test]
    fn a_threads_look_is_kept_until_it_changes() {
        let dir = std::env::temp_dir().join(format!("pill-recent-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        touch(&dir.join(A).join("one.md"), "x", 0);
        let cache = ThreadCache::new(dir.clone());
        let first = cache.scan(A, PER_THREAD_SCAN).unwrap();
        assert_eq!(first.entries.len(), 1);
        touch(&dir.join(A).join("two.md"), "x", 0);
        // Trusted for a moment: the same look.
        assert!(Arc::ptr_eq(&first, &cache.scan(A, PER_THREAD_SCAN).unwrap()));
        // The watcher said so: looked at again.
        cache.mark_dirty(A);
        assert_eq!(cache.scan(A, PER_THREAD_SCAN).unwrap().entries.len(), 2);
        // Changes lost, whose is not known: looked at again too.
        touch(&dir.join(A).join("three.md"), "x", 0);
        cache.mark_all_dirty();
        assert_eq!(cache.scan(A, PER_THREAD_SCAN).unwrap().entries.len(), 3);
        assert_eq!(cache.thread_of(&dir.join(A).join("two.md")).as_deref(), Some(A));
        assert_eq!(cache.thread_of(&dir.join("not-a-thread").join("x")), None);
        // No thread's folder: none.
        assert!(cache.scan("not-a-thread", PER_THREAD_SCAN).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's own folder lies inside Pill's own state (here as on
    /// Linux, `~/.local/share/pill`), which is never read; a link inside it
    /// to elsewhere inside it is listed all the same, as `files.list` lists
    /// it. One out of it to another thread's folder or to a secret, or
    /// through a link inside it that leads out to one, never is.
    #[cfg(unix)]
    #[test]
    fn a_link_inside_a_threads_own_folder_is_listed_but_never_one_out_to_a_secret() {
        let base = std::env::temp_dir().join(format!("pill-recent-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let base = std::fs::canonicalize(&base).unwrap();
        let dir = base.join(".local/share/pill/node/threads");
        let a = dir.join(A);
        touch(&a.join("out/v3.md"), "v3", 1);
        touch(&a.join(".ssh/id_ed25519"), "KEY", 1);
        touch(&dir.join(B).join("secret.txt"), "B's", 1);
        touch(&base.join("elsewhere/notes.md"), "n", 1);
        touch(&base.join("elsewhere/.ssh/config"), "Host x", 1);
        assert!(crate::denied(&a.join("out/v3.md")), "the thread's folder is Pill's own state here");
        let link = |to: &Path, name: &str| std::os::unix::fs::symlink(to, a.join(name)).unwrap();
        link(Path::new("out/v3.md"), "latest");
        link(&a.join("out/v3.md"), "pinned");
        link(&base.join("elsewhere/notes.md"), "notes-link");
        link(Path::new(".ssh"), "keys");
        link(Path::new("../thr_01JD0000000000000000000002/secret.txt"), "other");
        link(&base.join("elsewhere/.ssh"), "out-keys");
        // Named as inside its own folder, by a name that holds no secret,
        // but led out through a link there into a keys folder.
        link(Path::new("out-keys/config"), "hop");
        // Without the thread's folder, the link inside it is never read.
        assert!(crate::leads_to_secret(&a.join("latest")));
        assert!(!crate::leads_to_secret_in(&a.join("latest"), Some(&a)));
        let scans = scan_threads(&dir, Some(&[A.to_owned()]), true);
        let names: Vec<&str> = scans[0].entries.iter().map(|e| e.name.as_str()).collect();
        for shown in ["latest", "pinned", "notes-link"] {
            assert!(names.contains(&shown), "{shown}: {names:?}");
        }
        for hidden in ["keys", "other", "out-keys", "hop", ".ssh"] {
            assert!(!names.contains(&hidden), "{hidden}: {names:?}");
        }
        // And through `files.recent`.
        let cache = ThreadCache::new(dir.clone());
        let page = recent(&RecentFiles { id: "r".into(), scope: RecentScope::Threads, threads: Some(vec![A.into()]), ..RecentFiles::default() }, Some(&cache), None);
        let listed: Vec<&str> = page.threads[0].entries.iter().map(|e| e.name.as_str()).collect();
        assert!(listed.contains(&"latest") && !listed.contains(&"other") && !listed.contains(&"hop"), "{listed:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The node's `threads` folder reached through a link (`/var` to
    /// `/private/var`): a link inside a thread's folder is found whether it
    /// names the folder as reached or as resolved, and one out of it never.
    #[cfg(unix)]
    #[test]
    fn a_link_inside_a_threads_folder_reached_through_a_link_is_listed_but_never_one_out() {
        let base = std::env::temp_dir().join(format!("pill-recent-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("real")).unwrap();
        let base = std::fs::canonicalize(&base).unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("via")).unwrap();
        let dir = base.join("via/.local/share/pill/node/threads");
        let a = dir.join(A);
        touch(&a.join("out/v3.md"), "v3", 1);
        touch(&a.join(".ssh/id_ed25519"), "KEY", 1);
        touch(&dir.join(B).join("secret.txt"), "B's", 1);
        let resolved = std::fs::canonicalize(&a).unwrap();
        assert_ne!(resolved, a, "the thread's folder is reached through a link");
        let link = |to: &Path, name: &str| std::os::unix::fs::symlink(to, a.join(name)).unwrap();
        link(Path::new("out/v3.md"), "latest");
        link(&a.join("out/v3.md"), "as-reached");
        link(&resolved.join("out/v3.md"), "as-resolved");
        link(Path::new("../thr_01JD0000000000000000000002/secret.txt"), "other");
        link(Path::new(".ssh"), "keys");
        let scans = scan_threads(&dir, Some(&[A.to_owned()]), true);
        let names: Vec<&str> = scans[0].entries.iter().map(|e| e.name.as_str()).collect();
        for shown in ["latest", "as-reached", "as-resolved"] {
            assert!(names.contains(&shown), "{shown}: {names:?}");
        }
        for hidden in ["other", "keys", ".ssh"] {
            assert!(!names.contains(&hidden), "{hidden}: {names:?}");
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
