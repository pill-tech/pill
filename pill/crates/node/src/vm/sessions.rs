//! An isolated thread's harness sessions, which outlive its VM.
//!
//! A harness in a VM keeps its sessions in a folder of the VM's scratch folder,
//! which is the machine's ([`KEPT`]). A VM that stops takes its own folder with
//! it (`super::image::remove_instance`): the sessions are moved out first
//! ([`take`]), into a folder of the thread's (`<data>/vm/sessions/<thread>`), and
//! into the scratch folder of the thread's next VM as that is made ([`give`]). So
//! its harness goes on with the session it had, and not with a new one.
//!
//! - **Sessions alone.** What is moved is named here. A run's home, with its
//!   settings and its stand-in for a credential, is never kept, nor anything else
//!   the guest left beside it.
//! - **One thread's.** The folder is found by the thread's id, and in one place at
//!   a time: a VM has it, or the machine does. No VM is shared a folder of
//!   another thread's, nor this one: only its scratch folder.
//! - **Never read here.** They are the guest's own files, links among them. Each
//!   folder is renamed whole, by its name in a folder held open, and one that is
//!   a link is left where it is.
//!
//! They go with the thread ([`set_aside`] first, for a guest may have kept a great many),
//! or as it runs on its machine again (`VmManager::let_out`), and by age as any session does
//! (`crate::retention`).
//!
//! The others Pill ships keep theirs in databases, or among what is no session
//! ([`ON_DISK`]; those it does not ship lose theirs with the VM): those stay on the VM's own disk, where a database's locks and
//! shared memory work, and are copied to the scratch folder and back by a program
//! run in the guest (`disk_sessions.py`). To it ([`keep_argv`]) as a harness ends,
//! before the VM sleeps and before it stops; from it ([`restore`]) before the
//! harness first starts in a new VM. The copy stays there meanwhile: a thread
//! that goes from one harness to another and back finds both.

use std::io;
use std::path::Path;

use pill_platform::sealed_root::at::{self, Kind};
use pill_platform::storage::{OsStorage, PrivateStorage};

/// Claude Code's transcripts, by project.
pub const CLAUDE: &str = "pill-claude-projects";
/// Codex's, by day. It finds one by its thread's id with none of its databases,
/// which are the VM's own.
pub const CODEX: &str = "pill-codex-sessions";
/// Pi's. Pi tells the machine the path of each, and is asked for it by that path
/// again, so it is one on both sides (as long as the VM is the same).
pub const PI: &str = "pill-pi-sessions";

/// A harness whose sessions are on the VM's own disk.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct OnDisk {
    /// Its folder there, in `~/.pill-harness`.
    pub harness: &'static str,
    /// The folder of the scratch folder its sessions are copied to.
    pub kept: &'static str,
    /// What of its own folder is copied, files or whole folders, and nothing
    /// else: its sign-in, settings, caches and logs are beside them.
    pub paths: &'static [&'static str],
    /// The tables of its databases that hold a sign-in, by a word of their
    /// names: copied with no row, and a file of `paths` named outright then as a
    /// database or not at all. (They hold the run's stand-in alone, which is
    /// no more kept than a credential.)
    pub emptied: &'static [&'static str],
}

pub const OPENCODE: OnDisk = OnDisk {
    harness: "opencode",
    kept: "pill-opencode-sessions",
    // (What a tool said that was too long for its session is in `tool-output`.)
    paths: &["data/opencode/opencode.db", "data/opencode/tool-output"],
    // `credential` (the sign-in `guest::Serves` hands it), `env_secret`, and
    // `account`, `account_state` and `control_account` of versions before.
    emptied: &["credential", "secret", "account"],
};
/// Its index of them (`session-index.db`) it makes again.
pub const MUSE: OnDisk = OnDisk { harness: "muse", kept: "pill-muse-sessions", paths: &["data/muse/sessions"], emptied: &[] };
/// Of both its programs.
pub const ANTIGRAVITY: OnDisk = OnDisk {
    harness: "antigravity",
    kept: "pill-antigravity-sessions",
    paths: &["antigravity-cli/conversations", "antigravity-cli/brain", "antigravity-cli/annotations", "antigravity-acp/conversations", "antigravity-acp/brain"],
    emptied: &[],
};
/// Its scans and their history. (Its threads are Codex's, in [`CODEX`]; its
/// sign-in is in `state/codex-home`.)
pub const CODEX_SECURITY: OnDisk = OnDisk {
    harness: "codex-security",
    kept: "pill-codex-security-state",
    paths: &["state/workbench.sqlite3", "state/scans", "state/validations", "state/policies", "state/imports"],
    emptied: &[],
};

/// Every one there is.
pub const ON_DISK: [OnDisk; 4] = [OPENCODE, MUSE, ANTIGRAVITY, CODEX_SECURITY];

/// The folders of a VM's scratch folder that are kept.
pub const KEPT: [&str; 3 + ON_DISK.len()] = {
    let mut kept = [""; 3 + ON_DISK.len()];
    (kept[0], kept[1], kept[2]) = (CLAUDE, CODEX, PI);
    let mut at = 0;
    while at < ON_DISK.len() {
        kept[3 + at] = ON_DISK[at].kept;
        at += 1;
    }
    kept
};

/// What copies them in the guest. (Python is in every image: the guest has no
/// other program that copies a database in use.)
const PROGRAM: &str = include_str!("disk_sessions.py");
/// What it names a copy it set aside while the next takes its place.
const ASIDE: &str = ".pill-before-";

/// What the guest runs to copy the sessions on its disk to its scratch folder,
/// `tmp` as it sees it: those of every harness that wrote any since the last time,
/// `first`'s before the others', then the smallest. At most 1 GiB or 100,000 files
/// of each are, in at most 60 seconds once no other copy is under way: what is over
/// is as it was kept before, and the node says so. Where none of them ever ran it is
/// a shell that looks, and no more.
pub fn keep_argv(tmp: &str, first: Option<&OnDisk>) -> Vec<String> {
    let script = "[ -d \"${HOME:-/home/pill}/.pill-harness\" ] || exit 0\nexec python3 -I -c \"$@\"\n";
    let harnesses = serde_json::to_string(&ON_DISK).expect("plain data");
    ["/bin/sh", "-c", script, "pill", PROGRAM, "keep", &harnesses, tmp].into_iter().chain(first.map(|of| of.harness)).map(str::to_owned).collect()
}

/// The mark of a VM's disk that has all that was kept of `of`.
fn restored(of: &OnDisk) -> String {
    format!(".pill-harness/{}/.pill-restored", of.harness)
}

/// Whose sessions the shell `argv` copies back before it starts its harness
/// ([`restore`]): the harness that runs, where it keeps them on the VM's disk. What
/// the shell runs says so, and nothing a harness is told. (A Windows machine's Codex
/// Security is started by a shell that another starts, after that one's own two:
/// `exec::with_kept_sessions`.)
pub fn started_by(argv: &[String]) -> Option<&'static OnDisk> {
    fn script(argv: &[String]) -> Option<&String> {
        argv.get(2).filter(|_| argv[0] == "/bin/sh" && argv[1] == "-c")
    }
    let outer = script(argv)?;
    let scripts = [Some(outer), argv.get(5..).and_then(script)];
    ON_DISK.iter().find(|of| scripts.iter().flatten().any(|script| script.contains(&restored(of))))
}

/// The lines of a shell that copy what is kept of `of` in the scratch folder `tmp`
/// (as the guest sees it) to the VM's disk, before the harness starts: once for
/// each VM. The harness starts whatever comes of it, afresh at worst: what was kept
/// then stays as it is, and is asked for again as the harness next starts.
pub fn restore(of: &OnDisk, tmp: &str) -> String {
    let harnesses = serde_json::to_string(&[of]).expect("plain data");
    format!(
        "[ -e \"${{HOME:-/home/pill}}/{restored}\" ] || python3 -I -c {program} restore {harnesses} {tmp} </dev/null >&2 || echo \"pill: not every session of {harness} in the Isolated VM before this one could be taken along\" >&2\n",
        harness = of.harness,
        restored = restored(of),
        program = quoted(PROGRAM),
        harnesses = quoted(&harnesses),
        tmp = quoted(tmp),
    )
}

/// `text` as one word of a shell's.
pub fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// What a kept folder is called while a later VM's takes its place.
const BEFORE: &str = ".before-";
/// As [`BEFORE`], where one of that name would not go.
const BEFORE_TOO: &str = ".before-2-";

/// How long folders are asked to move again on Windows, which moves none while
/// anything in it is open, as a virus scanner has it for a moment: each at most so
/// long, and all of one [`take`] or [`give`] together, so that one that will not
/// move leaves the others their time, and a turn or a stop waits no longer.
#[derive(Clone, Copy)]
struct Patience {
    until: std::time::Instant,
}

impl Patience {
    const EACH: std::time::Duration = std::time::Duration::from_secs(1);
    const ALL: std::time::Duration = std::time::Duration::from_secs(3);

    fn new() -> Self {
        Self { until: std::time::Instant::now() + Self::ALL }
    }

    /// `moves` until it does, or says there is nothing to move.
    fn over(self, mut moves: impl FnMut() -> io::Result<()>) -> io::Result<()> {
        let until = self.until.min(std::time::Instant::now() + Self::EACH);
        loop {
            match moves() {
                Err(err) if err.kind() != io::ErrorKind::NotFound && std::time::Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(20)),
                moved => return moved,
            }
        }
    }
}

/// Moves the sessions in the scratch folder `tmp` of a VM that has stopped into
/// the thread's folder `store`, made if need be. How many folders were moved.
/// What was there already is of a VM before this one: it goes once the later
/// one's is there, and stays where that cannot be moved. One folder that cannot
/// be moved keeps none of the others back. It may wait ([`Patience`]).
pub fn take(tmp: &Path, store: &Path) -> io::Result<usize> {
    take_where(tmp, store, |_, _| Ok(true))
}

/// As [`take`], of a VM before the thread's last one, whose scratch folder is
/// `last` (`None`: that one is gone, and what it had is in `store`): only what
/// neither that VM nor `store` has any of. What either has is later, and stays as it
/// is. Of several such VMs, the latest is asked first.
pub fn take_missing(tmp: &Path, store: &Path, last: Option<&Path>) -> io::Result<usize> {
    // (What the last VM has that cannot be told is kept: there is no other time to.)
    let last = last.and_then(|last| open(last).unwrap_or_default());
    take_where(tmp, store, |name, patience| {
        if last.as_ref().is_some_and(|last| has(last, name).unwrap_or(false)) {
            return Ok(false);
        }
        let Some(kept) = open(store)? else { return Ok(true) };
        put_back(&kept, store, name, patience)?;
        Ok(!holds_any(&kept, name.as_ref())?)
    })
}

/// [`take`], of the folders `wanted` says.
fn take_where(tmp: &Path, store: &Path, wanted: impl Fn(&str, Patience) -> io::Result<bool>) -> io::Result<usize> {
    let Some(from) = open(tmp)? else { return Ok(0) };
    let patience = Patience::new();
    let (mut moved, mut failed) = (0, None);
    for name in KEPT {
        let taken = mend(&from, name, patience)
            .and_then(|()| Ok(holds_any(&from, name.as_ref())? && wanted(name, patience)?))
            .and_then(|takes| if takes { take_one(&from, store, name, patience) } else { Ok(false) });
        match taken {
            Ok(taken) => moved += usize::from(taken),
            Err(err) => failed = failed.or(Some(err)),
        }
    }
    // On Windows a file keeps what its old folder let in, the VM that ended
    // among them where its helper had yet to take that back: passed down anew.
    if moved > 0
        && let Err(err) = OsStorage.make_dir_private(store)
    {
        tracing::warn!(folder = %store.display(), error = %err, "who may open the harness sessions kept could not be set again");
    }
    failed.map_or(Ok(moved), Err)
}

fn take_one(from: &at::Dir, store: &Path, name: &str, patience: Patience) -> io::Result<bool> {
    OsStorage.ensure_dir_private(store)?;
    let to = open(store)?.ok_or(io::ErrorKind::NotFound)?;
    put_back(&to, store, name, patience)?;
    let mut before = format!("{BEFORE}{name}");
    if there(&to, &before)? {
        before = format!("{BEFORE_TOO}{name}");
    }
    let had = holds_any(&to, name.as_ref())?;
    if had {
        rename(&to, name, &to, &before, patience)?;
    } else {
        remove(&store.join(name))?;
    }
    if let Err(err) = rename(from, name, &to, name, patience) {
        // (What does not go back now does the next time: `put_back`.)
        if had {
            let _ = rename(&to, &before, &to, name, patience);
        }
        return Err(err);
    }
    if had && let Err(err) = remove(&store.join(&before)) {
        tracing::info!(folder = %store.display(), error = %err, "the harness sessions a later VM's replaced could not be removed yet");
    }
    Ok(true)
}

/// Puts right what a copy in the guest that was cut short left (`disk_sessions.py`):
/// where the later one had yet to come, the one it set aside is `name` again.
fn mend(from: &at::Dir, name: &str, patience: Patience) -> io::Result<()> {
    let aside = format!("{ASIDE}{name}");
    if !there(from, name)? && holds_any(from, aside.as_ref())? { rename(from, &aside, from, name, patience) } else { Ok(()) }
}

/// Whether the VM whose scratch folder is `dir` has any of `name`, if only as what
/// a copy in the guest that was cut short set aside: the guest puts that back itself.
/// An empty folder is none: a harness makes its own as it starts, and may fail before
/// it has a session.
fn has(dir: &at::Dir, name: &str) -> io::Result<bool> {
    Ok(there(dir, name)? && !is_empty(dir, name.as_ref())? || holds_any(dir, format!("{ASIDE}{name}").as_ref())?)
}

/// Puts right what a [`take`] cut short left: what it had set aside is `name`
/// again, or goes where the later one's came. One that will not go is in nobody's
/// way: it is asked again the next time, and goes with the thread's folder.
fn put_back(dir: &at::Dir, store: &Path, name: &str, patience: Patience) -> io::Result<()> {
    // The later of the two first.
    for before in [BEFORE_TOO, BEFORE].map(|before| format!("{before}{name}")) {
        if !there(dir, &before)? {
            continue;
        }
        if !there(dir, name)? {
            rename(dir, &before, dir, name, patience)?;
        } else if let Err(err) = remove(&store.join(&before)) {
            tracing::info!(folder = %store.display(), name = before, error = %err, "the harness sessions a later VM's replaced could not be removed yet");
        }
    }
    Ok(())
}

/// Moves what [`take`] kept in `store` into the scratch folder `tmp` of a VM that
/// has not booted. One that is there already stays, and what was kept with it, but
/// for an empty one, which is in the way of nothing kept. One
/// folder that cannot be moved stays too, and keeps none of the others back. It
/// may wait ([`Patience`]).
pub fn give(store: &Path, tmp: &Path) -> io::Result<usize> {
    let Some(from) = open(store)? else { return Ok(0) };
    let to = open(tmp)?.ok_or(io::ErrorKind::NotFound)?;
    let patience = Patience::new();
    let (mut moved, mut failed) = (0, None);
    for name in KEPT {
        match give_one(&from, store, &to, name, patience) {
            Ok(given) => moved += usize::from(given),
            Err(err) => failed = failed.or(Some(err)),
        }
    }
    drop(from);
    // Empty now, as a rule; else what is in it is kept.
    let _ = std::fs::remove_dir(store);
    failed.map_or(Ok(moved), Err)
}

fn give_one(from: &at::Dir, store: &Path, to: &at::Dir, name: &str, patience: Patience) -> io::Result<bool> {
    put_back(from, store, name, patience)?;
    if !holds_any(from, name.as_ref())? || has(to, name)? {
        return Ok(false);
    }
    // Empty, then (`has`): Windows moves no folder over another. (Should anything be
    // in it by now, it stays.)
    if there(to, name)? {
        let removes = || at::remove_empty_in(to, name.as_ref());
        match if cfg!(windows) { patience.over(removes) } else { removes() } {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
    }
    rename(from, name, to, name, patience).map(|()| true)
}

/// Renames a folder, by its name in folders held open.
fn rename(from: &at::Dir, name: &str, to: &at::Dir, new: &str, patience: Patience) -> io::Result<()> {
    let moves = || at::rename_between(from, name.as_ref(), to, new.as_ref());
    if cfg!(windows) { patience.over(moves) } else { moves() }
}

fn there(dir: &at::Dir, name: &str) -> io::Result<bool> {
    match at::stat(dir, name.as_ref()) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

/// Removes a folder of kept sessions, or whatever is at its name; that there is
/// none is no error. A link goes as a link.
pub fn remove(at: &Path) -> io::Result<()> {
    at::remove_tree(at)
}

/// Moves a thread's folder `store` into the folder `going`, made if need be, under a name no
/// other has: at once, however much is in it, and what the thread keeps from then on is none
/// of it. That there is none is no error. Both are to be on one disk.
pub fn set_aside(store: &Path, going: &Path) -> io::Result<()> {
    let (Some(parent), Some(name)) = (store.parent(), store.file_name()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a folder of the node's"));
    };
    let gone = |err: &io::Error| err.kind() == io::ErrorKind::NotFound;
    let from = match at::open_path(parent) {
        Err(err) if gone(&err) => return Ok(()),
        opened => opened?,
    };
    match at::stat(&from, name) {
        Err(err) if gone(&err) => return Ok(()),
        there => there?,
    };
    OsStorage.ensure_dir_private(going)?;
    let to = open(going)?.ok_or(io::ErrorKind::NotFound)?;
    at::rename_between(&from, name, &to, uuid::Uuid::new_v4().simple().to_string().as_ref())
}

/// Removes all that was [`set_aside`] in `going`: one that will not go keeps none of the
/// others back.
pub fn remove_set_aside(going: &Path) -> io::Result<()> {
    open(going)?.map_or(Ok(()), |going| at::empty_in(&going))
}

/// A folder of the node's own, held open: `None` where there is none. Never
/// through a link in its own place, but the way there is the node's and may lead
/// through one: the node's folder may be a link to where it is kept.
fn open(dir: &Path) -> io::Result<Option<at::Dir>> {
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a folder of the node's"));
    };
    match at::open_path(parent).and_then(|parent| at::open_dir(&parent, name)) {
        Ok(dir) => Ok(Some(dir)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Whether `name` in `dir` is a folder, itself and not where a link leads, with
/// anything in it.
fn holds_any(dir: &at::Dir, name: &std::ffi::OsStr) -> io::Result<bool> {
    Ok(is_folder(dir, name)? && !is_empty(dir, name)?)
}

/// Whether `name` in `dir` is a folder, as in [`holds_any`], with nothing in it.
fn is_empty(dir: &at::Dir, name: &std::ffi::OsStr) -> io::Result<bool> {
    // One that cannot be looked in, or listed (a guest may put more in it than
    // `names` lists), is not empty.
    Ok(is_folder(dir, name)? && at::open_dir(dir, name).and_then(|dir| at::names(&dir)).is_ok_and(|names| names.is_empty()))
}

fn is_folder(dir: &at::Dir, name: &std::ffi::OsStr) -> io::Result<bool> {
    match at::stat(dir, name) {
        Ok(stat) => Ok(stat.kind == Kind::Dir),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = remove(&self.0);
        }
    }

    /// A VM's scratch folder, and where its thread's sessions are kept.
    fn scratch() -> (Scratch, PathBuf, PathBuf) {
        let at = std::env::temp_dir().join(format!("pill-vm-sessions-{}", uuid::Uuid::new_v4().simple()));
        let (tmp, store) = (at.join("tmp"), at.join("sessions").join("thr_1"));
        std::fs::create_dir_all(&tmp).unwrap();
        (Scratch(at), tmp, store)
    }

    fn write(at: PathBuf, text: &str) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn sessions_go_from_one_vm_to_the_next_and_nothing_else_does() {
        let (_scratch, tmp, store) = scratch();
        assert_eq!((take(&tmp, &store).unwrap(), store.exists()), (0, false), "nothing to keep");
        assert_eq!(take(&tmp.join("gone"), &store).unwrap(), 0);
        write(tmp.join(CLAUDE).join("-w/s.jsonl"), "one");
        write(tmp.join(CODEX).join("2026/12/24/r.jsonl"), "two");
        // None in it: not worth a place.
        std::fs::create_dir(tmp.join(PI)).unwrap();
        write(tmp.join("pill-codex-home-1/config.toml"), "a stand-in's");
        write(tmp.join("notes.txt"), "the agent's");
        assert_eq!(take(&tmp, &store).unwrap(), 2);
        assert_eq!(names(&store), [CLAUDE, CODEX]);
        assert_eq!(names(&tmp), ["notes.txt", "pill-codex-home-1", PI]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&store).unwrap().permissions().mode() & 0o777, 0o700);
        }
        let next = tmp.with_file_name("next");
        std::fs::create_dir(&next).unwrap();
        assert_eq!(give(&store, &next).unwrap(), 2);
        assert!(!store.exists(), "in one place at a time");
        assert_eq!(std::fs::read_to_string(next.join(CLAUDE).join("-w/s.jsonl")).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(next.join(CODEX).join("2026/12/24/r.jsonl")).unwrap(), "two");
        assert_eq!(give(&store, &next).unwrap(), 0);
    }

    /// Set aside whole, under a name of its own each time, and gone after with what leads out
    /// of it left where it is: neither goes through a link.
    #[test]
    fn a_threads_sessions_are_set_aside_and_go_after() {
        let (scratch, _, store) = scratch();
        let going = scratch.0.join("going");
        set_aside(&store, &going).unwrap();
        remove_set_aside(&going).unwrap();
        assert!(!going.exists(), "there is none");
        for said in ["one", "two"] {
            write(store.join(CLAUDE).join("s.jsonl"), said);
            set_aside(&store, &going).unwrap();
            assert!(!store.exists());
        }
        let mut said: Vec<String> = names(&going).iter().map(|name| std::fs::read_to_string(going.join(name).join(CLAUDE).join("s.jsonl")).unwrap()).collect();
        said.sort();
        assert_eq!(said, ["one", "two"]);
        write(scratch.0.join("outside/s.jsonl"), "the host's");
        #[cfg(unix)]
        std::os::unix::fs::symlink(scratch.0.join("outside"), going.join("out")).unwrap();
        remove_set_aside(&going).unwrap();
        assert!(names(&going).is_empty());
        #[cfg(unix)]
        {
            let link = scratch.0.join("link");
            std::os::unix::fs::symlink(scratch.0.join("outside"), &link).unwrap();
            write(store.join(CLAUDE).join("s.jsonl"), "three");
            assert!(set_aside(&store, &link).is_err() && remove_set_aside(&link).is_err());
            assert_eq!(names(&store), [CLAUDE]);
        }
        assert_eq!(names(&scratch.0.join("outside")), ["s.jsonl"]);
    }

    /// Kept twice with no VM given them between: the later VM's are the thread's,
    /// and one that had none takes nothing away.
    #[test]
    fn the_later_vms_sessions_stay() {
        let (_scratch, tmp, store) = scratch();
        write(store.join(CLAUDE).join("before.jsonl"), "x");
        write(store.join(CODEX).join("before.jsonl"), "x");
        write(tmp.join(CLAUDE).join("after.jsonl"), "x");
        std::fs::create_dir(tmp.join(CODEX)).unwrap();
        assert_eq!(take(&tmp, &store).unwrap(), 1);
        assert_eq!(names(&store.join(CLAUDE)), ["after.jsonl"]);
        assert_eq!(names(&store.join(CODEX)), ["before.jsonl"]);
        // A VM that has some already keeps its own, and is given what it has none of.
        write(tmp.join(CLAUDE).join("its-own.jsonl"), "x");
        assert_eq!(give(&store, &tmp).unwrap(), 1);
        assert_eq!((names(&tmp.join(CODEX)), names(&store)), (vec!["before.jsonl".to_owned()], vec![CLAUDE.to_owned()]));
        assert_eq!((names(&tmp.join(CLAUDE)), names(&store.join(CLAUDE))), (vec!["its-own.jsonl".to_owned()], vec!["after.jsonl".to_owned()]));
    }

    /// Of a VM before the last one, only what nobody has is taken: what is kept, whole
    /// or set aside by a take cut short, and what the last VM has, whole or set aside by
    /// a copy cut short, are all later.
    #[test]
    fn an_earlier_vms_sessions_take_nobodys_place() {
        let (_scratch, tmp, store) = scratch();
        let last = tmp.with_file_name("last");
        let (kept, before) = (OPENCODE.kept, format!("{BEFORE}{PI}"));
        let aside = format!("{ASIDE}{}", MUSE.kept);
        for name in [CLAUDE, CODEX, PI, MUSE.kept] {
            write(tmp.join(name).join("earlier.jsonl"), "x");
        }
        // Its own copy was cut short: that is what it has.
        write(tmp.join(format!("{ASIDE}{kept}")).join("earlier.db"), "x");
        write(store.join(CLAUDE).join("kept.jsonl"), "x");
        write(store.join(&before).join("kept.jsonl"), "x");
        write(last.join(CODEX).join("last.jsonl"), "x");
        write(last.join(&aside).join("last.jsonl"), "x");
        assert_eq!(take_missing(&tmp, &store, Some(&last)).unwrap(), 1);
        assert_eq!(names(&store), { let mut all = [CLAUDE, PI, kept]; all.sort(); all });
        assert_eq!([CLAUDE, PI, kept].map(|name| names(&store.join(name))), [["kept.jsonl"], ["kept.jsonl"], ["earlier.db"]]);
        // The last one is given what it has none of, and keeps what is its own.
        assert_eq!(give(&store, &last).unwrap(), 3);
        assert_eq!((names(&last.join(CODEX)), last.join(MUSE.kept).exists(), names(&last.join(&aside))), (vec!["last.jsonl".to_owned()], false, vec!["last.jsonl".to_owned()]));
        assert!(!store.exists());
        // With no folder of the last one's to look in, all that is not kept is taken.
        write(store.join(CLAUDE).join("kept.jsonl"), "x");
        assert_eq!(take_missing(&tmp, &store, Some(&last.join("gone"))).unwrap(), 3);
        assert_eq!([CLAUDE, CODEX, PI, MUSE.kept].map(|name| names(&store.join(name))), [["kept.jsonl"], ["earlier.jsonl"], ["earlier.jsonl"], ["earlier.jsonl"]]);
    }

    /// A harness that failed as it started leaves its folder empty: that is no session,
    /// and in the way of none, whether an earlier VM's or one kept.
    #[test]
    fn an_empty_folder_of_the_last_vms_takes_no_sessions_place() {
        let (_scratch, tmp, store) = scratch();
        let last = tmp.with_file_name("last");
        for name in [CLAUDE, CODEX] {
            std::fs::create_dir_all(last.join(name)).unwrap();
        }
        write(last.join(PI), "no folder");
        write(tmp.join(CLAUDE).join("earlier.jsonl"), "x");
        write(tmp.join(PI).join("earlier.jsonl"), "x");
        write(store.join(CODEX).join("kept.jsonl"), "x");
        assert_eq!(take_missing(&tmp, &store, Some(&last)).unwrap(), 1);
        assert_eq!(give(&store, &last).unwrap(), 2);
        assert_eq!([CLAUDE, CODEX].map(|name| names(&last.join(name))), [["earlier.jsonl"], ["kept.jsonl"]]);
        // What is no folder is not told to be empty: it stays.
        assert_eq!(std::fs::read_to_string(last.join(PI)).unwrap(), "no folder");
        assert!(!store.exists());
        // Nor is one empty that a copy cut short set the sessions of aside.
        std::fs::create_dir(last.join(MUSE.kept)).unwrap();
        write(last.join(format!("{ASIDE}{}", MUSE.kept)).join("last.jsonl"), "x");
        write(store.join(MUSE.kept).join("kept.jsonl"), "x");
        assert_eq!(give(&store, &last).unwrap(), 0);
        assert!(names(&last.join(MUSE.kept)).is_empty() && store.join(MUSE.kept).join("kept.jsonl").exists());
    }

    /// A take that fails or is cut short loses neither VM's: what was kept is
    /// there again, and the later one's still where it was.
    #[test]
    fn a_take_that_does_not_end_loses_nothing() {
        let (_scratch, tmp, store) = scratch();
        write(store.join(CODEX).join("before.jsonl"), "x");
        let to = open(&store).unwrap().unwrap();
        // The later one's is gone as it is to be moved.
        let from = open(&tmp).unwrap().unwrap();
        assert!(take_one(&from, &store, CODEX, Patience::new()).is_err());
        assert_eq!((names(&store), names(&store.join(CODEX))), (vec![CODEX.to_owned()], vec!["before.jsonl".to_owned()]));
        // Ended between the two moves: put back for the next VM.
        let aside = format!("{BEFORE}{CODEX}");
        rename(&to, CODEX, &to, &aside, Patience::new()).unwrap();
        assert_eq!(give(&store, &tmp).unwrap(), 1);
        assert_eq!(names(&tmp.join(CODEX)), ["before.jsonl"]);
        assert!(!store.exists());
        // Ended after them: the later one's stays.
        write(store.join(&aside).join("before.jsonl"), "x");
        write(store.join(CODEX).join("after.jsonl"), "x");
        std::fs::remove_dir_all(tmp.join(CODEX)).unwrap();
        assert_eq!(give(&store, &tmp).unwrap(), 1);
        assert_eq!(names(&tmp.join(CODEX)), ["after.jsonl"]);
        assert!(!store.exists());
    }

    /// What was replaced and will not go is in nobody's way, and where a take was
    /// cut short twice, the later of the two is put back.
    #[test]
    fn what_a_take_set_aside_and_will_not_go_stays_out_of_the_way() {
        let (scratch, tmp, store) = scratch();
        let (before, too) = (format!("{BEFORE}{CODEX}"), format!("{BEFORE_TOO}{CODEX}"));
        write(store.join(&before).join("first.jsonl"), "x");
        write(store.join(CODEX).join("now.jsonl"), "x");
        let dir = open(&store).unwrap().unwrap();
        // Asked to go by a path that leads nowhere: as good as one held open.
        let file = scratch.0.join("file");
        std::fs::write(&file, "").unwrap();
        assert!(remove(&file.join(&before)).is_err());
        put_back(&dir, &file, CODEX, Patience::new()).unwrap();
        assert_eq!(names(&store), [before.clone(), CODEX.to_owned()]);
        // Nor is it where it can go.
        put_back(&dir, &store, CODEX, Patience::new()).unwrap();
        assert_eq!(names(&store), [CODEX]);
        write(store.join(&before).join("first.jsonl"), "x");
        std::fs::rename(store.join(CODEX), store.join(&too)).unwrap();
        drop(dir);
        assert_eq!(give(&store, &tmp).unwrap(), 1);
        assert_eq!(names(&tmp.join(CODEX)), ["now.jsonl"]);
        assert!(!store.exists());
    }

    /// As a program that still has a file of it open keeps it there.
    #[cfg(windows)]
    #[test]
    fn a_take_goes_on_beside_what_a_program_still_has_open() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_scratch, tmp, store) = scratch();
        let before = format!("{BEFORE}{CODEX}");
        write(store.join(&before).join("held.jsonl"), "x");
        write(store.join(CODEX).join("earlier.jsonl"), "x");
        write(tmp.join(CODEX).join("later.jsonl"), "x");
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(store.join(&before).join("held.jsonl")).unwrap();
        assert_eq!(take(&tmp, &store).unwrap(), 1);
        assert_eq!(names(&store), [before, CODEX.to_owned()]);
        assert_eq!(give(&store, &tmp).unwrap(), 1);
        assert_eq!(names(&tmp.join(CODEX)), ["later.jsonl"]);
        drop(held);
    }

    /// Each folder is asked for a while, all together for no longer than one call
    /// may take, and one that is not there is not asked for again.
    #[test]
    fn folders_that_will_not_move_are_asked_for_a_while_and_no_longer() {
        let fails = |patience: Patience, kind: io::ErrorKind| {
            let mut asked = 0;
            let began = std::time::Instant::now();
            let failed = patience.over(|| {
                asked += 1;
                Err(kind.into())
            });
            assert_eq!(failed.unwrap_err().kind(), kind);
            (asked, began.elapsed())
        };
        let (asked, took) = fails(Patience::new(), io::ErrorKind::PermissionDenied);
        assert!(asked > 1 && took >= Patience::EACH && took < Patience::ALL, "{asked} times in {took:?}");
        assert_eq!(fails(Patience { until: std::time::Instant::now() }, io::ErrorKind::PermissionDenied).0, 1, "its time is over: asked once");
        assert_eq!(fails(Patience::new(), io::ErrorKind::NotFound).0, 1);
        let mut left = 2;
        let moves = Patience::new().over(|| {
            left -= 1;
            if left == 0 { Ok(()) } else { Err(io::ErrorKind::PermissionDenied.into()) }
        });
        assert!(moves.is_ok());
    }

    /// The node's folder may be a link to where it is kept, or named from where the
    /// node runs: its VMs' sessions are kept all the same.
    #[cfg(unix)]
    #[test]
    fn sessions_are_kept_in_a_data_folder_behind_a_link() {
        let (scratch, tmp, _) = scratch();
        let data = scratch.0.with_extension("link");
        std::os::unix::fs::symlink(&scratch.0, &data).unwrap();
        write(tmp.join(CLAUDE).join("s.jsonl"), "x");
        let (tmp, store) = (data.join("tmp"), data.join("sessions").join("thr_1"));
        let kept = take(&tmp, &store);
        let given = give(&store, &tmp);
        std::fs::remove_file(&data).unwrap();
        assert_eq!((kept.unwrap(), given.unwrap()), (1, 1));
        assert_eq!(names(&scratch.0.join("tmp").join(CLAUDE)), ["s.jsonl"]);
        assert!(open(Path::new("no-such-folder/tmp")).unwrap().is_none());
        assert!(open(Path::new("/")).is_err());
    }

    /// One the guest let nobody into may not be moved: the others are all the same.
    #[cfg(unix)]
    #[test]
    fn one_folder_that_cannot_be_moved_keeps_no_other_back() {
        use std::os::unix::fs::PermissionsExt;
        let (_scratch, tmp, store) = scratch();
        write(tmp.join(CLAUDE).join("s.jsonl"), "x");
        write(tmp.join(CODEX).join("r.jsonl"), "x");
        std::fs::set_permissions(tmp.join(CLAUDE), std::fs::Permissions::from_mode(0o000)).unwrap();
        let taken = take(&tmp, &store);
        // (Root looks in all the same.)
        assert!(taken.is_err() || taken.is_ok_and(|moved| moved == 2));
        assert!(store.join(CODEX).join("r.jsonl").exists());
        for at in [tmp.join(CLAUDE), store.join(CLAUDE)] {
            let _ = std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755));
        }
        // Nor on the way to the next VM: one its owner may not change moves to no
        // other folder.
        let next = tmp.with_file_name("next");
        std::fs::create_dir(&next).unwrap();
        let _ = remove(&store);
        write(store.join(CLAUDE).join("s.jsonl"), "x");
        write(store.join(CODEX).join("r.jsonl"), "x");
        std::fs::set_permissions(store.join(CLAUDE), std::fs::Permissions::from_mode(0o500)).unwrap();
        let given = give(&store, &next);
        // (Root moves it all the same.)
        assert!(given.is_err() || given.is_ok_and(|moved| moved == 2));
        assert!(next.join(CODEX).join("r.jsonl").exists());
        assert_ne!(store.join(CLAUDE).exists(), next.join(CLAUDE).exists(), "in one place, whichever");
    }

    /// What the VM's folder let in is let in no more to what was moved out of it.
    #[cfg(windows)]
    #[test]
    fn what_is_kept_lets_in_nobody_its_vms_folder_did() {
        let (_scratch, tmp, store) = scratch();
        let icacls = |args: &[&std::ffi::OsStr]| {
            let out = std::process::Command::new("icacls").args(args).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        // A package's SID that is nobody's here, as a VM's is once it has ended.
        // (`icacls` grants none it cannot look up.)
        let gone = "S-1-15-2-11-12-13-14-15-16-17";
        let grant = "$ErrorActionPreference = 'Stop'; $acl = [IO.Directory]::GetAccessControl($env:AT); $sid = New-Object System.Security.Principal.SecurityIdentifier($env:SID); $acl.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($sid, 'Modify', 'ContainerInherit, ObjectInherit', 'None', 'Allow'))); [IO.Directory]::SetAccessControl($env:AT, $acl)";
        let out = std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", grant]).env("AT", &tmp).env("SID", gone).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        write(tmp.join(CLAUDE).join("-w").join("s.jsonl"), "x");
        let file = |root: &Path| root.join(CLAUDE).join("-w").join("s.jsonl");
        assert!(icacls(&[file(&tmp).as_os_str()]).contains(gone));
        assert_eq!(take(&tmp, &store).unwrap(), 1);
        for at in [store.clone(), store.join(CLAUDE), file(&store)] {
            let said = icacls(&[at.as_os_str()]);
            assert!(!said.contains(gone), "{said}");
        }
        assert_eq!(std::fs::read_to_string(file(&store)).unwrap(), "x");
    }

    /// A guest's links lead nowhere from here: one in a folder's place is not
    /// taken for it, one inside goes along as a link, and what either names on the
    /// machine is neither moved nor removed.
    #[cfg(unix)]
    #[test]
    fn a_link_the_guest_planted_leads_nowhere() {
        use std::os::unix::fs::symlink;
        let (scratch, tmp, store) = scratch();
        let host = scratch.0.join("host");
        write(host.join("secret.jsonl"), "the host's own");
        symlink(&host, tmp.join(CLAUDE)).unwrap();
        write(tmp.join(CODEX).join("r.jsonl"), "x");
        symlink(&host, tmp.join(CODEX).join("out")).unwrap();
        assert_eq!(take(&tmp, &store).unwrap(), 1);
        assert_eq!(names(&store), [CODEX]);
        assert!(std::fs::symlink_metadata(store.join(CODEX).join("out")).unwrap().is_symlink());
        remove(&store).unwrap();
        remove(&store).unwrap();
        assert!(!store.exists());
        remove(&tmp.join(CLAUDE)).unwrap();
        assert_eq!(names(&host), ["secret.jsonl"]);
        // Nor is either folder reached through one.
        symlink(&host, &store).unwrap();
        write(tmp.join(CLAUDE).join("s.jsonl"), "x");
        assert!(take(&tmp, &store).is_err() && give(&store, &tmp).is_err());
        assert_eq!(names(&host), ["secret.jsonl"]);
    }
}

/// What the guest runs, run here by the same shell: a VM's own disk is a folder,
/// and so is the scratch folder it shares.
#[cfg(all(test, unix))]
mod disk_tests {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::path::PathBuf;
    use std::process::Command;

    use super::*;

    const SECRET: &str = "stand-in-0f6e1c3a-for-a-credential";

    struct Vm {
        at: PathBuf,
    }

    impl Drop for Vm {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.at);
        }
    }

    impl Vm {
        fn new() -> Self {
            // Its scratch folder's name is as odd as one may be.
            let at = std::env::temp_dir().join(format!("pill-vm-disk-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(at.join("home")).unwrap();
            std::fs::create_dir_all(at.join("it's shared")).unwrap();
            Self { at }
        }

        /// The thread's next VM: its disk is blank, and it is given what was kept.
        fn next(&self) -> Self {
            let next = Self::new();
            let store = next.at.join("store");
            take(&self.shared(), &store).unwrap();
            give(&store, &next.shared()).unwrap();
            next
        }

        fn shared(&self) -> PathBuf {
            self.at.join("it's shared")
        }

        fn disk(&self, of: &OnDisk) -> PathBuf {
            self.at.join("home/.pill-harness").join(of.harness)
        }

        fn kept(&self, of: &OnDisk) -> PathBuf {
            self.shared().join(of.kept)
        }

        fn run(&self, argv: &[String]) -> (bool, String) {
            // Nothing of the folder it starts in is taken for its own.
            std::fs::write(self.at.join("json.py"), "raise SystemExit('planted')").unwrap();
            let out = Command::new(&argv[0]).args(&argv[1..]).current_dir(&self.at).env("HOME", self.at.join("home")).output().unwrap();
            assert!(out.stdout.is_empty(), "its harness's own output: {}", String::from_utf8_lossy(&out.stdout));
            (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
        }

        fn keep(&self) -> (bool, String) {
            self.run(&keep_argv(self.shared().to_str().unwrap(), None))
        }

        fn keep_with(&self, change: &str) -> (bool, String) {
            self.run(&with(&keep_argv(self.shared().to_str().unwrap(), None), change))
        }

        fn restore_with(&self, of: &OnDisk, change: &str) -> String {
            let (ran, said) = self.run(&with(&["/bin/sh", "-c", &restore(of, self.shared().to_str().unwrap())].map(str::to_owned), change));
            assert!(ran, "a harness starts whatever comes of it: {said}");
            said
        }

        /// With no file of more than a few KiB written: a disk that is full, for
        /// the large ones.
        fn small_files_alone(argv: Vec<String>) -> Vec<String> {
            ["/bin/sh", "-c", "ulimit -f 8; exec \"$@\"", "pill"].into_iter().map(str::to_owned).chain(argv).collect()
        }

        fn restore_small_files_alone(&self, of: &OnDisk) -> String {
            let argv = ["/bin/sh", "-c", &restore(of, self.shared().to_str().unwrap())].map(str::to_owned).into();
            let (ran, said) = self.run(&Self::small_files_alone(argv));
            assert!(ran, "a harness starts whatever comes of it: {said}");
            said
        }

        fn restore(&self, of: &OnDisk) -> String {
            let (ran, said) = self.run(&["/bin/sh", "-c", &restore(of, self.shared().to_str().unwrap())].map(str::to_owned));
            assert!(ran, "a harness starts whatever comes of it: {said}");
            said
        }
    }

    fn write(at: PathBuf, text: &str) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    /// `argv` with `change` made to its program before that runs: what fails on a
    /// machine, and on none when asked to. (It is a word of a shell's: no `'`.)
    fn with(argv: &[String], change: &str) -> Vec<String> {
        let runs = "sys.exit(main())";
        assert!(!change.contains('\'') && argv.iter().filter(|arg| arg.contains(runs)).count() == 1);
        argv.iter().map(|arg| arg.replace(runs, &format!("{change}\n{runs}"))).collect()
    }

    /// What is kept and named `name` cannot be read, the first `times` it is tried.
    fn unreadable(name: &str, times: usize) -> String {
        format!(
            "really, left = opened, [{times}]\n\
             def opened(root, place):\n\
             \x20   if left[0] and root.startswith(sys.argv[3]) and place.endswith(\"{name}\"):\n\
             \x20       left[0] -= 1\n\
             \x20       raise OSError(errno.EIO, \"a bad disk\")\n\
             \x20   return really(root, place)"
        )
    }

    fn read(at: PathBuf) -> String {
        std::fs::read_to_string(&at).unwrap_or_else(|err| panic!("{}: {err}", at.display()))
    }

    /// Every file and link below `dir`, by its place.
    fn all(dir: &Path) -> Vec<String> {
        fn into(dir: &Path, root: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten() {
                let at = entry.unwrap().path();
                if at.symlink_metadata().unwrap().is_dir() {
                    into(&at, root, found);
                } else {
                    found.push(at.strip_prefix(root).unwrap().to_str().unwrap().to_owned());
                }
            }
        }
        let mut found = Vec::new();
        into(dir, dir, &mut found);
        found.sort();
        found
    }

    fn holds(dir: &Path, text: &str) -> bool {
        all(dir).iter().any(|place| std::fs::read(dir.join(place)).is_ok_and(|bytes| bytes.windows(text.len()).any(|at| at == text.as_bytes())))
    }

    fn database(at: &Path) -> rusqlite::Connection {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        let db = rusqlite::Connection::open(at).unwrap();
        db.pragma_update(None, "journal_mode", "wal").unwrap();
        db
    }

    fn count(db: &rusqlite::Connection, table: &str) -> i64 {
        db.query_row(&format!("select count(*) from {table}"), [], |row| row.get(0)).unwrap()
    }

    /// OpenCode's store as 2.6.7 makes it, as far as this goes: its sign-in is in
    /// the one database its sessions are in.
    fn opencode(vm: &Vm) -> rusqlite::Connection {
        let db = database(&vm.disk(&OPENCODE).join("data/opencode/opencode.db"));
        db.execute_batch(
            "create table credential (id text primary key, value text not null);
             create table env_secret (id text primary key, value text not null);
             create table account (id text primary key, access_token text not null);
             create table account_state (id integer primary key, active_account_id text references account(id));
             create table control_account (email text, access_token text not null);
             create table session_v2 (id text primary key, title text);",
        )
        .unwrap();
        db
    }

    #[test]
    fn each_harnesss_sessions_go_to_the_next_vm_and_nothing_beside_them_does() {
        let vm = Vm::new();
        let sessions = [
            (&OPENCODE, "data/opencode/tool-output/tool_1"),
            (&MUSE, "data/muse/sessions/2026/12/25/s/session.jsonl"),
            (&ANTIGRAVITY, "antigravity-cli/conversations/c.meta"),
            (&ANTIGRAVITY, "antigravity-cli/brain/c/.system_generated/logs/transcript.jsonl"),
            (&ANTIGRAVITY, "antigravity-cli/annotations/c.pbtxt"),
            (&ANTIGRAVITY, "antigravity-acp/conversations/d.meta"),
            (&ANTIGRAVITY, "antigravity-acp/brain/d/plan.md"),
            (&CODEX_SECURITY, "state/scans/app/scan-1/report.md"),
            (&CODEX_SECURITY, "state/validations/app/v/result.json"),
        ];
        let beside = [
            (&OPENCODE, "data/opencode/auth.json"),
            (&OPENCODE, "data/opencode/mcp-auth.json"),
            (&OPENCODE, "data/opencode/log/opencode.log"),
            (&OPENCODE, "config/opencode/opencode.json"),
            (&OPENCODE, "cache/opencode/models.json"),
            (&OPENCODE, "state/opencode/kv.json"),
            (&MUSE, "data/muse/auth.json"),
            (&MUSE, "data/muse/settings.json"),
            (&MUSE, "data/muse/local-tracing/bootstrap/cli.log"),
            (&MUSE, "data/muse/plugins/cache/x/SKILL.md"),
            (&MUSE, "data/muse/sessions/.msp-maintenance-owner.lock"),
            (&MUSE, "state/muse/x"),
            (&MUSE, "cache/muse/x"),
            (&ANTIGRAVITY, "antigravity-acp/acp_token.json"),
            (&ANTIGRAVITY, "antigravity-acp/google_accounts.json"),
            (&ANTIGRAVITY, "antigravity-acp/settings.json"),
            (&ANTIGRAVITY, "antigravity-cli/log/acp-server.log"),
            // One that found its way in among them, too.
            (&ANTIGRAVITY, "antigravity-acp/brain/d/acp_token.json"),
            (&CODEX_SECURITY, "state/codex-home/auth.json"),
            (&CODEX_SECURITY, "state/codex-home/config.toml"),
            (&CODEX_SECURITY, "state/scan-locks/1.sqlite3"),
            (&CODEX_SECURITY, "state/completion-locks/1.lock"),
        ];
        for (of, place) in sessions {
            write(vm.disk(of).join(place), place);
        }
        for (of, place) in beside {
            write(vm.disk(of).join(place), SECRET);
        }
        let db = opencode(&vm);
        db.execute("insert into session_v2 values ('ses_1', 'kept')", []).unwrap();
        database(&vm.disk(&ANTIGRAVITY).join("antigravity-acp/conversations/d.db")).execute_batch("create table steps (x); insert into steps values (1), (2)").unwrap();
        database(&vm.disk(&CODEX_SECURITY).join("state/workbench.sqlite3")).execute_batch("create table scans (handoff_claim_token text); insert into scans values ('of no sign-in')").unwrap();
        assert_eq!(vm.keep(), (true, String::new()));
        assert!(!holds(&vm.shared(), SECRET));

        let next = vm.next();
        for of in &ON_DISK {
            assert_eq!(next.restore(of), "");
        }
        assert!(!holds(&next.at, SECRET));
        for (of, place) in sessions {
            let at = next.disk(of).join(place);
            assert_eq!(read(at.clone()), place);
            assert_eq!(at.metadata().unwrap().permissions().mode() & 0o777, 0o600, "{place}");
            assert_eq!(at.metadata().unwrap().modified().unwrap(), vm.disk(of).join(place).metadata().unwrap().modified().unwrap(), "{place}");
        }
        for (of, place) in beside {
            assert!(!next.disk(of).join(place).exists(), "{place}");
        }
        let open = |of: &OnDisk, place: &str| rusqlite::Connection::open(next.disk(of).join(place)).unwrap();
        assert_eq!(count(&open(&OPENCODE, "data/opencode/opencode.db"), "session_v2"), 1);
        assert_eq!(count(&open(&ANTIGRAVITY, "antigravity-acp/conversations/d.db"), "steps"), 2);
        assert_eq!(count(&open(&CODEX_SECURITY, "state/workbench.sqlite3"), "scans"), 1);
        // Every one the table names has its folder among those the machine moves.
        assert!(ON_DISK.iter().all(|of| KEPT.contains(&of.kept)) && KEPT.iter().all(|name| !name.is_empty()));
    }

    /// OpenCode's database, copied as OpenCode has it open and writes to it: with
    /// what is only in its log yet, in one file, and with no sign-in, not even one
    /// that was deleted from it and is in its unused pages still.
    #[test]
    fn a_database_in_use_is_copied_whole_and_without_its_sign_in() {
        let vm = Vm::new();
        let db = opencode(&vm);
        db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        let old = format!("deleted-{SECRET}");
        for (table, value) in [("credential", SECRET), ("env_secret", SECRET), ("account", SECRET), ("control_account", SECRET), ("credential", &old)] {
            db.execute(&format!("insert into {table} values (?1, ?2)"), [value, &format!(r#"{{"type":"oauth","access":"{value}"}}"#)]).unwrap();
        }
        db.execute("insert into account_state values (1, ?1)", [SECRET]).unwrap();
        db.execute("delete from credential where id = ?1", [&old]).unwrap();
        for n in 0..500 {
            db.execute("insert into session_v2 values (?1, 'said')", [format!("ses_{n}")]).unwrap();
        }
        assert!(holds(&vm.disk(&OPENCODE), SECRET) && holds(&vm.disk(&OPENCODE), &old));
        assert_eq!(vm.keep(), (true, String::new()));
        assert_eq!(all(&vm.shared()), [format!("{}/data/opencode/opencode.db", OPENCODE.kept)], "no log beside it, nor anything half made");
        assert!(!holds(&vm.shared(), SECRET));
        assert!(!all(&vm.disk(&OPENCODE)).iter().any(|place| place.starts_with(".pill-kept.db")));
        // The run's own goes on with its sign-in.
        assert_eq!((count(&db, "credential"), count(&db, "session_v2")), (1, 500));

        let next = vm.next();
        next.restore(&OPENCODE);
        let copy = rusqlite::Connection::open(next.disk(&OPENCODE).join("data/opencode/opencode.db")).unwrap();
        for table in ["credential", "env_secret", "account", "account_state", "control_account"] {
            assert_eq!(count(&copy, table), 0, "{table}");
        }
        assert_eq!(count(&copy, "session_v2"), 500);
        let said = |pragma: &str| copy.query_row(&format!("pragma {pragma}"), [], |row| row.get::<_, String>(0)).unwrap();
        assert_eq!((said("integrity_check").as_str(), said("journal_mode").as_str()), ("ok", "wal"));
    }

    /// One that cannot be read as a database cannot be rid of its sign-in.
    #[test]
    fn what_may_hold_a_sign_in_is_copied_as_a_database_or_not_at_all() {
        let vm = Vm::new();
        write(vm.disk(&OPENCODE).join("data/opencode/opencode.db"), &format!("no database: {SECRET}"));
        let (whole, said) = vm.keep();
        assert!(!whole && said.contains("opencode.db"), "{said}");
        assert_eq!(all(&vm.shared()), [""; 0]);
    }

    /// Once for each VM: what a VM's own disk has is newer than what it was given.
    #[test]
    fn a_vm_is_given_its_sessions_once() {
        let of = &MUSE;
        let place = "data/muse/sessions/s/session.jsonl";
        let vm = Vm::new();
        vm.restore(of);
        write(vm.disk(of).join(place), "one");
        assert!(vm.keep().0);
        let next = vm.next();
        next.restore(of);
        write(next.disk(of).join(place), "one, two");
        write(next.disk(of).join("data/muse/sessions/t/session.jsonl"), "another");
        // Its next run in the same VM, before any was kept again.
        next.restore(of);
        assert_eq!(read(next.disk(of).join(place)), "one, two");
        assert!(next.keep().0);
        assert_eq!(read(next.kept(of).join(place)), "one, two");
        // A VM from before its sessions were copied has its own, and nothing kept.
        let old = Vm::new();
        write(old.disk(of).join(place), "its own");
        old.restore(of);
        assert_eq!(read(old.disk(of).join(place)), "its own");
        assert!(old.keep().0);
        assert_eq!(read(old.kept(of).join(place)), "its own");
        // One that was never given what is there for it does not take its place.
        let unasked = old.next();
        write(unasked.disk(of).join(place), "a command's");
        let (whole, said) = unasked.keep();
        assert!(!whole && said.contains("never given"), "{said}");
        assert_eq!(read(unasked.kept(of).join(place)), "its own");
        // Or one copied as it slept, before its harness ever started by this node:
        // what it wrote since is not undone.
        let slept = Vm::new();
        write(slept.disk(of).join(place), "one");
        assert!(slept.keep().0);
        write(slept.disk(of).join(place), "one, two");
        slept.restore(of);
        assert_eq!(read(slept.disk(of).join(place)), "one, two");
    }

    /// OpenCode, then Muse Code in the next VM, then OpenCode again in a third.
    #[test]
    fn a_harness_that_did_not_run_in_a_vm_has_its_sessions_in_the_one_after() {
        let vm = Vm::new();
        opencode(&vm).execute("insert into session_v2 values ('ses_1', 'x')", []).unwrap();
        assert!(vm.keep().0);
        let second = vm.next();
        second.restore(&MUSE);
        write(second.disk(&MUSE).join("data/muse/sessions/s/session.jsonl"), "x");
        assert!(second.keep().0);
        let third = second.next();
        third.restore(&OPENCODE);
        assert_eq!(count(&rusqlite::Connection::open(third.disk(&OPENCODE).join("data/opencode/opencode.db")).unwrap(), "session_v2"), 1);
        assert!(third.kept(&MUSE).exists() && !third.disk(&MUSE).exists());
    }

    /// Asked at each harness's end, as its VM sleeps and as it stops: nothing is
    /// copied again that was not written since.
    #[test]
    fn what_was_not_written_since_is_not_copied_again() {
        let vm = Vm::new();
        let db = opencode(&vm);
        assert!(vm.keep().0);
        let made = || vm.kept(&OPENCODE).metadata().unwrap().ino();
        let first = made();
        assert!(vm.keep().0);
        // (To root SQLite gives the log of a database its owner anew each time it
        // opens it, which is a change. The guest runs nothing as root.)
        // SAFETY: geteuid(2) asks one number of the system.
        assert!(made() == first || unsafe { libc::geteuid() } == 0);
        let first = made();
        db.execute("insert into session_v2 values ('ses_1', 'x')", []).unwrap();
        assert!(vm.keep().0 && made() != first);
        // Of plain files alone, whoever asks.
        let plain = Vm::new();
        write(plain.disk(&MUSE).join("data/muse/sessions/s/session.jsonl"), "x");
        let made = || plain.kept(&MUSE).metadata().unwrap().ino();
        assert!(plain.keep().0);
        let first = made();
        assert!(plain.keep().0 && made() == first);
        // Unless it is not there any more.
        std::fs::remove_dir_all(vm.kept(&OPENCODE)).unwrap();
        assert!(vm.keep().0 && vm.kept(&OPENCODE).exists());
        // Where no harness ran, nothing is made at all.
        let none = Vm::new();
        assert_eq!(none.keep(), (true, String::new()));
        assert!(all(&none.shared()).is_empty() && !none.at.join("home/.pill-harness").exists());
    }

    /// A copy cut short, wherever that was, leaves the one before it, here and on
    /// the machine.
    #[test]
    fn a_copy_cut_short_loses_none_kept_before_it() {
        let of = &MUSE;
        let place = "data/muse/sessions/s/session.jsonl";
        let (aside, following) = (format!("{ASIDE}{}", of.kept), format!(".pill-next-{}", of.kept));
        let vm = Vm::new();
        write(vm.disk(of).join(place), "one");
        assert!(vm.keep().0);
        // Half of the next is there.
        write(vm.shared().join(&following).join(place), "o");
        let next = vm.next();
        assert_eq!(names(&next.shared()), [of.kept]);
        // It had set the one before aside.
        std::fs::rename(vm.shared().join(of.kept), vm.shared().join(&aside)).unwrap_err();
        write(vm.kept(of).join(place), "one");
        std::fs::rename(vm.kept(of), vm.shared().join(&aside)).unwrap();
        let given = vm.next();
        assert_eq!(read(given.kept(of).join(place)), "one", "put back by the machine");
        std::fs::rename(given.kept(of), given.shared().join(&aside)).unwrap();
        given.restore(of);
        assert_eq!(read(given.disk(of).join(place)), "one", "and by the guest");
        // The later one is there already: the one before goes.
        write(given.shared().join(&aside).join(place), "older");
        write(given.disk(of).join(place), "one, two");
        assert!(given.keep().0);
        assert_eq!((names(&given.shared()), read(given.kept(of).join(place))), (vec![of.kept.to_owned()], "one, two".to_owned()));
        // A VM whose own were not all there yet as it stopped keeps what it was given.
        let cut = given.next();
        write(cut.disk(of).join(".pill-restoring").join(place), "on");
        let (whole, said) = cut.keep();
        assert!(!whole && said.contains("not all in this VM yet"), "and says so: {said}");
        assert_eq!(read(cut.kept(of).join(place)), "one, two");
        cut.restore(of);
        assert_eq!(read(cut.disk(of).join(place)), "one, two");
        assert!(!cut.disk(of).join(".pill-restoring").exists());
        // Nor is one given the first of its folders and not yet the next kept in
        // place of all of them.
        let (cli, acp) = ("antigravity-cli/brain/c/plan.md", "antigravity-acp/brain/d/plan.md");
        let both = Vm::new();
        write(both.disk(&ANTIGRAVITY).join(cli), "c");
        write(both.disk(&ANTIGRAVITY).join(acp), "d");
        assert!(both.keep().0);
        let half = both.next();
        write(half.disk(&ANTIGRAVITY).join(cli), "c");
        std::fs::create_dir(half.disk(&ANTIGRAVITY).join(".pill-restoring")).unwrap();
        assert!(!half.keep().0);
        assert_eq!(all(&half.kept(&ANTIGRAVITY)), [acp, cli]);
        half.restore(&ANTIGRAVITY);
        assert_eq!((read(half.disk(&ANTIGRAVITY).join(cli)), read(half.disk(&ANTIGRAVITY).join(acp))), ("c".to_owned(), "d".to_owned()));
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    /// One database that cannot be read keeps none of the others back, and is as it
    /// was kept before.
    #[test]
    fn one_that_cannot_be_copied_is_as_it_was_kept_before() {
        let vm = Vm::new();
        let at = |name: &str| format!("antigravity-cli/conversations/{name}.db");
        for name in ["a", "b"] {
            database(&vm.disk(&ANTIGRAVITY).join(at(name))).execute_batch("create table steps (x); insert into steps values (1)").unwrap();
        }
        assert!(vm.keep().0);
        std::fs::write(vm.disk(&ANTIGRAVITY).join(at("a")), [b"SQLite format 3\0".as_slice(), &[0xff; 4096]].concat()).unwrap();
        database(&vm.disk(&ANTIGRAVITY).join(at("b"))).execute_batch("insert into steps values (2)").unwrap();
        let (whole, said) = vm.keep();
        assert!(!whole && said.contains(&at("a")), "{said}");
        for (name, steps) in [("a", 1), ("b", 2)] {
            assert_eq!(count(&rusqlite::Connection::open(vm.kept(&ANTIGRAVITY).join(at(name))).unwrap(), "steps"), steps, "{name}");
        }
        // Tried again, however little was written since.
        assert!(!vm.keep().0);
    }

    /// No link is followed, from the VM's disk or back to it, nor where a kept
    /// folder should be; and nothing but files and folders is copied.
    #[test]
    fn a_link_in_a_vm_leads_nowhere() {
        let vm = Vm::new();
        let host = vm.at.join("host");
        write(host.join("sessions/x.jsonl"), SECRET);
        let sessions = vm.disk(&MUSE).join("data/muse/sessions");
        write(sessions.join("s/session.jsonl"), "x");
        symlink(host.join("sessions/x.jsonl"), sessions.join("s/file")).unwrap();
        symlink(host.join("sessions"), sessions.join("s/folder")).unwrap();
        assert!(Command::new("mkfifo").arg(sessions.join("s/pipe")).status().unwrap().success());
        // On the way to them.
        std::fs::create_dir_all(vm.disk(&ANTIGRAVITY).join("antigravity-acp")).unwrap();
        symlink(&host, vm.disk(&ANTIGRAVITY).join("antigravity-cli")).unwrap();
        symlink(host.join("sessions"), vm.disk(&ANTIGRAVITY).join("antigravity-acp/brain")).unwrap();
        write(host.join("brain/x"), SECRET);
        assert_eq!(vm.keep(), (true, String::new()));
        assert_eq!(all(&vm.shared()), [format!("{}/data/muse/sessions/s/session.jsonl", MUSE.kept)]);

        // Where the kept folder should be: neither written through nor replaced.
        let planted = Vm::new();
        write(planted.disk(&MUSE).join("data/muse/sessions/s/session.jsonl"), "x");
        symlink(&host, planted.kept(&MUSE)).unwrap();
        assert!(!planted.keep().0);
        assert!(planted.kept(&MUSE).symlink_metadata().unwrap().is_symlink());
        assert_eq!(all(&host), ["brain/x", "sessions/x.jsonl"]);
        // Nor read through, there or below.
        let other = Vm::new();
        symlink(&host, other.kept(&MUSE)).unwrap();
        std::fs::create_dir_all(other.kept(&ANTIGRAVITY)).unwrap();
        symlink(&host, other.kept(&ANTIGRAVITY).join("antigravity-cli")).unwrap();
        other.restore(&MUSE);
        other.restore(&ANTIGRAVITY);
        assert!(!holds(&other.at.join("home"), SECRET));
    }

    /// What is kept as a harness's file, in `at` of `vm`'s kept folder.
    fn in_kept(vm: &Vm, of: &OnDisk, at: &str) -> Option<String> {
        std::fs::read_to_string(vm.kept(of).join(at)).ok()
    }

    /// A file that could not be given back is there still, whatever the harness
    /// wrote and however often it was copied since; and so is each it had a newer
    /// one of by the time it was.
    #[test]
    fn a_restore_that_fails_for_one_file_loses_none() {
        let of = &ANTIGRAVITY;
        let (a, b, other) = ("antigravity-cli/brain/a.md", "antigravity-cli/brain/b.md", "antigravity-acp/brain/c.md");
        let large = "b".repeat(1 << 18);
        let first = Vm::new();
        for (place, text) in [(a, "a"), (b, large.as_str()), (other, "c")] {
            write(first.disk(of).join(place), text);
        }
        assert!(first.keep().0);

        let vm = first.next();
        let said = vm.restore_small_files_alone(of);
        assert!(said.contains(b) && said.contains("not every session of antigravity"), "{said}");
        // Of a folder all or nothing; the other is there.
        assert!(!vm.disk(of).join("antigravity-cli/brain").exists());
        assert_eq!(read(vm.disk(of).join(other)), "c");
        assert!(!vm.disk(of).join(".pill-restored").exists());
        // Its harness starts afresh, and ends.
        write(vm.disk(of).join(a), "a, anew");
        write(vm.disk(of).join("antigravity-cli/brain/new.md"), "new");
        write(vm.disk(of).join(other), "c, and on");
        let before = all(&vm.shared());
        let (whole, said) = vm.keep();
        assert!(!whole && said.contains("not all in this VM yet"), "{said}");
        assert_eq!((all(&vm.shared()), in_kept(&vm, of, b)), (before, Some(large.clone())));
        // Asked again as it next starts: what is missing comes, nothing newer goes.
        let said = vm.restore(of);
        assert!(said.contains("set aside"), "{said}");
        assert_eq!((read(vm.disk(of).join(a)), read(vm.disk(of).join(b)), read(vm.disk(of).join(other))), ("a, anew".to_owned(), large.clone(), "c, and on".to_owned()));
        let (whole, said) = vm.keep();
        assert!(whole && said.contains(&format!("set aside 1 of the files kept before, in .pill-aside/1: this VM has its own by those names, or could not read them ({a})")), "for the node's log: {said}");
        assert_eq!((in_kept(&vm, of, a).as_deref(), in_kept(&vm, of, b), in_kept(&vm, of, other).as_deref()), (Some("a, anew"), Some(large), Some("c, and on")));
        // The one it had a newer of, and not the one it had been given and went on with.
        let aside = |vm: &Vm| all(&vm.kept(of).join(".pill-aside"));
        assert_eq!((aside(&vm), in_kept(&vm, of, &format!(".pill-aside/1/{a}")).as_deref()), (vec![format!("1/{a}")], Some("a")));
        // There as long as the thread is, and never in the way.
        let next = vm.next();
        assert_eq!(next.restore(of), "");
        assert_eq!(read(next.disk(of).join(a)), "a, anew");
        write(next.disk(of).join(a), "a, once more");
        assert!(next.keep().0);
        assert_eq!((aside(&next), in_kept(&next, of, a).as_deref()), (vec![format!("1/{a}")], Some("a, once more")));
    }

    /// Cut short, its harness makes a new database where the old one was to be: the
    /// old is not copied over by it, and both are there in the end.
    #[test]
    fn a_restore_cut_short_loses_no_database_to_the_one_made_since() {
        let place = "data/opencode/opencode.db";
        let first = Vm::new();
        let db = opencode(&first);
        db.execute("insert into credential values ('x', ?1)", [SECRET]).unwrap();
        for n in 0..400 {
            db.execute("insert into session_v2 values (?1, 'said')", [format!("ses_{n}")]).unwrap();
        }
        assert!(first.keep().0);
        let vm = first.next();
        // As a kill leaves it, part of the copy there.
        write(vm.disk(&OPENCODE).join(".pill-restoring").join(place), "half");
        let fresh = opencode(&vm);
        fresh.execute("insert into session_v2 values ('ses_new', 'x')", []).unwrap();
        let held = |at: PathBuf| count(&rusqlite::Connection::open(at).unwrap(), "session_v2");
        assert!(!vm.keep().0);
        assert_eq!(held(vm.kept(&OPENCODE).join(place)), 400);
        vm.restore(&OPENCODE);
        assert_eq!(count(&fresh, "session_v2"), 1, "the one in use is let be");
        assert_eq!(held(vm.kept(&OPENCODE).join(place)), 400, "until this VM's is there");
        assert!(vm.keep().0);
        let aside = vm.kept(&OPENCODE).join(".pill-aside/1").join(place);
        assert_eq!((held(vm.kept(&OPENCODE).join(place)), held(aside)), (1, 400));
        assert!(!holds(&vm.shared(), SECRET));
    }

    /// One there is no room for is at no fault: it is asked for until there is, and
    /// takes up none meanwhile.
    #[test]
    fn a_file_there_is_no_room_for_is_never_set_aside() {
        let of = &MUSE;
        let (small, large) = ("data/muse/sessions/a/session.jsonl", "data/muse/sessions/b/session.jsonl");
        let text = "b".repeat(1 << 18);
        let first = Vm::new();
        write(first.disk(of).join(small), "a");
        write(first.disk(of).join(large), &text);
        assert!(first.keep().0);
        let vm = first.next();
        // Cut short once, before any of it.
        std::fs::create_dir_all(vm.disk(of).join(".pill-restoring")).unwrap();
        for _ in 0..3 {
            assert!(vm.restore_small_files_alone(of).contains(large));
            assert!(!vm.disk(of).join(".pill-restored").exists());
            assert!(!all(&vm.disk(of)).iter().any(|place| place.ends_with("session.jsonl")));
            assert!(!vm.keep().0);
        }
        assert_eq!(vm.restore(of), "");
        assert_eq!((read(vm.disk(of).join(small)).as_str(), read(vm.disk(of).join(large))), ("a", text));
        assert_eq!(vm.keep(), (true, String::new()));
        assert!(!vm.kept(of).join(".pill-aside").exists());
    }

    /// One that can never be read holds up nothing for ever: once a restore was not
    /// whole for it, and it cannot be read in the next either, it is set aside.
    #[test]
    fn a_file_that_cannot_be_read_is_set_aside() {
        let of = &MUSE;
        let (good, bad) = ("data/muse/sessions/a/session.jsonl", "data/muse/sessions/b/session.jsonl");
        let first = Vm::new();
        write(first.disk(of).join(good), "a");
        write(first.disk(of).join(bad), "b");
        assert!(first.keep().0);
        let vm = first.next();
        let never = unreadable("b/session.jsonl", 100);
        let said = vm.restore_with(of, &never);
        assert!(said.contains("a bad disk") && !said.contains("set aside"), "{said}");
        assert!(!vm.disk(of).join(".pill-restored").exists() && !vm.disk(of).join("data").exists());
        let said = vm.restore_with(of, &never);
        assert!(said.contains("could not read them: they are set aside"), "{said}");
        assert_eq!(read(vm.disk(of).join(good)), "a");
        let (whole, said) = vm.keep();
        assert!(whole && said.contains(".pill-aside/1") && said.contains(bad), "{said}");
        assert_eq!((in_kept(&vm, of, good).as_deref(), in_kept(&vm, of, bad)), (Some("a"), None));
        assert_eq!(in_kept(&vm, of, &format!(".pill-aside/1/{bad}")).as_deref(), Some("b"));
        assert!(!vm.disk(of).join(".pill-restoring").exists());
        assert_eq!(vm.keep(), (true, String::new()), "said once");
    }

    /// One that fails for a moment is tried again before its harness starts, in the
    /// first restore and in one after a restore that was cut short.
    #[test]
    fn a_file_that_cannot_be_read_once_is_there_as_its_harness_starts() {
        let of = &MUSE;
        let place = "data/muse/sessions/a/session.jsonl";
        let first = Vm::new();
        write(first.disk(of).join(place), "a");
        assert!(first.keep().0);
        for cut_short in [false, true] {
            let vm = Vm::new();
            write(vm.kept(of).join(place), "a");
            if cut_short {
                std::fs::create_dir_all(vm.disk(of).join(".pill-restoring")).unwrap();
            }
            assert_eq!(vm.restore_with(of, &unreadable("session.jsonl", 1)), "");
            assert_eq!(read(vm.disk(of).join(place)), "a");
            assert_eq!(vm.keep(), (true, String::new()));
        }
    }

    /// What is set aside is after all that was, whichever of those was removed.
    #[test]
    fn what_is_set_aside_takes_no_others_place() {
        let of = &MUSE;
        let place = "data/muse/sessions/s/session.jsonl";
        let vm = Vm::new();
        write(vm.kept(of).join(place), "kept");
        for (name, text) in [("2", "the second"), ("\u{b2}", "no number"), ("notes", "nor this")] {
            write(vm.kept(of).join(".pill-aside").join(name).join(place), text);
        }
        write(vm.disk(of).join(place), "its own");
        vm.restore(of);
        let (whole, said) = vm.keep();
        assert!(whole && said.contains(".pill-aside/3"), "{said}");
        assert_eq!(in_kept(&vm, of, place).as_deref(), Some("its own"));
        for (name, text) in [("2", "the second"), ("3", "kept"), ("\u{b2}", "no number"), ("notes", "nor this")] {
            assert_eq!(in_kept(&vm, of, &format!(".pill-aside/{name}/{place}")).as_deref(), Some(text), "{name}");
        }
    }

    /// A file of this VM's where a folder was kept stays, and what was in that is set
    /// aside: the others come, and its sessions are kept from then on.
    #[test]
    fn a_file_where_a_folder_was_kept_holds_up_nothing() {
        let of = &MUSE;
        let (clash, deep, other) = ("data/muse/sessions/s", "data/muse/sessions/s/a/session.jsonl", "data/muse/sessions/t/session.jsonl");
        for in_the_way in [clash, "data/muse/sessions"] {
            let vm = Vm::new();
            write(vm.kept(of).join(deep), "deep");
            write(vm.kept(of).join(other), "other");
            write(vm.disk(of).join(in_the_way), "a file");
            assert!(vm.restore(of).contains("set aside"));
            assert_eq!(read(vm.disk(of).join(in_the_way)), "a file");
            let (whole, said) = vm.keep();
            assert!(whole && said.contains(deep), "{said}");
            assert_eq!(in_kept(&vm, of, in_the_way).as_deref(), Some("a file"));
            assert_eq!(in_kept(&vm, of, &format!(".pill-aside/1/{deep}")).as_deref(), Some("deep"));
            let other_at = if in_the_way == clash { other.to_owned() } else { format!(".pill-aside/1/{other}") };
            assert_eq!(in_kept(&vm, of, &other_at).as_deref(), Some("other"));
        }
    }

    /// Out of time it says so, and amid whose sessions, even as SQLite waits for a
    /// file without end; and what it waits for another copy is none of its time.
    #[test]
    fn a_copy_that_is_out_of_time_says_why() {
        let of = &MUSE;
        let place = "data/muse/sessions/s/session.jsonl";
        let vm = Vm::new();
        write(vm.disk(of).join(place), "one");
        assert!(vm.keep().0);
        write(vm.disk(of).join(place), "one, two");
        let pipe = vm.at.join("pipe");
        assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        let waits = format!("MOST_SECONDS = 1\ndef copy_file(*_): sqlite3.connect(\"file:{}?mode=ro\", uri=True).execute(\"select * from sqlite_master\")", pipe.display());
        let started = std::time::Instant::now();
        let (whole, said) = vm.keep_with(&waits);
        assert!(!whole && said.contains("out of time: 1 seconds were not enough, and ended amid the sessions of muse"), "{said}");
        assert!(started.elapsed().as_secs() < 20);
        assert_eq!(in_kept(&vm, of, place).as_deref(), Some("one"));
        let next = vm.next();
        let said = next.restore_with(of, &waits);
        assert!(said.contains("out of time") && said.contains("not every session of muse"), "{said}");

        // Another has the lock, for longer than this one's own time.
        let lock = std::fs::File::options().write(true).open(vm.at.join("home/.pill-harness/.pill-sessions.lock")).unwrap();
        lock.lock().unwrap();
        let (whole, said) = vm.keep_with("WAIT_SECONDS = 1");
        assert!(!whole && said.contains("another copy of this VM's sessions did not end in 1 seconds"), "{said}");
        let kept = std::thread::scope(|scope| {
            let keeps = scope.spawn(|| vm.keep_with("MOST_SECONDS = 1"));
            std::thread::sleep(std::time::Duration::from_millis(2500));
            assert!(!keeps.is_finished());
            lock.unlock().unwrap();
            keeps.join().unwrap()
        });
        assert_eq!(kept, (true, String::new()));
        assert_eq!(in_kept(&vm, of, place).as_deref(), Some("one, two"));
    }

    /// A folder that does not move for a moment, as on a Windows machine while
    /// anything in it is open, is asked again; one that never does is soon let be,
    /// and what was kept before is there.
    #[test]
    fn a_folder_that_does_not_move_at_once_is_asked_again() {
        let of = &MUSE;
        let place = "data/muse/sessions/s/session.jsonl";
        let vm = Vm::new();
        write(vm.disk(of).join(place), "one");
        assert!(vm.keep().0);
        let held = |of_them: &str, times: usize| {
            format!(
                "moves, left = os.rename, [{times}]\n\
                 def rename(at, to):\n\
                 \x20   if left[0] and {of_them} in at:\n\
                 \x20       left[0] -= 1\n\
                 \x20       raise OSError(errno.EACCES, \"it is open\")\n\
                 \x20   return moves(at, to)\n\
                 os.rename = rename"
            )
        };
        write(vm.disk(of).join(place), "one, two");
        assert_eq!(vm.keep_with(&held("sys.argv[3]", 5)), (true, String::new()));
        assert_eq!(in_kept(&vm, of, place).as_deref(), Some("one, two"));
        write(vm.disk(of).join(place), "one, two, three");
        let started = std::time::Instant::now();
        let (whole, said) = vm.keep_with(&held("NEXT", 1_000_000));
        assert!(!whole && said.contains("it is open") && started.elapsed().as_secs() < 10, "{said}");
        assert_eq!(in_kept(&vm, of, place).as_deref(), Some("one, two"));
        assert!(vm.keep().0);
        assert_eq!((names(&vm.shared()), in_kept(&vm, of, place).as_deref()), (vec![of.kept.to_owned()], Some("one, two, three")));
    }

    /// Two older ones of two tries are both set aside, though another folder held
    /// the restore up between them.
    #[test]
    fn what_a_restore_found_older_is_known_to_the_one_after() {
        let of = &ANTIGRAVITY;
        let (cli, acp) = ("antigravity-cli/brain/a.md", "antigravity-acp/brain/b.md");
        let first = Vm::new();
        write(first.disk(of).join(cli), "kept");
        write(first.disk(of).join(acp), "kept");
        assert!(first.keep().0);
        let vm = first.next();
        write(vm.disk(of).join(cli), "newer");
        // No folder where the second is to go.
        write(vm.disk(of).join("antigravity-acp"), "in the way");
        assert!(vm.restore(of).contains("no folder"));
        std::fs::remove_file(vm.disk(of).join("antigravity-acp")).unwrap();
        vm.restore(of);
        assert_eq!((read(vm.disk(of).join(cli)), read(vm.disk(of).join(acp))), ("newer".to_owned(), "kept".to_owned()));
        assert!(vm.keep().0);
        assert_eq!(in_kept(&vm, of, &format!(".pill-aside/1/{cli}")).as_deref(), Some("kept"));
    }

    /// A write that leaves a file its size and its time is a write.
    #[test]
    fn a_write_of_the_same_size_and_time_is_copied() {
        let vm = Vm::new();
        let at = vm.disk(&CODEX_SECURITY).join("state/workbench.sqlite3");
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        let db = rusqlite::Connection::open(&at).unwrap();
        db.execute_batch("create table scans (x text); insert into scans values ('one')").unwrap();
        let kept = || rusqlite::Connection::open(vm.kept(&CODEX_SECURITY).join("state/workbench.sqlite3")).unwrap().query_row("select x from scans", [], |row| row.get::<_, String>(0)).unwrap();
        for text in ["two", "six", "ten"] {
            assert!(vm.keep().0);
            let before = at.metadata().unwrap();
            db.execute("update scans set x = ?1", [text]).unwrap();
            std::fs::File::options().write(true).open(&at).unwrap().set_modified(before.modified().unwrap()).unwrap();
            let now = at.metadata().unwrap();
            assert_eq!((now.len(), now.modified().unwrap(), now.ino()), (before.len(), before.modified().unwrap(), before.ino()));
            assert!(vm.keep().0);
            assert_eq!(kept(), text);
        }
    }

    /// A database another holds to itself is as it was kept before, soon, and the
    /// others are copied; and the harness asked for first is first, then the least.
    #[test]
    fn a_database_that_is_held_holds_up_no_other_harness() {
        let vm = Vm::new();
        let db = opencode(&vm);
        db.execute("insert into session_v2 values ('ses_1', 'x')", []).unwrap();
        assert!(vm.keep().0);
        db.execute("insert into session_v2 values ('ses_2', 'x')", []).unwrap();
        let session = "data/muse/sessions/s/session.jsonl";
        write(vm.disk(&MUSE).join(session), "one");
        db.execute_batch("pragma journal_mode = delete; begin exclusive").unwrap();
        // Ended before it lets the database be: only what came before that is there.
        let shared = vm.shared();
        let ended_early = |first| ["timeout", "-s", "KILL", "1.5"].into_iter().map(str::to_owned).chain(keep_argv(shared.to_str().unwrap(), first)).collect::<Vec<_>>();
        assert!(!vm.run(&ended_early(Some(&OPENCODE))).0);
        assert!(!vm.kept(&MUSE).exists());
        assert!(!vm.run(&ended_early(None)).0);
        assert_eq!(in_kept(&vm, &MUSE, session).as_deref(), Some("one"));
        write(vm.disk(&MUSE).join(session), "one, two");
        let started = std::time::Instant::now();
        let (whole, said) = vm.run(&keep_argv(shared.to_str().unwrap(), Some(&OPENCODE)));
        assert!(!whole && said.contains("opencode.db") && started.elapsed().as_secs() < 20, "{said}");
        assert_eq!(in_kept(&vm, &MUSE, session).as_deref(), Some("one, two"));
        assert_eq!(count(&rusqlite::Connection::open(vm.kept(&OPENCODE).join("data/opencode/opencode.db")).unwrap(), "session_v2"), 1);
        drop(db);
        assert!(vm.keep().0);
    }

    /// One that is taken in the middle of its copy, and not let go, is let be soon:
    /// SQLite's own copy waits for it without end.
    #[test]
    fn a_database_taken_in_the_middle_of_its_copy_is_let_be() {
        let vm = Vm::new();
        let place = "state/workbench.sqlite3";
        let at = vm.disk(&CODEX_SECURITY).join(place);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        let mut db = rusqlite::Connection::open(&at).unwrap();
        db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
        db.execute_batch("pragma synchronous = off; create table scans (x)").unwrap();
        assert!(vm.keep().0);
        // Of many parts, so that there is a middle.
        db.execute_batch("with recursive n(i) as (select 1 union all select i + 1 from n where i < 64) insert into scans select randomblob(1048576) from n").unwrap();
        let copy = vm.disk(&CODEX_SECURITY).join(".pill-kept.db");
        // (Again where the copy was done before it could be taken.)
        for _ in 0..5 {
            db.execute("update scans set x = randomblob(1048576) where rowid = 1", []).unwrap();
            let ended = std::sync::atomic::AtomicBool::new(false);
            let ((whole, said), took, held) = std::thread::scope(|scope| {
                let (db, copy, ended) = (&mut db, &copy, &ended);
                let taken = scope.spawn(move || {
                    while !copy.exists() && !ended.load(std::sync::atomic::Ordering::SeqCst) {
                        std::thread::sleep(std::time::Duration::from_micros(200));
                    }
                    db.execute_batch("begin exclusive").is_ok()
                });
                let started = std::time::Instant::now();
                let kept = vm.keep();
                ended.store(true, std::sync::atomic::Ordering::SeqCst);
                (kept, started.elapsed(), taken.join().unwrap())
            });
            if held {
                db.execute_batch("rollback").unwrap();
            }
            if whole {
                continue;
            }
            assert!(held && said.contains("it is in use") && took.as_secs() < 20, "{took:?}: {said}");
            assert_eq!(count(&rusqlite::Connection::open(vm.kept(&CODEX_SECURITY).join(place)).unwrap(), "scans"), 0, "as it was kept before");
            assert!(vm.keep().0, "and copied once it is let go");
            return;
        }
        panic!("never taken in the middle of a copy");
    }

    /// Only a database has parts beside it.
    #[test]
    fn a_file_named_as_a_part_of_none_is_copied() {
        let vm = Vm::new();
        for name in ["notes", "notes-journal", "alone-wal"] {
            write(vm.disk(&ANTIGRAVITY).join("antigravity-cli/brain/c").join(name), name);
        }
        assert!(vm.keep().0);
        assert_eq!(all(&vm.kept(&ANTIGRAVITY).join("antigravity-cli/brain/c")), ["alone-wal", "notes", "notes-journal"]);
    }

    /// Nothing is written through a link in the place of a folder or of the lock,
    /// nor anything but a file read.
    #[test]
    fn no_link_on_a_vms_disk_is_written_through() {
        let of = &MUSE;
        let place = "data/muse/sessions/s/session.jsonl";
        let first = Vm::new();
        write(first.disk(of).join(place), "x");
        assert!(first.keep().0);
        let vm = first.next();
        let host = vm.at.join("host");
        write(host.join("own"), "the host's");
        std::fs::create_dir_all(vm.disk(of)).unwrap();
        symlink(&host, vm.disk(of).join("data")).unwrap();
        assert!(vm.restore(of).contains("no folder"));
        assert_eq!(all(&host), ["own"]);
        assert_eq!(in_kept(&vm, of, place).as_deref(), Some("x"));
        // Nor the lock, in a VM where nothing else is amiss.
        let lock = first.at.join("home/.pill-harness/.pill-sessions.lock");
        assert!(first.keep().0);
        std::fs::remove_file(&lock).unwrap();
        symlink(host.join("own"), &lock).unwrap();
        assert!(!first.keep().0);
        assert_eq!(read(host.join("own")), "the host's");
    }

    /// The harness a launch is of is told by the shell that readies it.
    #[test]
    fn a_launch_says_whose_sessions_it_goes_on_with() {
        for of in &ON_DISK {
            let argv = ["/bin/sh", "-c", &restore(of, "/scratch"), "pill"].map(str::to_owned);
            assert_eq!(started_by(&argv).map(|of| of.harness), Some(of.harness));
        }
        assert!(started_by(&["claude", "--print"].map(str::to_owned)).is_none());
        // Nothing but what the shell runs says so: not what a harness is told.
        let told = restored(&MUSE);
        for argv in [vec!["claude", "-c", &told], vec!["/bin/sh", "-c", "exec \"$@\"", "pill", "/home", "claude", "--print", &told], vec!["/bin/sh", &told], vec!["/bin/sh"], vec![]] {
            assert!(started_by(&argv.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>()).is_none(), "{argv:?}");
        }
    }

    /// Its harness starts all the same where nothing can be copied.
    #[test]
    fn a_harness_starts_whatever_comes_of_its_sessions() {
        let vm = Vm::new();
        write(vm.at.join("home/.pill-harness"), "no folder");
        assert!(vm.restore(&MUSE).contains("not every session of muse"));
    }
}
