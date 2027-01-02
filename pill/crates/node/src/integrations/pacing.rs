//! When each of Pill's own readers of public registers (`pill-legal`) last asked
//! its source, and for how long it must not: carried between the two caches of a
//! profile, that of its calls from elsewhere ([`between_calls`]) and that of this
//! machine's own runs ([`local_state`]).
//!
//! The program keeps it in its cache for every process that shares that, one file
//! a host (`pill-legal/ratelimit/<host>.json`). With two caches, a register would
//! be asked twice as often as it allows. With one, a run nothing confines would
//! read files a confined call wrote: a pipe or an endless file there would hold
//! it up. So the node, before each run, reads the other cache's and writes what
//! is later there into the run's own, and no run opens a file of the other's:
//!
//! - **Two numbers and nothing else** are carried, read from a small plain file
//!   and written anew ([`State`]), and never a time further off than a register
//!   may ask for ([`FURTHEST`]). All a call from elsewhere can do with them is
//!   have this machine's runs wait, or be told to come back, for that long.
//! - **The hosts the run may reach** alone are looked for, by name.
//! - **Two runs at the same time**, one of each kind, do not see each other's
//!   requests until the next one starts. Each keeps to the register's pace by
//!   itself.
//!
//! Never fatal: a file that cannot be read or written, or that another holds, is
//! left out, and by itself: every other host's is carried still.

use std::ffi::OsStr;

use pill_platform::sealed_root::at::{self, OpenFile};

use super::*;

/// The program that keeps its pace so.
pub(super) const PACED_PROGRAM: &str = "pill-legal";

/// Where it keeps it, in its cache.
const AT: [&str; 2] = [PACED_PROGRAM, "ratelimit"];

/// The most one of its files is: two numbers and their names.
const MOST: u64 = 4096;

/// How far ahead a time may be: the program holds a register's `Retry-After` to
/// an hour, and the two clocks it is read by are one.
const FURTHEST: Duration = Duration::from_secs(60 * 60 + 60);

/// How long one host's file is waited for while another process writes it: it is
/// held for a few milliseconds.
const PATIENCE: Duration = Duration::from_millis(50);

/// How long those of a run are, all of them together: after that one held is left
/// at once, and every other is still carried.
const PATIENCE_FOR_ALL: Duration = Duration::from_millis(400);

/// What the program keeps of one host, in milliseconds since 1970.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct State {
    /// When it last started a request, or will.
    last_start_unix_ms: i64,
    /// Until when the register said not to ask again.
    not_before_unix_ms: i64,
}

impl State {
    /// The later of each.
    fn and(self, other: State) -> State {
        State { last_start_unix_ms: self.last_start_unix_ms.max(other.last_start_unix_ms), not_before_unix_ms: self.not_before_unix_ms.max(other.not_before_unix_ms) }
    }

    /// Without a time that is further off than the program ever writes.
    fn held(self, now: u64) -> State {
        let furthest = i64::try_from(now).unwrap_or(i64::MAX).saturating_add(i64::try_from(FURTHEST.as_millis()).unwrap_or(i64::MAX));
        let held = |at: i64| if at > furthest { 0 } else { at };
        State { last_start_unix_ms: held(self.last_start_unix_ms), not_before_unix_ms: held(self.not_before_unix_ms) }
    }
}

/// Whether the program keeps a file of a host so named (its own rule), so that
/// the name is one file's and never a path.
pub(super) fn is_host(host: &str) -> bool {
    (1..=253).contains(&host.len()) && host.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-'))
}

/// Carries what is later in the cache `from` into the run's own, `into`, both in
/// `root` (the node's folder of integrations), for each host `run` may reach.
pub(super) fn carry(run: &IntegrationRunSpec, root: &Path, from: &Path, into: &Path) {
    if run.program != PACED_PROGRAM {
        return;
    }
    if let Err(err) = carry_at(&run.allowed_hosts, root, from, into, now_ms()) {
        tracing::debug!(integration = run.integration_id, "when its source was last asked was not carried over: {err}");
    }
}

fn carry_at(hosts: &[String], root: &Path, from: &Path, into: &Path, now: u64) -> std::io::Result<()> {
    let under = |path: &Path| path.strip_prefix(root).map(Path::to_path_buf).map_err(std::io::Error::other);
    let (from, into) = (under(from)?, under(into)?);
    // Each folder in the one before it, and never through a link.
    let root = at::open_path(root)?;
    let from = match at::open_under(&root, &from.join(AT[0]).join(AT[1]), false) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        opened => opened?,
    };
    let into = private_dir_in(&private_dir_in(&at::open_under(&root, &into, false)?, AT[0].as_ref())?, AT[1].as_ref())?;
    let patience_ends = std::time::Instant::now() + PATIENCE_FOR_ALL;
    for host in hosts.iter().map(|host| host.to_ascii_lowercase()).filter(|host| is_host(host)) {
        // A call from elsewhere may have put anything in the place of one host's.
        if let Err(err) = carry_one(&host, &from, &into, now, patience_ends) {
            tracing::debug!(host, "when it was last asked was not carried over: {err}");
        }
    }
    Ok(())
}

/// Carries what `from` says later of `host` into `into`, waiting for a lock on it
/// no longer than [`PATIENCE`], nor past `patience_ends`.
fn carry_one(host: &str, from: &HeldDir, into: &HeldDir, now: u64, patience_ends: std::time::Instant) -> std::io::Result<()> {
    let name = format!("{host}.json");
    let Some(there) = read(from, name.as_ref()).map(|state| state.held(now)) else { return Ok(()) };
    let later = |own: State| (own.and(there) != own).then(|| own.and(there));
    if later(read(into, name.as_ref()).unwrap_or_default()).is_none() {
        return Ok(());
    }
    // Nothing takes a folder's place, and Windows would be asked over and over.
    if at::stat(into, name.as_ref()).is_ok_and(|now| now.kind == at::Kind::Dir) {
        return Err(std::io::ErrorKind::IsADirectory.into());
    }
    let until = patience_ends.min(std::time::Instant::now() + PATIENCE);
    let Some(_lock) = Lock::take(into, host, until)? else { return Ok(()) };
    // Again, now that no other writes it.
    match later(read(into, name.as_ref()).unwrap_or_default()) {
        Some(state) => write_over(into, name.as_ref(), &serde_json::to_vec(&state)?),
        None => Ok(()),
    }
}

/// What the file `name` of `dir` says: none where it is not one the program
/// writes.
fn read(dir: &HeldDir, name: &OsStr) -> Option<State> {
    serde_json::from_slice(&read_plain(dir, name, MOST).ok()??).ok()
}

/// The program's own lock on the file of one host, `<host>.lock`, held for as
/// long as it takes to write that. One left by a node killed meanwhile is taken
/// for none by the program after ten seconds.
struct Lock<'a>(&'a HeldDir, String);

impl<'a> Lock<'a> {
    /// None where another still has it at `until`.
    fn take(dir: &'a HeldDir, host: &str, until: std::time::Instant) -> std::io::Result<Option<Lock<'a>>> {
        let name = format!("{host}.lock");
        loop {
            match at::open_file(dir, name.as_ref(), OpenFile::create_new(0o600)) {
                Ok(mut file) => {
                    let lock = Lock(dir, name);
                    std::io::Write::write_all(&mut file, format!("{}:{}\n", std::process::id(), uuid::Uuid::new_v4().simple()).as_bytes())?;
                    return Ok(Some(lock));
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    if std::time::Instant::now() >= until {
                        return Ok(None);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(err) => return Err(err),
            }
        }
    }
}

impl Drop for Lock<'_> {
    fn drop(&mut self) {
        let _ = at::remove_file(self.0, self.1.as_ref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;
    const HOST: &str = "api.gleif.org";

    struct Caches {
        root: PathBuf,
        from: PathBuf,
        into: PathBuf,
    }

    impl Caches {
        fn new() -> Caches {
            let root = std::env::temp_dir().join(format!("pill-pacing-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&root).unwrap();
            let root = std::fs::canonicalize(root).unwrap();
            let (from, into) = (root.join("a/cache"), root.join("b/cache"));
            std::fs::create_dir_all(from.join("pill-legal/ratelimit")).unwrap();
            std::fs::create_dir_all(&into).unwrap();
            Caches { root, from, into }
        }

        fn at(cache: &Path, host: &str) -> PathBuf {
            cache.join("pill-legal/ratelimit").join(format!("{host}.json"))
        }

        fn carry(&self, hosts: &[&str]) -> std::io::Result<()> {
            carry_at(&hosts.iter().map(|host| (*host).to_owned()).collect::<Vec<_>>(), &self.root, &self.from, &self.into, NOW)
        }

        fn now_there(&self, host: &str) -> Option<String> {
            std::fs::read_to_string(Caches::at(&self.into, host)).ok()
        }
    }

    impl Drop for Caches {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn said(last: u64, not_before: u64) -> String {
        format!("{{\"last_start_unix_ms\":{last},\"not_before_unix_ms\":{not_before}}}")
    }

    /// The later of each time is what the run finds, as the program writes it,
    /// and nothing of a host it may not reach.
    #[test]
    fn the_later_times_are_carried_for_the_hosts_a_run_may_reach() {
        let caches = Caches::new();
        caches.carry(&[HOST]).unwrap();
        assert_eq!(caches.now_there(HOST), None, "nothing said yet");
        for host in [HOST, "other.example"] {
            std::fs::write(Caches::at(&caches.from, host), said(NOW - 5, NOW + 60_000)).unwrap();
        }
        caches.carry(&["API.GLEIF.org", "../x", "*.example", ""]).unwrap();
        assert_eq!(caches.now_there(HOST).unwrap(), said(NOW - 5, NOW + 60_000));
        assert_eq!(caches.now_there("other.example"), None);

        std::fs::write(Caches::at(&caches.into, HOST), said(NOW, 0)).unwrap();
        caches.carry(&[HOST]).unwrap();
        assert_eq!(caches.now_there(HOST).unwrap(), said(NOW, NOW + 60_000), "each by itself");
        let left: Vec<_> = std::fs::read_dir(caches.into.join("pill-legal/ratelimit")).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, [format!("{HOST}.json").as_str()], "no lock and no half of a file is left");
    }

    /// What the program never writes is never carried: a time too far off, by
    /// itself; anything that is not its two numbers, or is too large.
    #[test]
    fn what_the_program_never_writes_is_left_out() {
        let caches = Caches::new();
        let from = Caches::at(&caches.from, HOST);
        for text in ["", "null", "[]", "not json", "{\"last_start_unix_ms\":\"x\"}", "{\"last_start_unix_ms\":1e300}", &format!("{}{}", said(NOW, NOW), " ".repeat(5000)), &said(NOW + 7_200_000, NOW + 7_200_000), &said(0, 0)] {
            std::fs::write(&from, text).unwrap();
            caches.carry(&[HOST]).unwrap();
            assert_eq!(caches.now_there(HOST), None, "{text:.60}");
        }
        std::fs::write(&from, said(NOW, NOW + 7_200_000)).unwrap();
        caches.carry(&[HOST]).unwrap();
        assert_eq!(caches.now_there(HOST).unwrap(), said(NOW, 0));
    }

    /// A pipe, a link, a hard link or a folder in a file's place, or a link on
    /// the way, is never read, waited on or written through.
    #[cfg(unix)]
    #[test]
    fn only_a_plain_file_is_read_and_nothing_is_written_through_a_link() {
        use std::os::unix::fs::symlink;
        let caches = Caches::new();
        let (from, real) = (Caches::at(&caches.from, HOST), caches.root.join("real"));
        std::fs::write(&real, said(NOW, NOW)).unwrap();
        let plant: [&dyn Fn(); 5] = [
            &|| assert!(std::process::Command::new("mkfifo").arg(&from).status().unwrap().success()),
            &|| symlink(&real, &from).unwrap(),
            &|| symlink("/dev/zero", &from).unwrap(),
            &|| std::fs::hard_link(&real, &from).unwrap(),
            &|| std::fs::create_dir(&from).unwrap(),
        ];
        for (at, plant) in plant.iter().enumerate() {
            plant();
            caches.carry(&[HOST]).unwrap();
            assert_eq!(caches.now_there(HOST), None, "{at}");
            let _ = std::fs::remove_file(&from);
            let _ = std::fs::remove_dir(&from);
        }

        // Where it is written: a link to a folder, then to a file.
        std::fs::write(&from, said(NOW, NOW)).unwrap();
        let outside = caches.root.join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::remove_dir_all(caches.into.join("pill-legal")).unwrap();
        symlink(&outside, caches.into.join("pill-legal")).unwrap();
        assert!(caches.carry(&[HOST]).is_err());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
        std::fs::remove_file(caches.into.join("pill-legal")).unwrap();
        std::fs::create_dir_all(caches.into.join("pill-legal/ratelimit")).unwrap();
        let theirs = caches.root.join("theirs");
        std::fs::write(&theirs, "mine").unwrap();
        symlink(&theirs, Caches::at(&caches.into, HOST)).unwrap();
        caches.carry(&[HOST]).unwrap();
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "mine");
        assert_eq!(caches.now_there(HOST).unwrap(), said(NOW, NOW), "the link itself is replaced");
    }

    /// A file another process is writing is left to it, and locks left
    /// everywhere hold no run up for long.
    #[test]
    fn a_file_another_holds_is_left_to_it() {
        let caches = Caches::new();
        let hosts: Vec<String> = (0..50).map(|n| format!("h{n}.example")).collect();
        let into = caches.into.join("pill-legal/ratelimit");
        std::fs::create_dir_all(&into).unwrap();
        for host in &hosts {
            std::fs::write(Caches::at(&caches.from, host), said(NOW, 0)).unwrap();
            std::fs::write(into.join(format!("{host}.lock")), "1:x\n").unwrap();
        }
        let started = std::time::Instant::now();
        caches.carry(&hosts.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        assert!(hosts.iter().all(|host| caches.now_there(host).is_none() && into.join(format!("{host}.lock")).is_file()));
    }

    /// What is put in the place of one host's file, or of its lock, keeps no other
    /// host's from being carried, however many of them there are before it.
    #[test]
    fn one_hosts_planted_file_or_lock_leaves_every_others_to_be_carried() {
        let caches = Caches::new();
        let into = caches.into.join("pill-legal/ratelimit");
        std::fs::create_dir_all(&into).unwrap();
        let planted: Vec<String> = (0..20).flat_map(|n| [format!("folder{n}.example"), format!("lock{n}.example"), format!("lock-folder{n}.example")]).collect();
        for host in &planted {
            std::fs::write(Caches::at(&caches.from, host), said(NOW, 0)).unwrap();
            let lock = into.join(format!("{host}.lock"));
            if host.starts_with("folder") {
                // Not empty, so that no rename takes its place on any system.
                std::fs::create_dir_all(Caches::at(&caches.into, host).join("x")).unwrap();
            } else if host.starts_with("lock-folder") {
                std::fs::create_dir(lock).unwrap();
            } else {
                std::fs::write(lock, "1:x\n").unwrap();
            }
        }
        std::fs::write(Caches::at(&caches.from, HOST), said(NOW, NOW + 60_000)).unwrap();
        let mut hosts: Vec<&str> = planted.iter().map(String::as_str).collect();
        hosts.push(HOST);
        let started = std::time::Instant::now();
        caches.carry(&hosts).unwrap();
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        assert_eq!(caches.now_there(HOST).unwrap(), said(NOW, NOW + 60_000));
        assert!(planted.iter().all(|host| caches.now_there(host).is_none()));
        let left: Vec<String> = std::fs::read_dir(&into).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).filter(|name| name.starts_with(".pill-") || *name == format!("{HOST}.lock") || name.starts_with("folder") && name.ends_with(".lock")).collect();
        assert!(left.is_empty(), "no lock of Pill's and no half of a file is left: {left:?}");
    }
}
