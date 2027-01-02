//! What is to go from `<data>/vm` once the disk it is on is back ([`super::is_away`]).
//!
//! A person may keep `<data>/vm` on another disk. A VM stopped while that is away leaves
//! its folder there (as does one a process of which outlived its stop, until that has
//! ended), and a thread removed then leaves what says that it is isolated, its
//! shell and its VMs. The hub asks for either once, so it is kept here, beside `vm` and not
//! in it, until it is done: as the node next starts with the disk there, or as it runs
//! ([`super::VmManager::remove_leftovers`]). There is no such file while nothing is owed.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use pill_platform::sealed_root::at;
use pill_platform::storage::{OsStorage, PrivateStorage};
use serde::{Deserialize, Serialize};

const FILE: &str = "vm-owed.json";

/// How often the file is asked for as the node starts, where it is there and does not read.
const READ_TRIES: u32 = 3;
const READ_AGAIN: std::time::Duration = std::time::Duration::from_millis(50);

/// A VM that was stopped, whose folder is to go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OwedVm {
    /// The thread it was of.
    pub key: String,
    /// The thread's harness sessions are still to be taken out of the folder, for its next VM.
    pub keep: bool,
    /// Of two VMs of one thread, the later has the greater.
    #[serde(default)]
    pub nth: u64,
    /// Its thread was given another VM since: what is kept of the thread may be that one's,
    /// and later than what is in this one.
    #[serde(default)]
    pub followed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// By id.
    vms: BTreeMap<String, OwedVm>,
    /// The threads removed, each to be let out.
    threads: BTreeSet<String>,
}

impl Kept {
    fn last(&self) -> u64 {
        self.vms.values().map(|vm| vm.nth).max().unwrap_or(0)
    }

    /// VM `id` of thread `key` is to go, and is the latest of the thread's. One that was to go
    /// already is where it was among them: no more is kept of it than was, and it is no less
    /// `followed`.
    fn add(&mut self, id: &str, key: &str, keep: bool, followed: bool) {
        let nth = self.last() + 1;
        if !self.vms.contains_key(id) {
            self.vms.values_mut().filter(|vm| vm.key == key).for_each(|vm| vm.followed = true);
        }
        let vm = self.vms.entry(id.to_owned()).or_insert_with(|| OwedVm { key: key.to_owned(), keep, nth, followed });
        vm.keep &= keep;
        vm.followed |= followed;
    }

    /// Thread `key` was given VM `by` after every other of its that is to go.
    fn follow(&mut self, key: &str, by: &str) {
        self.vms.iter_mut().filter(|(id, vm)| vm.key == key && *id != by).for_each(|(_, vm)| vm.followed = true);
    }
}

/// Why the file says nothing.
enum NotRead {
    /// What is there is none of a node's making: the next change is written over it.
    Unfit(String),
    /// It could not be read now, and may well be later: it is never written over before.
    NotNow(std::io::Error),
}

pub(super) struct Owed {
    data: PathBuf,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    kept: Kept,
    /// The file says what `kept` does. Not where what was there was unfit, or `kept` could
    /// not be written: the next change writes it, though it changes nothing here.
    on_disk: bool,
    /// The file could not be read yet: `kept` is what was owed since, and is added to what
    /// the file says once it reads.
    unread: bool,
    /// While it is `unread`: the threads of which nothing is kept that the file may owe.
    none_of: BTreeSet<String>,
    /// While it is `unread`: the last VM each thread was given since, by the thread's id.
    followed: BTreeMap<String, String>,
    /// How often the sessions in a VM's folder would not be taken out, by its id, and how often
    /// a removed thread was held back by what did not read, by the thread's.
    failed: BTreeMap<String, u32>,
}

impl Owed {
    pub fn load(data: &Path) -> Self {
        let owed = Self { data: data.to_owned(), now: Mutex::new(Now { unread: true, ..Now::default() }) };
        for again in 1..=READ_TRIES {
            let Err(err) = owed.read_again(&mut owed.now()) else { break };
            if again == READ_TRIES {
                tracing::warn!(error = %err, "what is to go of Isolated VMs whose disk was away could not be read yet: a thread is isolated only once it can be");
            } else {
                std::thread::sleep(READ_AGAIN);
            }
        }
        owed
    }

    fn now(&self) -> std::sync::MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What the file says: a file, come to through no link, and never waited on.
    fn read(&self) -> Result<Kept, NotRead> {
        let missing = |err: &std::io::Error| err.kind() == std::io::ErrorKind::NotFound;
        let dir = match at::open_path(&self.data) {
            Err(err) if missing(&err) => return Ok(Kept::default()),
            dir => dir.map_err(NotRead::NotNow)?,
        };
        let no_file = || NotRead::Unfit("it is no plain file".into());
        let mut file = match at::open_file(&dir, FILE.as_ref(), at::OpenFile::read().nonblocking()) {
            Err(err) if missing(&err) => return Ok(Kept::default()),
            Err(_) if at::stat(&dir, FILE.as_ref()).is_ok_and(|there| there.kind != at::Kind::File) => return Err(no_file()),
            file => file.map_err(NotRead::NotNow)?,
        };
        if at::fstat(&file).map_err(NotRead::NotNow)?.kind != at::Kind::File {
            return Err(no_file());
        }
        let mut text = Vec::new();
        file.read_to_end(&mut text).map_err(NotRead::NotNow)?;
        let mut kept: Kept = serde_json::from_slice(&text).map_err(|err| NotRead::Unfit(err.to_string()))?;
        // (Each names a folder, or a file, of the node's.)
        kept.vms.retain(|id, vm| super::sockets::only_a_name(id).is_ok() && super::is_a_threads(&vm.key));
        kept.threads.retain(|key| super::is_a_threads(key));
        Ok(kept)
    }

    /// Reads the file where it could not be yet, and adds what was owed since. An error
    /// where it still cannot be.
    fn read_again(&self, now: &mut Now) -> std::io::Result<()> {
        if !now.unread {
            return Ok(());
        }
        let (mut kept, fit) = match self.read() {
            Ok(kept) => (kept, true),
            Err(NotRead::Unfit(why)) => {
                tracing::warn!(why, "what is to go of Isolated VMs whose disk was away does not read: it may stay there");
                (Kept::default(), false)
            }
            Err(NotRead::NotNow(err)) => return Err(err),
        };
        let said = kept.clone();
        kept.vms.values_mut().filter(|vm| now.none_of.contains(&vm.key)).for_each(|vm| vm.keep = false);
        for (key, by) in std::mem::take(&mut now.followed) {
            kept.follow(&key, &by);
        }
        // As each would have been added had the file read then, in that order.
        let since = std::mem::take(&mut now.kept);
        let mut vms: Vec<_> = since.vms.into_iter().collect();
        vms.sort_by_key(|(_, vm)| vm.nth);
        for (id, vm) in vms {
            kept.add(&id, &vm.key, vm.keep, vm.followed);
        }
        kept.threads.extend(since.threads);
        now.on_disk = fit && kept == said;
        now.kept = kept;
        now.unread = false;
        now.none_of.clear();
        Ok(())
    }

    /// Reads the file where it could not be read as the node started, and writes what it does
    /// not say: what was owed meanwhile, or could not be written then.
    pub fn look_again(&self) {
        let mut now = self.now();
        if now.unread {
            if self.read_again(&mut now).is_err() {
                return;
            }
            tracing::info!("what is to go of Isolated VMs whose disk was away reads again");
        }
        if !now.on_disk && now.kept != Kept::default() {
            let written = self.write(&now.kept);
            Self::was_written(&mut now, written);
        }
    }

    /// Whether the file says what is owed now.
    fn was_written(now: &mut Now, written: std::io::Result<()>) {
        now.on_disk = written.is_ok();
        if let Err(err) = written {
            tracing::warn!(error = %err, "what is still to go of an Isolated VM could not be kept: should the node start again before it goes, it stays there");
        }
    }

    /// More is owed, or less is to be kept of it. It is so for this run of the node though
    /// that could not be written.
    fn owe(&self, change: impl FnOnce(&mut Now)) {
        let mut now = self.now();
        let read = self.read_again(&mut now);
        let before = now.kept.clone();
        change(&mut now);
        // (What is there and is none of a node's making stays while there is nothing to say.)
        if now.kept == before && (now.on_disk || now.unread || now.kept == Kept::default()) {
            return;
        }
        let written = read.and_then(|()| self.write(&now.kept));
        Self::was_written(&mut now, written);
    }

    /// Something is owed no more. It is still where that could not be written: a later start
    /// would find it owed again. So it is while the file, which may owe it, does not read.
    fn settle(&self, change: impl FnOnce(&mut Kept)) -> std::io::Result<()> {
        let mut now = self.now();
        self.read_again(&mut now)?;
        let mut kept = now.kept.clone();
        change(&mut kept);
        if now.on_disk && now.kept == kept {
            return Ok(());
        }
        self.write(&kept)?;
        (now.kept, now.on_disk) = (kept, true);
        Ok(())
    }

    /// `kept`, on disk before this returns.
    fn write(&self, kept: &Kept) -> std::io::Result<()> {
        let at = self.data.join(FILE);
        let part = at.with_extension("json.part");
        // (One a write cut short left.)
        let _ = std::fs::remove_file(&part);
        let written = OsStorage.create_file_private(&part).and_then(|mut file| file.write_all(&serde_json::to_vec(kept)?)).and_then(|()| OsStorage.replace_atomic(&part, &at));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
        } else if *kept == Kept::default() {
            // (It says that nothing is owed, should it stay.)
            let _ = std::fs::remove_file(&at);
        }
        written
    }

    /// VM `id` of thread `key` was stopped, and its folder is to go. `keep`: with its
    /// thread's harness sessions taken out first, unless it was said before that none are.
    /// Of the VMs of one thread, the last one stopped is the latest: it had no other then.
    pub fn owe_vm(&self, id: &str, key: &str, keep: bool) {
        self.owe(|now| now.kept.add(id, key, keep, false));
    }

    /// Nothing thread `key` ran in the VMs that are to go is kept.
    pub fn keep_none_of(&self, key: &str) {
        self.owe(|now| {
            if now.unread {
                now.none_of.insert(key.to_owned());
            }
            now.kept.vms.values_mut().filter(|vm| vm.key == key).for_each(|vm| vm.keep = false);
        });
    }

    /// Thread `key` was given VM `by`, or has it still, after those of its that are to go.
    /// (Where the file could not be read, `by` may be one it names, and is its thread's again.)
    pub fn followed(&self, key: &str, by: &str) {
        self.owe(|now| {
            if now.unread {
                now.followed.insert(key.to_owned(), by.to_owned());
            }
            now.kept.follow(key, by);
        });
    }

    /// The sessions in VM `id` were taken out, or are given up.
    pub fn took(&self, id: &str) {
        self.owe(|now| {
            now.failed.remove(id);
            if let Some(vm) = now.kept.vms.get_mut(id) {
                vm.keep = false;
            }
        });
    }

    /// The sessions in VM `id` would not be taken out, or removed thread `id` is held back by
    /// what does not read: how often that was so, in this run of the node.
    pub fn failed(&self, id: &str) -> u32 {
        let mut now = self.now();
        let failed = now.failed.entry(id.to_owned()).or_default();
        *failed += 1;
        *failed
    }

    pub fn vm(&self, id: &str) -> Option<OwedVm> {
        self.now().kept.vms.get(id).cloned()
    }

    /// Whether a later VM of the same thread than `vm` has sessions still to be taken out:
    /// those come first.
    pub fn waits_for_later(&self, vm: &OwedVm) -> bool {
        self.now().kept.vms.values().any(|other| other.key == vm.key && other.keep && other.nth > vm.nth)
    }

    /// The latest first.
    fn ids(&self, which: impl Fn(&OwedVm) -> bool) -> Vec<String> {
        let now = self.now();
        let mut vms: Vec<_> = now.kept.vms.iter().filter(|(_, vm)| which(vm)).collect();
        vms.sort_by_key(|(_, vm)| std::cmp::Reverse(vm.nth));
        vms.into_iter().map(|(id, _)| id.clone()).collect()
    }

    /// Every one of them, the latest of a thread's before its others.
    pub fn vm_ids(&self) -> Vec<String> {
        self.ids(|_| true)
    }

    /// Those of thread `key`, the latest first.
    pub fn vms_of(&self, key: &str) -> Vec<String> {
        self.ids(|vm| vm.key == key)
    }

    /// Whether any is thread `key`'s.
    pub fn has_vm_of(&self, key: &str) -> bool {
        self.now().kept.vms.values().any(|vm| vm.key == key)
    }

    /// The folder of VM `id` is gone, or it is a VM again.
    pub fn settle_vm(&self, id: &str) -> std::io::Result<()> {
        self.settle(|kept| {
            kept.vms.remove(id);
        })
    }

    /// Thread `key` was removed, and is to be let out.
    pub fn owe_thread(&self, key: &str) {
        self.owe(|now| {
            now.kept.threads.insert(key.to_owned());
        });
    }

    pub fn threads(&self) -> Vec<String> {
        self.now().kept.threads.iter().cloned().collect()
    }

    pub fn has_thread(&self, key: &str) -> bool {
        self.now().kept.threads.contains(key)
    }

    /// Thread `key` was let out, or is here again.
    pub fn settle_thread(&self, key: &str) -> std::io::Result<()> {
        self.settle(|kept| {
            kept.threads.remove(key);
        })?;
        self.now().failed.remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Data(PathBuf);

    impl Data {
        fn new() -> Self {
            let at = std::env::temp_dir().join(format!("pill-vm-owed-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir(&at).unwrap();
            Self(at)
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_is_owed_outlives_the_node_until_it_is_settled() {
        let data = Data::new();
        let owed = Owed::load(&data.0);
        owed.keep_none_of("thr_a");
        owed.settle_thread("thr_a").unwrap();
        assert!(!data.0.join(FILE).exists(), "nothing is owed");
        owed.owe_vm("vm-a", "thr_a", true);
        owed.owe_vm("vm-b", "thr_b", true);
        owed.owe_thread("thr_gone");
        owed.keep_none_of("thr_b");
        // (Not again, once none are to be.)
        owed.owe_vm("vm-b", "thr_b", true);
        let owed = Owed::load(&data.0);
        assert_eq!(owed.vm("vm-a"), Some(OwedVm { key: "thr_a".into(), keep: true, nth: 1, followed: false }));
        assert_eq!(owed.vm("vm-b"), Some(OwedVm { key: "thr_b".into(), keep: false, nth: 2, followed: false }));
        assert_eq!((owed.vms_of("thr_a"), owed.threads()), (vec!["vm-a".to_owned()], vec!["thr_gone".to_owned()]));
        for id in owed.vm_ids() {
            owed.settle_vm(&id).unwrap();
        }
        assert!(Owed::load(&data.0).has_thread("thr_gone"));
        owed.settle_thread("thr_gone").unwrap();
        assert_eq!(std::fs::read_dir(&data.0).unwrap().count(), 0);
    }

    /// A thread here again is settled on disk though nothing was read of it: what did not
    /// read may name it, and may read at a later start.
    #[test]
    fn what_does_not_read_is_written_over_by_the_next_change() {
        let data = Data::new();
        std::fs::write(data.0.join(FILE), "{").unwrap();
        let owed = Owed::load(&data.0);
        assert!(owed.vm_ids().is_empty() && owed.threads().is_empty());
        owed.settle_thread("thr_a").unwrap();
        assert!(!data.0.join(FILE).exists());
    }

    /// What cannot be written is owed still, whether that is more or less.
    #[test]
    fn what_cannot_be_written_is_owed_while_the_node_runs() {
        let data = Data::new();
        let owed = Owed::load(&data.0);
        owed.owe_thread("thr_a");
        // A folder with something in it is where the file is written first.
        let part = data.0.join(FILE).with_extension("json.part");
        std::fs::create_dir_all(part.join("in the way")).unwrap();
        owed.owe_thread("thr_b");
        owed.settle_thread("thr_a").unwrap_err();
        assert_eq!(owed.threads(), ["thr_a", "thr_b"]);
        assert_eq!(Owed::load(&data.0).threads(), ["thr_a"]);
        std::fs::remove_dir_all(&part).unwrap();
        owed.owe_thread("thr_b");
        assert_eq!(Owed::load(&data.0).threads(), ["thr_a", "thr_b"]);
    }

    /// Nothing outside the node's own folders is named by it.
    #[test]
    fn what_names_no_vm_or_thread_is_not_owed() {
        let data = Data::new();
        std::fs::write(data.0.join(FILE), r#"{"vms":{"../x":{"key":"thr_a","keep":true},"vm-a":{"key":"../y","keep":true}},"threads":["../z"]}"#).unwrap();
        let owed = Owed::load(&data.0);
        assert!(owed.vm_ids().is_empty() && owed.threads().is_empty());
    }

    /// Of a thread's VMs the latest comes first, whatever they are called, over a restart too.
    #[test]
    fn the_latest_of_a_threads_vms_comes_first() {
        let data = Data::new();
        let owed = Owed::load(&data.0);
        for id in ["vm-m", "vm-z", "vm-a"] {
            owed.owe_vm(id, "thr_a", true);
        }
        let owed = Owed::load(&data.0);
        owed.owe_vm("vm-k", "thr_a", true);
        assert_eq!(owed.vms_of("thr_a"), ["vm-k", "vm-a", "vm-z", "vm-m"]);
        assert_eq!(["vm-k", "vm-a", "vm-m"].map(|id| owed.vm(id).unwrap().followed), [false, true, true]);
        let waits = |id: &str| owed.waits_for_later(&owed.vm(id).unwrap());
        assert!(waits("vm-a") && !waits("vm-k"));
        owed.took("vm-k");
        assert!(!waits("vm-a") && waits("vm-m"));
    }

    /// What is there and cannot be read now is not written over, by what is owed or settled
    /// meanwhile: once it reads, it says all of it.
    #[cfg(unix)]
    #[test]
    fn what_cannot_be_read_now_is_not_written_over() {
        use std::os::unix::fs::PermissionsExt;
        let data = Data::new();
        let owed = Owed::load(&data.0);
        owed.owe_vm("vm-a", "thr_a", true);
        owed.owe_vm("vm-b", "thr_b", true);
        owed.owe_thread("thr_gone");
        let at = data.0.join(FILE);
        let was = std::fs::read(&at).unwrap();
        let readable = |mode| std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
        readable(0o000);
        if std::fs::read(&at).is_ok() {
            eprintln!("not looked at: root reads it all the same");
            return;
        }
        let owed = Owed::load(&data.0);
        assert!(owed.vm_ids().is_empty(), "the premise");
        owed.keep_none_of("thr_a");
        owed.keep_none_of("thr_c");
        owed.owe_vm("vm-0", "thr_b", true);
        owed.owe_thread("thr_too");
        owed.settle_thread("thr_gone").unwrap_err();
        readable(0o600);
        assert_eq!(std::fs::read(&at).unwrap(), was);
        owed.settle_thread("thr_too").unwrap();
        for owed in [&owed, &Owed::load(&data.0)] {
            let keeps = |id: &str| owed.vm(id).unwrap().keep;
            assert_eq!((keeps("vm-a"), keeps("vm-b"), keeps("vm-0")), (false, true, true));
            assert_eq!((owed.vms_of("thr_b"), owed.threads()), (vec!["vm-0".to_owned(), "vm-b".to_owned()], vec!["thr_gone".to_owned()]));
        }
    }

    /// What is owed while the file does not read is as if it had been said of what the file
    /// says: of a VM in both no more is kept than either says, and it is where it was among
    /// its thread's; those before a later one are followed, and so are those of a thread that
    /// has another VM by now, but not that one. All of it is on disk once the file reads,
    /// though nothing more is owed.
    #[cfg(unix)]
    #[test]
    fn what_is_owed_while_the_file_does_not_read_is_added_as_it_would_have_been() {
        use std::os::unix::fs::PermissionsExt;
        let data = Data::new();
        let owed = Owed::load(&data.0);
        for (id, key, keep) in [("vm-1", "thr_a", true), ("vm-2", "thr_a", false), ("vm-3", "thr_a", true), ("vm-b", "thr_b", true), ("vm-c", "thr_c", true)] {
            owed.owe_vm(id, key, keep);
        }
        let at = data.0.join(FILE);
        let readable = |mode| std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
        readable(0o000);
        if std::fs::read(&at).is_ok() {
            eprintln!("not looked at: root reads it all the same");
            return;
        }
        let owed = Owed::load(&data.0);
        // (Not in the order of their names.)
        owed.owe_vm("vm-9", "thr_a", true);
        owed.owe_vm("vm-2", "thr_a", true);
        owed.owe_vm("vm-3", "thr_a", false);
        owed.owe_vm("vm-4", "thr_a", true);
        owed.followed("thr_b", "vm-new");
        owed.followed("thr_c", "vm-c");
        owed.look_again();
        assert!(owed.vm("vm-1").is_none(), "the premise");
        readable(0o600);
        owed.look_again();
        for owed in [&owed, &Owed::load(&data.0)] {
            let said = |id: &str| owed.vm(id).map(|vm| (vm.keep, vm.followed)).unwrap();
            assert_eq!(owed.vms_of("thr_a"), ["vm-4", "vm-9", "vm-3", "vm-2", "vm-1"]);
            assert_eq!(["vm-1", "vm-2", "vm-3", "vm-9", "vm-4"].map(said), [(true, true), (false, true), (false, true), (true, true), (true, false)]);
            assert_eq!(["vm-b", "vm-c"].map(said), [(true, true), (true, false)]);
        }
    }

    /// What could not be written is, the next time it is looked at, though nothing changed
    /// since. What does not read, where nothing is owed, stays as it is.
    #[test]
    fn what_could_not_be_written_is_as_it_is_looked_at_again() {
        let data = Data::new();
        let owed = Owed::load(&data.0);
        let part = data.0.join(FILE).with_extension("json.part");
        std::fs::create_dir_all(part.join("in the way")).unwrap();
        owed.owe_thread("thr_a");
        owed.look_again();
        assert!(!data.0.join(FILE).exists(), "the premise");
        std::fs::remove_dir_all(&part).unwrap();
        owed.look_again();
        assert_eq!(Owed::load(&data.0).threads(), ["thr_a"]);
        std::fs::write(data.0.join(FILE), "{").unwrap();
        let owed = Owed::load(&data.0);
        owed.followed("thr_a", "vm-a");
        owed.look_again();
        assert_eq!(std::fs::read(data.0.join(FILE)).unwrap(), b"{");
    }

    /// Something else in its place is neither followed nor waited on, and the next change
    /// takes that place.
    #[cfg(unix)]
    #[test]
    fn what_is_no_file_says_nothing_and_holds_nothing_up() {
        for pipe in [false, true] {
            let data = Data::new();
            let (at, other) = (data.0.join(FILE), data.0.join("other"));
            std::fs::write(&other, r#"{"threads":["thr_a"]}"#).unwrap();
            if pipe {
                let at = std::ffi::CString::new(at.to_str().unwrap()).unwrap();
                // SAFETY: mkfifo(3) of a NUL-terminated path.
                assert_eq!(unsafe { libc::mkfifo(at.as_ptr(), 0o600) }, 0);
            } else {
                std::os::unix::fs::symlink(&other, &at).unwrap();
            }
            let (tell, told) = std::sync::mpsc::channel();
            let from = data.0.clone();
            std::thread::spawn(move || drop(tell.send(Owed::load(&from))));
            let owed = told.recv_timeout(std::time::Duration::from_secs(10)).expect("it was waited on");
            assert!(owed.threads().is_empty());
            owed.owe_thread("thr_b");
            assert_eq!(Owed::load(&data.0).threads(), ["thr_b"]);
            assert_eq!(std::fs::read_to_string(&other).unwrap(), r#"{"threads":["thr_a"]}"#);
        }
    }
}
