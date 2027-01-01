//! Which processes a VM's VMM and file servers are, kept where no VMM may write
//! (`<data>/vm/meta/<id>.pids`, [`super::image::pids_path`]), so that what an earlier
//! run of the node left is found again whatever that did to its own folder or to its
//! command line.
//!
//! A process is its number and when it started ([`Proc`]), in one run of the machine: a
//! number the system has since given to another process is that one's, and is neither
//! waited for nor killed. It is killed through a descriptor of the process itself
//! (`pidfd`, Linux 5.3), so never another that was given its number meanwhile.
//!
//! What a process started is looked for as well ([`below`]): virtiofsd in namespaces of
//! its own is two, the one the node starts, which only waits, and its child, which
//! serves the folder and is the first process of a pid namespace (so all in there ends
//! with it). Killing the first alone leaves the second to end by itself.
//!
//! Linux alone has any of these: elsewhere no VMM is started that is kept here.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// One process, and no other that has its number later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proc {
    pid: u32,
    /// When it started, in the machine's ticks since it did.
    start: u64,
}

/// What `/proc/<pid>/stat` says of a process.
struct Stat {
    parent: u32,
    start: u64,
    /// It has ended, every thread of it, its files closed: it is there only for
    /// whoever has yet to wait for it.
    ended: bool,
}

fn stat(pid: u32) -> Option<Stat> {
    #[cfg(all(test, target_os = "linux"))]
    if tests::HIDDEN.get() == Some(pid) {
        return None;
    }
    let said = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    let said = String::from_utf8_lossy(&said);
    // Its name, in brackets, may hold anything.
    let words: Vec<&str> = said.rsplit_once(") ")?.1.split_whitespace().collect();
    let number = |n: usize| words.get(n)?.parse::<u64>().ok();
    // One whose first thread alone has ended is a zombie too, of more threads.
    let state = *words.first()?;
    let ended = matches!(state, "Z" | "X") && number(17)? <= 1;
    Some(Stat { parent: u32::try_from(number(1)?).ok()?, start: number(19)?, ended })
}

/// Whether the thread whose `stat` is at `path` may make a process yet: it is neither
/// stopped, nor over, nor ending, which one held in the kernel may be for long. One that
/// cannot be told may.
fn thread_goes_on(path: &Path) -> bool {
    /// `PF_EXITING` (linux/sched.h).
    const EXITING: u64 = 0x4;
    let ending = |rest: &str| rest.split_whitespace().nth(6).and_then(|flags| flags.parse::<u64>().ok()).is_some_and(|flags| flags & EXITING != 0);
    match std::fs::read(path) {
        Ok(said) => String::from_utf8_lossy(&said).rsplit_once(") ").is_none_or(|(_, rest)| !rest.starts_with(['T', 't', 'Z', 'X']) && !ending(rest)),
        Err(err) => !matches!(err.raw_os_error(), Some(libc::ENOENT | libc::ESRCH)),
    }
}

impl Proc {
    /// The process that has the number `pid` now.
    pub fn of(pid: u32) -> Option<Self> {
        stat(pid).map(|stat| Self { pid, start: stat.start })
    }

    /// The process `child`, which nobody has waited for yet, so its number is no
    /// other's. `None`: it was waited for.
    fn of_child(child: &tokio::process::Child) -> io::Result<Option<Self>> {
        let Some(pid) = child.id() else { return Ok(None) };
        Self::of(pid).map(Some).ok_or_else(|| io::Error::other(format!("when process {pid} started could not be read")))
    }

    pub fn pid(self) -> u32 {
        self.pid
    }

    /// Whether it is seen to run still, or to be ending.
    fn is_seen(self) -> bool {
        stat(self.pid).is_some_and(|stat| stat.start == self.start && !stat.ended)
    }

    /// Whether it is seen, and a thread of it is not stopped: that one may be making a
    /// process, whatever the first thread does.
    fn goes_on(self) -> bool {
        self.is_seen() && std::fs::read_dir(format!("/proc/{}/task", self.pid)).map_or(true, |threads| threads.flatten().any(|thread| thread_goes_on(&thread.path().join("stat"))))
    }

    /// Whether it may still write what it has open. One of its number that is there and
    /// is hidden (`hidepid`, from which a process may hide by letting nobody trace it)
    /// may be it.
    pub fn is_there(self) -> bool {
        match stat(self.pid) {
            Some(stat) => stat.start == self.start && !stat.ended,
            // (No process is 0: a signal to that is one to this process's own group.)
            // SAFETY: a kill(2) that sends nothing.
            None => libc::pid_t::try_from(self.pid).is_ok_and(|pid| pid > 0 && unsafe { libc::kill(pid, 0) } == 0),
        }
    }

    /// Kills it, and no other process: one only hidden is left.
    pub fn kill(self) {
        #[cfg(all(test, target_os = "linux"))]
        tests::before_a_kill();
        self.signal(libc::SIGKILL);
    }

    /// Sends it `signal`, and no other process.
    fn signal(self, signal: libc::c_int) {
        #[cfg(all(test, target_os = "linux"))]
        if signal == libc::SIGSTOP
            && let Some(late) = tests::LATE.take()
        {
            std::thread::spawn(move || {
                std::thread::sleep(late);
                self.signal(signal);
            });
            return;
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
            // SAFETY: pidfd_open(2) of a number; what it opens is owned below.
            let opened = unsafe { libc::syscall(libc::SYS_pidfd_open, self.pid as libc::pid_t, 0u32) };
            if opened >= 0 {
                // SAFETY: a descriptor just opened, nobody else's.
                let held = unsafe { OwnedFd::from_raw_fd(opened as i32) };
                // Seen after it is held: the one held had the number then already.
                if !self.is_seen() {
                    return;
                }
                // SAFETY: pidfd_send_signal(2) to the process held, with no details.
                if unsafe { libc::syscall(libc::SYS_pidfd_send_signal, held.as_raw_fd(), signal, std::ptr::null::<libc::siginfo_t>(), 0u32) } == 0 {
                    return;
                }
            }
        }
        // No such calls here (an older kernel, or a container's filter).
        if self.is_seen() {
            // SAFETY: a plain kill(2) of the process just seen to be it.
            unsafe { libc::kill(self.pid as libc::pid_t, signal) };
        }
    }
}

/// How long [`stop`] goes on at most. A process stops once it is next run, in a few
/// milliseconds, but for a busy machine (0.9 s in all was seen, with 55 that wanted each
/// CPU); only one held in the kernel, as by a disk that is away, takes all of this.
pub const STOPS_WITHIN: Duration = Duration::from_secs(2);

/// Stops each of `procs`, to be killed next, and all they started, which it returns: none
/// of them makes a process that is not among these.
///
/// A process goes on until it takes the signal, and a `fork` it is in is done first: so
/// what it started is looked for only once it is seen to have stopped. What is found goes on
/// too, and is stopped in turn, as is one that was made to go on again, until nothing new is
/// found with all that are known stopped. Where that is not so by [`STOPS_WITHIN`] (one does
/// not stop, or there are ever more), a process may be left that is not found: that is logged.
pub fn stop(procs: &[Proc]) -> Vec<Proc> {
    stop_within(procs, STOPS_WITHIN)
}

fn stop_within(procs: &[Proc], within: Duration) -> Vec<Proc> {
    let (started, go_on) = stop_in_rounds(procs, within);
    if !go_on.is_empty() {
        tracing::warn!(pids = ?go_on.iter().map(|of| of.pid).collect::<Vec<_>>(), "a VM's processes were not all seen to stop in time, and are killed as they are: one they start meanwhile may be left running");
    }
    started
}

/// [`stop_within`]: what `procs` started, and which of them all were not seen to have stopped
/// as the time ran out, each told to by then. None, where it did not.
fn stop_in_rounds(procs: &[Proc], within: Duration) -> (Vec<Proc>, Vec<Proc>) {
    let until = Instant::now() + within;
    let mut all = procs.to_vec();
    let mut told = procs.to_vec();
    loop {
        told.iter().for_each(|of| of.signal(libc::SIGSTOP));
        // Those alone: the others were seen to have stopped.
        loop {
            told.retain(|of| of.goes_on());
            if told.is_empty() || Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        #[cfg(all(test, target_os = "linux"))]
        tests::before_a_look();
        let found = below(&all);
        all.extend(&found);
        // Each once more, after the look: one made to go on again may have started another.
        let go_on: Vec<Proc> = all.iter().copied().filter(|of| told.contains(of) || of.goes_on()).collect();
        if found.is_empty() && go_on.is_empty() {
            return (all.split_off(procs.len()), Vec::new());
        }
        if Instant::now() >= until {
            // What was found now too, though it has stopped: nobody looked for what it started.
            let unseen: Vec<Proc> = all.iter().copied().filter(|of| go_on.contains(of) || found.contains(of)).collect();
            // Those found, and those made to go on again, have yet to be told.
            unseen.iter().filter(|of| !told.contains(of)).for_each(|of| of.signal(libc::SIGSTOP));
            return (all.split_off(procs.len()), unseen);
        }
        told = go_on;
    }
}

/// Every process those of `procs` that are there started, and what those did.
fn below(procs: &[Proc]) -> Vec<Proc> {
    let mut found = Vec::new();
    if procs.is_empty() {
        return found;
    }
    let Ok(entries) = std::fs::read_dir("/proc") else { return found };
    let mut others: Vec<(u32, Proc)> = entries
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let stat = stat(pid).filter(|stat| !stat.ended)?;
            Some((stat.parent, Proc { pid, start: stat.start }))
        })
        .collect();
    // Seen once more after all the others: whoever has it for a parent above is its own.
    let mut parents: Vec<u32> = procs.iter().filter(|of| of.is_seen()).map(|of| of.pid).collect();
    while let Some(parent) = parents.pop() {
        others.retain(|(of, child)| {
            if *of == parent {
                parents.push(child.pid);
                found.push(*child);
            }
            *of != parent
        });
    }
    found.retain(|child| !procs.contains(child));
    found
}

/// Waits `within` at most until none of `procs` is there: those that are still.
pub fn wait(mut procs: Vec<Proc>, within: Duration) -> Vec<Proc> {
    let until = Instant::now() + within;
    loop {
        procs.retain(|of| of.is_there());
        if procs.is_empty() || Instant::now() >= until {
            return procs;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The plain file at `path`, to be read: one that is a link, a pipe, a folder or anything
/// else is an error, and is not waited for.
pub fn open_plain(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "it is no plain file"));
    }
    Ok(file)
}

/// What is kept of one VM's processes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// The run of the machine they are of.
    boot: String,
    vmm: Vec<Proc>,
    servers: Vec<Proc>,
}

/// This run of the machine: its processes are no other's. Empty where it is not said.
fn this_boot() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().to_owned()
}

/// The record of one VM's processes, on disk. It is whoever boots or ends the VM that
/// has it, one at a time.
#[derive(Debug)]
pub struct Record {
    at: PathBuf,
    kept: Kept,
}

impl Record {
    /// A new record of a VM of which nothing runs, on disk in place of any other.
    pub fn begin(at: &Path) -> io::Result<Self> {
        if let Some(folder) = at.parent() {
            super::af_unix::private_dir(folder)?;
        }
        let record = Self { at: at.to_owned(), kept: Kept { boot: this_boot(), ..Kept::default() } };
        record.write()?;
        Ok(record)
    }

    /// The record at `at`: `None` where there is none, and an error where the disk it is on
    /// may be away. One that says nothing that can be read (it is written whole, by the node
    /// alone: a disk's fault) is as none.
    pub fn read(at: &Path) -> io::Result<Option<Self>> {
        use std::io::Read;
        let mut said = Vec::new();
        match open_plain(at) {
            Ok(mut file) => file.read_to_end(&mut said)?,
            // (What is no folder, where its own would be, has none.)
            Err(err) if err.kind() == io::ErrorKind::NotADirectory => return Ok(None),
            Err(err) if err.kind() == io::ErrorKind::NotFound && super::surely_not_there(at, |_| false) => return Ok(None),
            Err(err) => return Err(err),
        };
        let mut kept: Kept = match serde_json::from_slice(&said) {
            Ok(kept) => kept,
            Err(err) => {
                tracing::warn!(at = %at.display(), error = %err, "what is kept of a VM's processes says nothing: one it named may still run");
                return Ok(None);
            }
        };
        let now = this_boot();
        if !now.is_empty() && !kept.boot.is_empty() && kept.boot != now {
            // All ended with the machine.
            kept = Kept { boot: now, ..Kept::default() };
        }
        Ok(Some(Self { at: at.to_owned(), kept }))
    }

    /// Whole or not at all, for whoever reads it once this process is no more. (Not for
    /// after a loss of power, which ends what it names: it is not flushed to disk.)
    fn write(&self) -> io::Result<()> {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        use std::io::Write;
        // Named as `image::sweep_meta` takes for a write cut short.
        let part = self.at.with_file_name(format!(".pids-{}.part", uuid::Uuid::new_v4().simple()));
        let written = OsStorage.create_file_private(&part).and_then(|mut file| file.write_all(&serde_json::to_vec(&self.kept)?)).and_then(|()| std::fs::rename(&part, &self.at));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        written
    }

    /// `child` is the VM's VMM.
    pub fn vmm(&mut self, child: &tokio::process::Child) -> io::Result<()> {
        self.kept.vmm.extend(Proc::of_child(child)?);
        self.write()
    }

    /// `child` is a file server of the VM's.
    pub fn server(&mut self, child: &tokio::process::Child) -> io::Result<()> {
        self.kept.servers.extend(Proc::of_child(child)?);
        self.write()
    }

    /// The file servers' own children are the VM's too. Once they serve: a virtiofsd
    /// makes its child after its socket is there. It may wait.
    pub fn with_children(&mut self) -> io::Result<()> {
        let children = below(&self.kept.servers);
        if children.len() < self.kept.servers.len() {
            // Each makes one, in namespaces of its own.
            tracing::warn!(at = %self.at.display(), servers = self.kept.servers.len(), children = children.len(), "a file server of a VM's was found without the process it makes: should the node be killed, that one may be left running");
        }
        if children.is_empty() {
            return Ok(());
        }
        self.kept.servers.extend(children);
        self.write()
    }

    /// Kills the file servers and what they started, each kept first: they are given `within`
    /// to stop ([`STOPS_WITHIN`]). Their end is not waited for: [`Record::settle`].
    pub fn kill_servers(&mut self, within: Duration) {
        let children = stop_within(&self.kept.servers, within);
        self.keep_started(&children);
        self.kept.servers.iter().for_each(|of| of.kill());
    }

    /// Keeps `children`, which its processes started, before any of those is killed: a
    /// child whose parent has ended is somebody else's, and no longer found by it.
    fn keep_started(&mut self, children: &[Proc]) {
        if children.is_empty() {
            return;
        }
        self.kept.servers.extend(children);
        if let Err(err) = self.write() {
            tracing::warn!(at = %self.at.display(), error = %err, "what a VM's processes started could not be kept");
        }
    }

    /// Waits `within` at most for every file server to have ended: whether they have.
    pub async fn servers_ended(&self, within: Duration) -> bool {
        let until = tokio::time::Instant::now() + within;
        while self.kept.servers.iter().any(|of| of.is_there()) {
            if tokio::time::Instant::now() >= until {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        true
    }

    /// Forgets those that have ended. One that has not stays, for the next boot and the
    /// node's next start to find.
    pub fn settle(&mut self) {
        let before = self.kept.clone();
        self.kept.vmm.retain(|of| of.is_there());
        self.kept.servers.retain(|of| of.is_there());
        if self.kept != before
            && let Err(err) = self.write()
        {
            // (Who has ended is no other process, whatever has its number.)
            tracing::warn!(at = %self.at.display(), error = %err, "that a VM's processes ended could not be kept");
        }
    }

    /// Kills all it names and what those started, and waits `within` at most for each to
    /// end: how many of those named were killed, and which are there still.
    pub fn reap(&mut self, within: Duration) -> (usize, Vec<Proc>) {
        let named: Vec<Proc> = self.kept.vmm.iter().chain(&self.kept.servers).copied().filter(|of| of.is_there()).collect();
        let children = stop(&named);
        self.keep_started(&children);
        let killed = named.iter().filter(|of| of.is_seen()).count();
        named.iter().chain(&children).for_each(|of| of.kill());
        let left = wait([named, children].concat(), within);
        self.settle();
        (killed, left)
    }

    /// The processes it names.
    #[cfg(all(test, target_os = "linux"))]
    pub fn named(&self) -> (Vec<Proc>, Vec<Proc>) {
        (self.kept.vmm.clone(), self.kept.servers.clone())
    }

    /// For tests: a record of these.
    #[cfg(all(test, target_os = "linux"))]
    pub fn naming(at: &Path, vmm: &[Proc], servers: &[Proc]) -> Self {
        let mut record = Self::begin(at).unwrap();
        record.kept.vmm.extend(vmm);
        record.kept.servers.extend(servers);
        record.write().unwrap();
        record
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) mod tests {
    use super::*;

    thread_local! {
        /// A process that `/proc` does not show to this thread, as where it is mounted with
        /// `hidepid`.
        pub(super) static HIDDEN: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };

        /// How much later the next process this thread stops takes it, as on a busy machine.
        pub(in crate::vm) static LATE: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };

        /// What happens each time this thread has stopped those it knows of, before it looks
        /// for what they started.
        static BEFORE_A_LOOK: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) };

        /// What happens each time this thread is to kill a process, before it does.
        pub(in crate::vm) static BEFORE_A_KILL: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn before_a_kill() {
        BEFORE_A_KILL.with_borrow_mut(|happens| happens.iter_mut().for_each(|happens| happens()));
    }

    pub(super) fn before_a_look() {
        BEFORE_A_LOOK.with_borrow_mut(|happens| happens.iter_mut().for_each(|happens| happens()));
    }

    fn at() -> PathBuf {
        std::env::temp_dir().join(format!("pill-pids-{}", uuid::Uuid::new_v4().simple())).join("vm-1.pids")
    }

    fn sleeps() -> std::process::Child {
        std::process::Command::new("sleep").arg("60").spawn().unwrap()
    }

    /// What makes up to `most` processes one after another, each with `mark` in its command
    /// line.
    fn makes(most: u32, mark: &str) -> String {
        format!("i=0; while [ $i -lt {most} ]; do sleep {mark} & i=$((i+1)); done; wait")
    }

    fn mark() -> String {
        format!("60.{}", uuid::Uuid::new_v4().as_u128() % 1_000_000_007)
    }

    /// A shell that runs `line`, once it has started a process.
    fn server(line: &str) -> (std::process::Child, Proc) {
        let server = std::process::Command::new("sh").arg("-c").arg(line).spawn().unwrap();
        let of = Proc::of(server.id()).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while below(&[of]).is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        (server, of)
    }

    /// Those that run with `mark` in their command line, which are killed.
    fn left(mark: &str) -> Vec<u32> {
        let runs = |pid: &u32| std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|line| String::from_utf8_lossy(&line).contains(mark));
        let left: Vec<u32> = std::fs::read_dir("/proc").unwrap().flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).filter(runs).collect();
        left.iter().filter_map(|pid| Proc::of(*pid)).for_each(Proc::kill);
        left
    }

    /// A number that is another process's by now is neither killed nor waited for; and
    /// one that has ended is over though nobody has waited for it.
    #[test]
    fn a_process_is_no_other_that_has_its_number_later() {
        let mut other = sleeps();
        let of = Proc::of(other.id()).unwrap();
        let earlier = Proc { start: of.start - 1, ..of };
        assert!(of.is_there() && !earlier.is_there());
        let at = at();
        let mut record = Record::naming(&at, &[earlier], &[earlier]);
        assert_eq!(record.reap(Duration::from_secs(5)), (0, vec![]));
        earlier.kill();
        assert!(other.try_wait().unwrap().is_none(), "it is left alone");
        assert_eq!(Record::read(&at).unwrap().unwrap().named(), (vec![], vec![]), "and forgotten");
        assert_eq!(Record::naming(&at, &[of], &[]).reap(Duration::from_secs(5)), (1, vec![]));
        assert!(Path::new(&format!("/proc/{}", of.pid)).exists(), "not waited for yet");
        assert!(other.wait().unwrap().code().is_none());
        let _ = std::fs::remove_dir_all(at.parent().unwrap());
    }

    /// One that `/proc` does not show, and that a signal still reaches, may be the one
    /// named: it is waited for and stays named, until no signal reaches it.
    #[test]
    fn one_that_is_only_hidden_is_not_taken_to_have_ended() {
        let mut hides = sleeps();
        let hidden = Proc::of(hides.id()).unwrap();
        HIDDEN.set(Some(hides.id()));
        assert!(stat(hidden.pid).is_none() && !hidden.is_seen(), "the premise");
        assert!(hidden.is_there());
        assert_eq!(wait(vec![hidden], Duration::ZERO), [hidden]);
        hidden.kill();
        assert!(hides.try_wait().unwrap().is_none(), "it may be another's: it is left");
        let mut ended = sleeps();
        let of = Proc::of(ended.id()).unwrap();
        ended.kill().unwrap();
        ended.wait().unwrap();
        assert!(!of.is_there());
        let at = at();
        Record::naming(&at, &[of, hidden], &[hidden, of]).settle();
        assert_eq!(Record::read(&at).unwrap().unwrap().named(), (vec![hidden], vec![hidden]));
        hides.kill().unwrap();
        hides.wait().unwrap();
        assert!(!hidden.is_there());
        // No process is 0, which a signal takes for this process's own group.
        let nobody = Proc { pid: 0, start: 1 };
        nobody.kill();
        assert!(!nobody.is_there());
        let _ = std::fs::remove_dir_all(at.parent().unwrap());
    }

    /// What was kept in another run of the machine names nobody in this one; one that says
    /// nothing is as none, and one that cannot be read is not.
    #[test]
    fn a_record_is_of_one_run_of_the_machine() {
        let at = at();
        assert!(Record::read(&at).unwrap().is_none());
        let mut runs = sleeps();
        let of = Proc::of(runs.id()).unwrap();
        let mut record = Record::naming(&at, &[of], &[of]);
        assert_eq!(Record::read(&at).unwrap().unwrap().named(), (vec![of], vec![of]));
        record.kept.boot = "another".into();
        record.write().unwrap();
        let mut read = Record::read(&at).unwrap().unwrap();
        assert_eq!((read.named(), read.reap(Duration::ZERO)), ((vec![], vec![]), (0, vec![])));
        assert!(runs.try_wait().unwrap().is_none());
        let _ = runs.kill();
        let _ = runs.wait();
        std::fs::write(&at, "{").unwrap();
        assert!(Record::read(&at).unwrap().is_none());
        assert!(Record::read(&at.join("in")).unwrap().is_none(), "no folder is there to have one");
        // Nor what a link leads to, nor a pipe, which nobody writes.
        let elsewhere = at.with_file_name("elsewhere");
        std::fs::rename(&at, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &at).unwrap();
        assert!(Record::read(&at).is_err());
        std::fs::remove_file(&at).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&at).status().unwrap().success());
        assert!(Record::read(&at).is_err());
        std::fs::remove_file(&at).unwrap();
        std::fs::create_dir(&at).unwrap();
        assert!(Record::read(&at).is_err());
        let _ = std::fs::remove_dir_all(at.parent().unwrap());
    }

    /// A file server that goes on making processes as it is killed leaves none: each is on
    /// disk before the server it is found by is killed.
    #[test]
    fn a_server_killed_as_it_makes_processes_leaves_none() {
        for reaped in [false, true].repeat(10) {
            let mark = mark();
            let (mut server, of) = server(&makes(300, &mark));
            let at = at();
            let mut record = Record::naming(&at, &[], &[of]);
            if reaped {
                // As the node's next start, or the VM's next boot, ends it.
                assert_eq!(record.reap(Duration::from_secs(10)), (1, vec![]));
            } else {
                record.kill_servers(STOPS_WITHIN);
                let on_disk = Record::read(&at).unwrap().unwrap().named().1;
                assert!(on_disk.len() > 1 && on_disk == record.kept.servers);
                assert_eq!(wait(on_disk, Duration::from_secs(10)), []);
            }
            server.wait().unwrap();
            assert_eq!(left(&mark), [0; 0]);
            let _ = std::fs::remove_dir_all(at.parent().unwrap());
        }
    }

    /// Nor does one that goes on for a while before it takes the signal to stop, as on a
    /// busy machine, nor one whose child is what makes them.
    #[test]
    fn a_server_that_is_slow_to_stop_leaves_none() {
        for (by_its_child, reaped) in [(false, false), (false, true), (true, false), (true, true)] {
            let mark = mark();
            let makes = makes(3000, &mark);
            let (mut server, of) = server(&if by_its_child { format!("sh -c '{makes}' & wait") } else { makes });
            let at = at();
            let mut record = Record::naming(&at, &[], &[of]);
            LATE.set(Some(Duration::from_millis(200)));
            if reaped {
                assert_eq!(record.reap(Duration::from_secs(10)), (1, vec![]));
            } else {
                record.kill_servers(STOPS_WITHIN);
                assert_eq!(wait(record.kept.servers, Duration::from_secs(10)), []);
            }
            assert!(LATE.take().is_none(), "the premise");
            server.wait().unwrap();
            assert_eq!(left(&mark), [0; 0], "by its child: {by_its_child}, reaped: {reaped}");
            let _ = std::fs::remove_dir_all(at.parent().unwrap());
        }
    }

    /// One that does not stop is waited for no longer than is said, and what it has
    /// started by then is found.
    #[test]
    fn one_that_does_not_stop_is_not_waited_for_without_end() {
        // (Any of some: a busy machine may hold up each. Given no heed, the time said would
        // be [`STOPS_WITHIN`] each time, or the 60.)
        let in_time = (0..5).any(|_| {
            let (mut server, of) = server("sleep 60 & wait");
            LATE.set(Some(Duration::from_secs(60)));
            let began = Instant::now();
            let children = stop_within(&[of], Duration::from_millis(50));
            let took = began.elapsed();
            assert!(of.goes_on(), "the premise");
            assert_eq!(children, below(&[of]));
            assert_eq!(children.len(), 1);
            [of, children[0]].into_iter().for_each(Proc::kill);
            assert_eq!(wait(vec![of, children[0]], Duration::from_secs(10)), []);
            server.wait().unwrap();
            took < STOPS_WITHIN
        });
        assert!(in_time);
    }

    /// What is found is told to stop, and seen to have, in the round after: not only listed,
    /// to go on until the time is over.
    #[test]
    fn what_is_found_is_stopped_in_the_round_after() {
        let (mut server, of) = server("sleep 60 & wait");
        let looks = std::rc::Rc::new(std::cell::Cell::new(0));
        let counts = looks.clone();
        BEFORE_A_LOOK.set(Some(Box::new(move || counts.set(counts.get() + 1))));
        let (children, go_on) = stop_in_rounds(&[of], Duration::from_secs(20));
        BEFORE_A_LOOK.set(None);
        let stopped = !children.iter().chain([&of]).any(|of| of.goes_on());
        children.iter().chain([&of]).for_each(|of| of.kill());
        server.wait().unwrap();
        assert_eq!((children.len(), go_on, looks.get(), stopped), (1, vec![], 2, true));
        assert_eq!(wait(children, Duration::from_secs(10)), []);
    }

    /// Waits until `of` has stopped.
    fn has_stopped(of: Proc) {
        let until = Instant::now() + Duration::from_secs(10);
        while of.goes_on() {
            assert!(Instant::now() < until, "{of:?} goes on");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// A server that makes a process for each line it is given, with what has it go on again
    /// though it was stopped, and make one more.
    fn makes_when_told(mark: &str) -> (std::process::Child, Proc, impl FnMut() + use<>) {
        use std::io::Write;
        let mut server = std::process::Command::new("sh").arg("-c").arg(format!("while read -r _; do sleep {mark} & done; wait")).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let of = Proc::of(server.id()).unwrap();
        let mut tells = server.stdin.take().unwrap();
        let more = move || {
            let had = below(&[of]).len();
            of.signal(libc::SIGCONT);
            tells.write_all(b"\n").unwrap();
            let until = Instant::now() + Duration::from_secs(10);
            while below(&[of]).len() == had {
                assert!(Instant::now() < until, "the premise: it makes one more");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        (server, of, more)
    }

    /// One that was made to go on again once it had stopped is stopped again, and what it
    /// started meanwhile is found.
    #[test]
    fn one_that_goes_on_again_is_stopped_again() {
        let mark = mark();
        let (mut server, of, mut more) = makes_when_told(&mark);
        let mut times = 3;
        BEFORE_A_LOOK.set(Some(Box::new(move || {
            if times > 0 {
                times -= 1;
                more();
            }
        })));
        let children = stop_within(&[of], Duration::from_secs(20));
        BEFORE_A_LOOK.set(None);
        assert_eq!(children.len(), 3);
        assert!(!of.goes_on() && !children.iter().any(|child| child.goes_on()), "each has stopped");
        children.iter().chain([&of]).for_each(|of| of.kill());
        assert_eq!(wait(children, Duration::from_secs(10)), []);
        server.wait().unwrap();
        assert_eq!(left(&mark), [0; 0]);
    }

    /// As the time runs out, one that was made to go on again is told to stop once more, as is
    /// what is found then; and each is named, what is found though it has stopped.
    #[test]
    fn those_that_go_on_as_the_time_runs_out_are_told_to_stop_and_named() {
        let within = Duration::from_millis(50);
        for goes_on_again in [true, false] {
            let mark = mark();
            let (mut server, of, mut more) = makes_when_told(&mark);
            // By now, so that it is seen to have, however busy the machine.
            of.signal(libc::SIGSTOP);
            has_stopped(of);
            BEFORE_A_LOOK.set(Some(Box::new(move || {
                more();
                if !goes_on_again {
                    for of in [vec![of], below(&[of])].concat() {
                        of.signal(libc::SIGSTOP);
                        has_stopped(of);
                    }
                }
                std::thread::sleep(within);
            })));
            let (children, named) = stop_in_rounds(&[of], within);
            BEFORE_A_LOOK.set(None);
            assert_eq!(children.len(), 1);
            assert_eq!(named, if goes_on_again { vec![of, children[0]] } else { children.clone() });
            [of, children[0]].into_iter().for_each(has_stopped);
            [of, children[0]].into_iter().for_each(Proc::kill);
            assert_eq!(wait(children, Duration::from_secs(10)), []);
            server.wait().unwrap();
            assert_eq!(left(&mark), [0; 0]);
        }
    }

    /// Where there are ever more, it is over in the time given all the same, with all that
    /// were found by then.
    #[test]
    fn those_that_make_ever_more_are_not_stopped_without_end() {
        /// Of looks after the time given: one that had begun to be made, and one more for
        /// that time being counted from a little later than here.
        const LATE_LOOKS: u32 = 2;
        let mark = mark();
        let (mut server, of, mut more) = makes_when_told(&mark);
        let within = Duration::from_millis(50);
        let late = std::rc::Rc::new(std::cell::Cell::new(0));
        let (looks, began) = (late.clone(), Instant::now());
        BEFORE_A_LOOK.set(Some(Box::new(move || {
            looks.set(looks.get() + u32::from(began.elapsed() >= within));
            // (So that one without an end fails here, and does not hang.)
            if looks.get() <= 10 * LATE_LOOKS {
                more();
            }
        })));
        let children = stop_within(&[of], within);
        BEFORE_A_LOOK.set(None);
        assert!(began.elapsed() >= within && late.get() <= LATE_LOOKS, "{} looks after the time given", late.get());
        let mut made = below(&[of]);
        assert!(!made.is_empty());
        made.retain(|child| !children.contains(child));
        assert_eq!(made, []);
        children.iter().chain([&of]).for_each(|of| of.kill());
        assert_eq!(wait(children, Duration::from_secs(10)), []);
        server.wait().unwrap();
        assert_eq!(left(&mark), [0; 0]);
    }

    /// A thread that is ending makes no process, however long it takes to end.
    #[test]
    fn a_thread_that_is_ending_does_not_go_on() {
        let at = at();
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        // `PF_EXITING`, among others; and a name that says it is another's.
        for (state, flags, goes_on) in [("D", 0x40_0104, false), ("R", 0x4, false), ("D", 0x40_0100, true), ("S", 0, true), ("T", 0, false), ("Z", 0x4, false)] {
            std::fs::write(&at, format!("7 (a) T 1) {state} 1 7 7 0 -1 {flags} 0 0")).unwrap();
            assert_eq!(thread_goes_on(&at), goes_on, "{state} {flags:#x}");
        }
        std::fs::write(&at, "7").unwrap();
        assert!(thread_goes_on(&at), "it cannot be told");
        let _ = std::fs::remove_dir_all(at.parent().unwrap());
        assert!(!thread_goes_on(&at), "it is over");
    }

    /// Those a process started are found, and theirs, and nobody else's.
    #[test]
    fn what_a_process_started_is_found() {
        let mut other = sleeps();
        let mut top = std::process::Command::new("sh").arg("-c").arg("sh -c 'sleep 60 & wait' & wait").spawn().unwrap();
        let of = Proc::of(top.id()).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while below(&[of]).len() < 2 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        let found = below(&[of]);
        let earlier = Proc { start: of.start - 1, ..of };
        assert_eq!((found.len(), below(&[earlier]).len()), (2, 0));
        assert!(found.iter().all(|child| ![top.id(), other.id()].contains(&child.pid)));
        let at = at();
        assert_eq!(Record::naming(&at, &[], &[of]).reap(Duration::from_secs(5)), (1, vec![]));
        assert!(!found.iter().any(|child| child.is_there()));
        top.wait().unwrap();
        let _ = other.kill();
        let _ = other.wait();
        let _ = std::fs::remove_dir_all(at.parent().unwrap());
    }
}
