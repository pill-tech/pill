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
    /// How often the sessions in a VM's folder would not be taken out, by its id.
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
        let last = kept.last();
        let since = std::mem::take(&mut now.kept);
        kept.vms.extend(since.vms.into_iter().map(|(id, vm)| (id, OwedVm { nth: last + vm.nth, ..vm })));
        kept.threads.extend(since.threads);
        now.on_disk = fit && kept == said;
        now.kept = kept;
        now.unread = false;
        now.none_of.clear();
        Ok(())
    }

    /// Reads the file where it could not be read as the node started.
    pub fn look_again(&self) {
        let mut now = self.now();
        if now.unread && self.read_again(&mut now).is_ok() {
            tracing::info!("what is to go of Isolated VMs whose disk was away reads again");
        }
    }

    /// More is owed, or less is to be kept of it. It is so for this run of the node though
    /// that could not be written.
    fn owe(&self, change: impl FnOnce(&mut Now)) {
        let mut now = self.now();
        let read = self.read_again(&mut now);
        let before = now.kept.clone();
        change(&mut now);
        if (now.on_disk || now.unread) && now.kept == before {
            return;
        }
        let written = read.and_then(|()| self.write(&now.kept));
        now.on_disk = written.is_ok();
        if let Err(err) = written {
            tracing::warn!(error = %err, "what is still to go of an Isolated VM could not be kept: should the node start again before it goes, it stays there");
        }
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
        self.owe(|now| {
            let nth = now.kept.last() + 1;
            if !now.kept.vms.contains_key(id) {
                now.kept.vms.values_mut().filter(|vm| vm.key == key).for_each(|vm| vm.followed = true);
            }
            let vm = now.kept.vms.entry(id.to_owned()).or_insert_with(|| OwedVm { key: key.to_owned(), keep, nth, followed: false });
            vm.keep &= keep;
        });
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

    /// Thread `key` was given a VM after those of its that are to go.
    pub fn followed(&self, key: &str) {
        self.owe(|now| now.kept.vms.values_mut().filter(|vm| vm.key == key).for_each(|vm| vm.followed = true));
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

    /// The sessions in VM `id` would not be taken out: how often that was so, in this run of
    /// the node.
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
        })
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
