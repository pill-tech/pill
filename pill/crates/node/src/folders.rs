//! Reading folders the node only reads: a source's sessions, a harness's
//! transcripts. Nothing that goes wrong is passed over in silence.
//!
//! A folder's listing is read whole. A read macOS interrupts (EINTR, when
//! its privacy service `tccd` does not answer whether the node may read a
//! protected folder, a disk under `/Volumes` say) is tried once more. A
//! folder under the one walked that still cannot be read, or an entry in it
//! whose kind cannot be read, is counted and named, and the walk goes on; the
//! folder walked not read is an error: its reader says why
//! ([`unreadable_reason`]), never that it is empty.

use std::io;
use std::path::{Path, PathBuf};

/// What a folder holds, one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub kind: EntryKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Folder,
    File,
    /// A link, or anything else: a link to a file is read through.
    Other,
}

/// What reads a folder's listing: the system's ([`system`]), or a stand-in
/// in tests. Each entry, or why it could not be read.
pub type Lister<'a> = &'a dyn Fn(&Path) -> io::Result<Vec<io::Result<Entry>>>;

/// The system's listing of a folder. An entry whose kind cannot be read is
/// an error naming it.
pub fn system(dir: &Path) -> io::Result<Vec<io::Result<Entry>>> {
    let mut out = Vec::new();
    for item in std::fs::read_dir(dir)? {
        out.push(item.and_then(|entry| {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => Ok(Entry { path, kind: EntryKind::Folder }),
                Ok(kind) if kind.is_file() => Ok(Entry { path, kind: EntryKind::File }),
                Ok(_) => Ok(Entry { path, kind: EntryKind::Other }),
                Err(err) => Err(io::Error::new(err.kind(), format!("{}: {err}", path.display()))),
            }
        }));
    }
    Ok(out)
}

/// A folder's entries, and why those that could not be read could not.
#[derive(Debug, Default)]
pub struct Listed {
    pub entries: Vec<Entry>,
    pub failed: Vec<String>,
}

/// A folder's listing, read again once where a read was interrupted
/// (EINTR). The folder not read is an error; an entry not read is in
/// `failed`.
pub fn list(dir: &Path, lister: Lister) -> io::Result<Listed> {
    let mut tries = 0;
    loop {
        tries += 1;
        let again = tries < 2;
        let items = match lister(dir) {
            Err(err) if again && interrupted(&err) => continue,
            Err(err) => return Err(err),
            Ok(items) => items,
        };
        if again && items.iter().any(|item| item.as_ref().is_err_and(interrupted)) {
            continue;
        }
        let mut listed = Listed::default();
        for item in items {
            match item {
                Ok(entry) => listed.entries.push(entry),
                Err(err) => listed.failed.push(err.to_string()),
            }
        }
        return Ok(listed);
    }
}

fn interrupted(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::Interrupted
}

/// What walking a folder found: every entry under it that is not a folder,
/// and each folder or entry under it that could not be read, by its path,
/// and why.
#[derive(Debug, Default)]
pub struct Walked {
    pub entries: Vec<Entry>,
    pub unreadable: Vec<(PathBuf, String)>,
}

/// Whether a walk is to stop where it is: nobody waits for it any more.
pub type Stop<'a> = &'a dyn Fn() -> bool;

/// Every entry under `root` that is not a folder, through every folder.
/// `root` itself not read is an error.
pub fn walk(root: &Path, lister: Lister) -> io::Result<Walked> {
    walk_until(root, lister, &|| false)
}

/// [`walk`], until `stop` says so: no folder is listed from then on, and the
/// walk is an error ([`io::ErrorKind::TimedOut`]), never the part it found.
/// Asked apart from the listing, whose own `TimedOut` (a network disk's, say)
/// is that one folder's and does not end the walk.
pub fn walk_until(root: &Path, lister: Lister, stop: Stop) -> io::Result<Walked> {
    let mut walked = Walked::default();
    let mut folders = vec![root.to_owned()];
    while let Some(dir) = folders.pop() {
        if stop() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let listed = match list(&dir, lister) {
            Ok(listed) => listed,
            Err(err) if dir == root => return Err(err),
            Err(err) => {
                walked.unreadable.push((dir, err.to_string()));
                continue;
            }
        };
        for why in listed.failed {
            walked.unreadable.push((dir.clone(), why));
        }
        for entry in listed.entries {
            if entry.kind == EntryKind::Folder {
                folders.push(entry.path);
            } else {
                walked.entries.push(entry);
            }
        }
    }
    walked.unreadable.sort();
    Ok(walked)
}

/// Why a folder cannot be read: the system's error, and on macOS what lets
/// the node read it. macOS refuses a protected folder to a program it has
/// not been allowed (Full Disk Access, or Removable Volumes for a disk under
/// `/Volumes`), as "Operation not permitted"; when its privacy service
/// `tccd` does not answer, the read is interrupted (EINTR).
pub fn unreadable_reason(root: &Path, err: &io::Error, macos: bool) -> String {
    unreadable_reason_for(crate::os_alerts::host_app(), root, err, macos)
}

/// [`unreadable_reason`], macOS naming the node `host`.
fn unreadable_reason_for(host: &str, root: &Path, err: &io::Error, macos: bool) -> String {
    let mut why = format!("the folder {} could not be read: {err}", root.display());
    if macos && err.kind() != io::ErrorKind::NotFound {
        why.push_str(&format!(". {}", macos_hint(host, root)));
    }
    if interrupted(err) {
        if macos {
            why.push_str(&format!(
                ". The read was interrupted (EINTR): macOS's privacy service, tccd, did not answer whether {host} may read it. Check that tccd is running and not stuck (restarting it, or the Mac, clears it)"
            ));
        } else {
            why.push_str(". The read was interrupted (EINTR), and again when tried once more");
        }
    }
    why
}

/// What lets the node read `root` on macOS, which lists it as `host`
/// ([`crate::os_alerts::host_app`]).
pub fn macos_hint(host: &str, root: &Path) -> String {
    let what = if on_a_volume(root) { "Removable Volumes (or Full Disk Access)" } else { "Full Disk Access" };
    format!("On macOS, give {host} {what} in System Settings → Privacy & Security, then read the folder again")
}

/// Whether a folder is on a disk under `/Volumes`, as it resolves.
pub fn on_a_volume(root: &Path) -> bool {
    let resolved = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
    resolved.starts_with("/Volumes/") && resolved.components().count() > 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// A folder tree in memory, whose reads fail as told: each folder's
    /// errors, one per read, in turn, then its listing.
    struct Tree {
        folders: HashMap<PathBuf, Vec<io::Result<Entry>>>,
        fails: RefCell<HashMap<PathBuf, Vec<io::ErrorKind>>>,
        reads: RefCell<HashMap<PathBuf, usize>>,
    }

    impl Tree {
        fn new(folders: &[(&str, &[(&str, EntryKind)])]) -> Tree {
            let folders = folders
                .iter()
                .map(|(dir, entries)| (PathBuf::from(dir), entries.iter().map(|(name, kind)| Ok(Entry { path: Path::new(dir).join(name), kind: *kind })).collect()))
                .collect();
            Tree { folders, fails: RefCell::default(), reads: RefCell::default() }
        }

        fn failing(self, dir: &str, kinds: &[io::ErrorKind]) -> Tree {
            self.fails.borrow_mut().insert(PathBuf::from(dir), kinds.to_vec());
            self
        }

        fn read(&self, dir: &Path) -> io::Result<Vec<io::Result<Entry>>> {
            *self.reads.borrow_mut().entry(dir.to_owned()).or_default() += 1;
            if let Some(kinds) = self.fails.borrow_mut().get_mut(dir).filter(|kinds| !kinds.is_empty()) {
                return Err(io::Error::from(kinds.remove(0)));
            }
            let entries = self.folders.get(dir).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            Ok(entries.iter().map(|entry| entry.as_ref().cloned().map_err(|err| io::Error::new(err.kind(), err.to_string()))).collect())
        }

        fn reads_of(&self, dir: &str) -> usize {
            self.reads.borrow().get(Path::new(dir)).copied().unwrap_or(0)
        }
    }

    fn names(walked: &Walked) -> Vec<String> {
        let mut names: Vec<String> = walked.entries.iter().map(|entry| entry.path.display().to_string()).collect();
        names.sort();
        names
    }

    fn sample() -> Tree {
        Tree::new(&[
            ("/r", &[("a", EntryKind::Folder), ("b", EntryKind::Folder), ("top.jsonl", EntryKind::File)]),
            ("/r/a", &[("one.jsonl", EntryKind::File)]),
            ("/r/b", &[("two.jsonl", EntryKind::File), ("link", EntryKind::Other)]),
        ])
    }

    #[test]
    fn a_walk_finds_every_entry_but_folders() {
        let tree = sample();
        let walked = walk(Path::new("/r"), &|dir| tree.read(dir)).unwrap();
        assert_eq!(names(&walked), ["/r/a/one.jsonl", "/r/b/link", "/r/b/two.jsonl", "/r/top.jsonl"]);
        assert!(walked.unreadable.is_empty());
    }

    /// An interrupted read (EINTR) below the root is read again once; a
    /// second interruption counts the folder as unreadable, and the walk
    /// goes on.
    #[test]
    fn an_interrupted_folder_is_read_again_once_then_counted() {
        let tree = sample().failing("/r/a", &[io::ErrorKind::Interrupted]);
        let walked = walk(Path::new("/r"), &|dir| tree.read(dir)).unwrap();
        assert_eq!(tree.reads_of("/r/a"), 2);
        assert!(names(&walked).contains(&"/r/a/one.jsonl".to_owned()));
        assert!(walked.unreadable.is_empty());

        let tree = sample().failing("/r/a", &[io::ErrorKind::Interrupted, io::ErrorKind::Interrupted]);
        let walked = walk(Path::new("/r"), &|dir| tree.read(dir)).unwrap();
        assert_eq!(tree.reads_of("/r/a"), 2, "once more, not again and again");
        assert_eq!(walked.unreadable.len(), 1);
        assert_eq!(walked.unreadable[0].0, PathBuf::from("/r/a"));
        assert!(names(&walked).contains(&"/r/b/two.jsonl".to_owned()), "the rest is walked");

        // Refused outright: not tried again.
        let tree = sample().failing("/r/b", &[io::ErrorKind::PermissionDenied]);
        let walked = walk(Path::new("/r"), &|dir| tree.read(dir)).unwrap();
        assert_eq!(tree.reads_of("/r/b"), 1);
        assert_eq!(walked.unreadable.iter().map(|(dir, _)| dir.clone()).collect::<Vec<_>>(), [PathBuf::from("/r/b")]);
    }

    /// A walk told to stop lists no folder still waiting, and is an error; a
    /// folder whose own listing timed out is counted, and the walk goes on.
    #[test]
    fn a_walk_told_to_stop_lists_no_more_folders() {
        let tree = sample();
        let listed = || tree.reads.borrow().values().sum::<usize>();
        let err = walk_until(Path::new("/r"), &|dir| tree.read(dir), &|| listed() == 2).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert_eq!(listed(), 2, "the root and one of its two folders");

        let tree = sample().failing("/r/b", &[io::ErrorKind::TimedOut]);
        let walked = walk(Path::new("/r"), &|dir| tree.read(dir)).unwrap();
        assert_eq!(walked.unreadable.iter().map(|(dir, _)| dir.clone()).collect::<Vec<_>>(), [PathBuf::from("/r/b")]);
        assert_eq!(names(&walked), ["/r/a/one.jsonl", "/r/top.jsonl"]);
    }

    /// The root not read is an error, whatever the error, after one more
    /// try where it was interrupted.
    #[test]
    fn the_root_not_read_is_an_error() {
        for kinds in [vec![io::ErrorKind::Interrupted, io::ErrorKind::Interrupted], vec![io::ErrorKind::PermissionDenied], vec![io::ErrorKind::Other]] {
            let tree = sample().failing("/r", &kinds);
            let err = walk(Path::new("/r"), &|dir| tree.read(dir)).unwrap_err();
            assert_eq!(err.kind(), *kinds.last().unwrap());
        }
        let tree = sample().failing("/r", &[io::ErrorKind::Interrupted]);
        assert_eq!(names(&walk(Path::new("/r"), &|dir| tree.read(dir)).unwrap()).len(), 4, "read the second time");
    }

    /// An entry whose kind could not be read (an error in the listing) is
    /// counted, named by its folder; one interrupted has the folder read
    /// again first.
    #[test]
    fn an_entry_not_read_is_counted_and_an_interrupted_one_read_again() {
        let mut tree = sample();
        tree.folders.get_mut(Path::new("/r/b")).unwrap().push(Err(io::Error::new(io::ErrorKind::PermissionDenied, "/r/b/locked: Operation not permitted")));
        let walked = walk(Path::new("/r"), &|dir| tree.read(dir)).unwrap();
        assert_eq!(walked.unreadable, [(PathBuf::from("/r/b"), "/r/b/locked: Operation not permitted".to_owned())]);
        assert!(names(&walked).contains(&"/r/b/two.jsonl".to_owned()));
        assert_eq!(tree.reads_of("/r/b"), 1);

        let mut tree = sample();
        tree.folders.get_mut(Path::new("/r/a")).unwrap().push(Err(io::Error::from(io::ErrorKind::Interrupted)));
        let walked = walk(Path::new("/r"), &|dir| tree.read(dir)).unwrap();
        assert_eq!(tree.reads_of("/r/a"), 2);
        assert_eq!(walked.unreadable.len(), 1, "interrupted both times: counted");
    }

    /// The reason a folder is not read: the system's error, on macOS what
    /// lets pill-node read it, and for an interrupted read, tccd.
    #[test]
    fn a_folder_not_read_says_why_and_what_lets_pill_node_read_it() {
        let interrupted = io::Error::from_raw_os_error(4);
        assert_eq!(interrupted.kind(), io::ErrorKind::Interrupted);
        let volume = Path::new("/Volumes/A Disk/sessions");
        let why = unreadable_reason(volume, &interrupted, true);
        assert!(why.starts_with("the folder /Volumes/A Disk/sessions could not be read: "), "{why}");
        assert!(why.contains("os error 4") && why.contains("Removable Volumes") && why.contains("tccd"), "{why}");

        let refused = io::Error::from_raw_os_error(1);
        let why = unreadable_reason(Path::new("/Users/me/.claude/projects"), &refused, true);
        assert!(why.contains("Full Disk Access") && !why.contains("Removable Volumes") && !why.contains("tccd"), "{why}");
        let denied = io::Error::from_raw_os_error(13);
        assert!(unreadable_reason(Path::new("/Users/me/x"), &denied, true).contains("Full Disk Access"));

        assert!(!unreadable_reason(Path::new("/Users/me/x"), &io::Error::from(io::ErrorKind::NotFound), true).contains("Full Disk Access"));
        let elsewhere = unreadable_reason(Path::new("/home/me/sessions"), &interrupted, false);
        assert!(!elsewhere.contains("Full Disk Access") && elsewhere.contains("EINTR") && !elsewhere.contains("tccd"), "{elsewhere}");
        for host in ["Pill", "Pill Node"] {
            let why = unreadable_reason_for(host, volume, &interrupted, true);
            assert!(why.contains(&format!("On macOS, give {host} Removable Volumes")) && why.contains(&format!("did not answer whether {host} may read it")) && !why.contains("pill-node"), "{why}");
        }
        assert!(!on_a_volume(Path::new("/Volumes")) && !on_a_volume(Path::new("/Users/me")));
    }
}
