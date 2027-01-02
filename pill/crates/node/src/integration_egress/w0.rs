//! The offline tier on Windows (W0, Phase 3B, wiki
//! `architecture/windows/phase3a/appcontainer-live-matrix` §4): a call from
//! elsewhere that names no host runs in an AppContainer of its own with no
//! network capability ([`pill_platform::appcontainer::spawn`]), loopback
//! included.
//!
//! - **One profile per run**, named under the install's prefix
//!   (`Pill.Run.<install hash>.<nonce>`), so its package SID is this run's
//!   alone and is used by one process only (the platform's one process per
//!   package SID per logon station: `node.lock` holds one node per data
//!   folder).
//! - **Scoped NTFS grants** to that package SID alone, explicit entries the
//!   run's teardown takes off again: the run's own folders read and written
//!   (never run from), its program's folders and files read (and run), its
//!   secret files read. Never a drive's root, the person's profile,
//!   `AppData`, `LocalAppData`, `ProgramData`, nor pill's data folder itself
//!   or a folder above one of them ([`refused_root`]): only folders inside
//!   them a run owns or reads. A read grant Windows refuses to this user
//!   (a system folder, an administrator's) is left out, never widened: the
//!   run then reads it only where every container may (`ALL APPLICATION
//!   PACKAGES`), or not at all.
//! - **A ledger** (`<data>/integrations/appcontainer/<profile>.json`) names
//!   the profile and every path granted before the first grant is made, and
//!   goes only once every grant is revoked and the profile deleted: a run
//!   a crash cut short is put right at the node's next start ([`reconcile`]).
//! - **Teardown** on every way out (its end, an error, a timeout, its caller
//!   giving up): its Job terminated and its process waited on, every grant
//!   revoked, its profile deleted, its ledger removed.
//!
//! **Accepted W0 residuals** (owner's sign-off `ask_01MAFBEY6X4SKJM0VHPFGGD872`,
//! live matrix N9): a capability-less AppContainer still opens
//! `\\.\pipe\epmapper` (every RPC service tested behind it refused) and the
//! session pipes some programs make for `ALL APPLICATION PACKAGES`
//! (Chromium's Crashpad). Neither reaches the network.
//!
//! **Hard invariant (N12):** Windows lets a container decrypt a user-scope
//! DPAPI blob it can read. Pill never places a DPAPI-sealed file inside a
//! run's folders (its working folder, its profile's, its secret files'):
//! every secret a run is given is written there in the clear, for that run
//! alone, and removed with it; the person's and pill's own DPAPI-sealed
//! files sit outside, under owner-only access lists the container is not
//! let through (N11). That nothing here seals a file is checked by a test
//! over this module and the run's preparation.

#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::{fs::File, sync::Arc, time::{Duration, Instant}};

#[cfg(windows)]
use pill_platform::appcontainer::{self, pool::Lease, Access, Confined, DesktopMode, Job, JobLimits, Launch, Patience, Profile, Stdio, DEFAULT_MITIGATIONS};
use serde::{Deserialize, Serialize};

#[cfg(windows)]
use super::w1::{self, Route};
use crate::integrations::Confine;
#[cfg(windows)]
use crate::integrations::unopened;

/// The folder under `<data>/integrations` a run's ledger is kept in.
pub(crate) const LEDGERS: &str = "appcontainer";
#[cfg(windows)]
/// How long a teardown waits for a terminated run's process to be gone
/// before it takes its grants off.
const GONE_WAIT: Duration = Duration::from_secs(5);
#[cfg(windows)]
/// The most ledgers one start puts right: a bound on the node's start.
const RECONCILE_MOST: usize = 256;

/// What a run's ledger keeps: its profile and every path it was granted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ledger {
    pub(crate) profile: String,
    pub(crate) paths: Vec<PathBuf>,
}

/// The folder a node's ledgers are kept in.
pub(crate) fn ledger_dir(install: &Path) -> PathBuf {
    install.join(crate::integrations::DIR).join(LEDGERS)
}

/// A path as it is compared: its real name where it exists
/// (`canonicalize`: `..`, links and 8.3 short names such as
/// `C:\Users\ABDULL~1` resolved), else its `.` and `..` taken lexically;
/// then either separator as `\`, without the verbatim or device prefix
/// (`\\?\`, `\\?\UNC\`, `\\.\`) and in one case, as Windows tells names
/// apart.
pub(crate) fn compared(path: &Path) -> String {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| lexical(path));
    let text = real.to_string_lossy().replace('/', "\\");
    let text = text.strip_prefix(r"\\?\UNC\").map(|rest| format!(r"\\{rest}")).unwrap_or_else(|| text.strip_prefix(r"\\?\").or_else(|| text.strip_prefix(r"\\.\")).unwrap_or(&text).to_owned());
    text.trim_end_matches('\\').to_ascii_lowercase()
}

/// `path` with its `.` and `..` taken as a walk takes them (never past
/// its root).
fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push(part);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// The folders a grant is never made on, nor on any folder above one: a
/// drive's root, the person's profile, `AppData`, `LocalAppData`,
/// `ProgramData` and pill's own data folder (`install`); and no folder
/// **directly in** the person's profile either (`~\.cargo`, `~\AppData`,
/// `~\scoop`, `~\.pill`: as Linux's `too_wide`), whose subtree holds a
/// tool's own credentials. Deeper folders a run owns or reads (pill's run
/// and profile folders, `%TEMP%\…`, a program's own `bin`) are granted
/// alone. Every path is compared by its real name ([`compared`]), so `..`
/// or a short name never slips past. Windows' own folder
/// (`SystemRoot`) is never granted either, nor any in it: every container
/// reads it already.
///
/// With no `USERPROFILE` to compare with, whose profile a path is in cannot
/// be told: everything is refused, and the run with it.
pub(crate) fn refused_root(path: &Path, install: &Path, var: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if !path.is_absolute() {
        return Some(format!("{} is not absolute: never granted to a run", path.display()));
    }
    let at = compared(path);
    // A drive's root (`c:`) or a share's (`\\host\share`).
    if !at.contains('\\') || (at.starts_with(r"\\") && at.matches('\\').count() <= 3) || lexical(path).parent().is_none() {
        return Some(format!("{} is a drive's root: never granted to a run", path.display()));
    }
    let root_of = |name: &str| var(name).filter(|v| !v.is_empty()).map(|v| compared(Path::new(&v))).filter(|root| !root.is_empty());
    let Some(profile) = root_of("USERPROFILE") else {
        return Some(format!("{} may be the person's profile (USERPROFILE is not set, so it cannot be told): never granted to a run", path.display()));
    };
    if let Some(system) = root_of("SystemRoot")
        && (at == system || at.starts_with(&format!("{system}\\")))
    {
        return Some(format!("{} is Windows' own: never granted to a run", path.display()));
    }
    let mut roots: Vec<(String, String)> = ["USERPROFILE", "APPDATA", "LOCALAPPDATA", "ProgramData", "SystemRoot", "ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(|name| root_of(name).map(|root| ((*name).to_owned(), root))).collect();
    roots.push(("pill's data folder".to_owned(), compared(install)));
    for (name, root) in &roots {
        // The root itself, or a folder above it.
        if *root == at || root.starts_with(&format!("{at}\\")) {
            return Some(format!("{} is {name} or holds it: never granted to a run", path.display()));
        }
    }
    if let Some(rest) = at.strip_prefix(&format!("{profile}\\"))
        && !rest.contains('\\')
    {
        return Some(format!("{} is a folder directly in the person's profile: never granted to a run", path.display()));
    }
    None
}

/// Writes a run's ledger whole or not at all: serialized first (a path it
/// cannot write refuses the run before any grant), then to a file of its
/// own beside it and renamed into place, so a crash never leaves an empty
/// or half-written one; its bytes on the disk before it takes its name, so
/// neither does a power cut.
pub(crate) fn write_ledger(dir: &Path, book: &Ledger) -> Result<PathBuf, String> {
    let bytes = serde_json::to_vec(book).map_err(|err| format!("the run's ledger could not be written: {err}"))?;
    std::fs::create_dir_all(dir).map_err(|err| format!("the run's ledger could not be written: {err}"))?;
    let ledger = dir.join(format!("{}.json", book.profile));
    let partial = dir.join(format!("{}.json.partial", book.profile));
    let written = std::fs::File::create(&partial)
        .and_then(|mut file| std::io::Write::write_all(&mut file, &bytes).and_then(|()| file.sync_all()))
        .and_then(|()| std::fs::rename(&partial, &ledger));
    if let Err(err) = written {
        let _ = std::fs::remove_file(&partial);
        return Err(format!("the run's ledger could not be written: {err}"));
    }
    Ok(ledger)
}

/// What a run is granted on one path (`pill_platform::appcontainer::Access`
/// on Windows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grant {
    /// Read, written, made and deleted in; never run from.
    ReadWrite,
    /// Read alone.
    Read,
    /// Read and run.
    ReadExecute,
}

#[cfg(windows)]
impl Grant {
    fn access(self) -> Access {
        match self {
            Grant::ReadWrite => Access::ReadWrite,
            Grant::Read => Access::Read,
            Grant::ReadExecute => Access::ReadExecute,
        }
    }
}

/// What a run is granted, in order, each path once at the widest access
/// it is given: its own folders read and written, its read folders read,
/// its program folders and files read and run. Paths are the same when
/// their real names are ([`compared`]: another case, `\\?\`, `..` or a
/// link): Windows adds the rights of two entries for one SID together, so a
/// folder told apart by its spelling alone would be written **and** run.
pub(crate) fn grants_of(confine: &Confine) -> Vec<(PathBuf, Grant)> {
    let mut out: Vec<(PathBuf, Grant)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut put = |path: &PathBuf, grant: Grant| {
        let name = compared(path);
        match names.iter().position(|have| *have == name) {
            Some(at) => {
                let was = &mut out[at].1;
                // ReadWrite and ReadExecute both widen Read; ReadWrite never
                // becomes ReadExecute (a run never runs what it writes).
                if *was == Grant::Read {
                    *was = grant;
                }
            }
            None => {
                names.push(name);
                out.push((path.clone(), grant));
            }
        }
    };
    for path in &confine.write {
        put(path, Grant::ReadWrite);
    }
    for path in &confine.read {
        put(path, Grant::Read);
    }
    for path in confine.exec_dirs.iter().chain(&confine.exec_files) {
        put(path, Grant::ReadExecute);
    }
    out
}

/// The environment a confined program is given: the run's own, and what
/// Windows itself needs to start a program (`SystemRoot`, `windir`,
/// `ComSpec`, `PATHEXT`, `SystemDrive`, the processor's names) where the
/// run gives none. `USERPROFILE` and `APPDATA` are the run's `HOME` where
/// it has one, else its folder: never the person's.
///
/// `LOCALAPPDATA` is not the program's to see but `CreateProcessW`'s to
/// read: Windows starts a container with its `LOCALAPPDATA`, `TEMP` and
/// `TMP` made `<that>\Packages\<profile>\AC` and `\AC\Temp`. So it is always
/// the node's own (`var`'s, [`node_var`]), whatever the run gives: there,
/// and nowhere else, that folder is there, made with the profile for its
/// package SID alone, and goes with it. Not known, it is left out, and
/// Windows starts nothing: never the run's home, under which the program's
/// `TEMP` would be a folder that is not there.
///
/// What a program sees of it is a path with the node user's folder name in
/// it, and what it may open there is its container's folder alone. That
/// folder is Windows' to give, not a grant of Pill's: a run may write a
/// program there and run it, as "never run from" holds only for the folders
/// Pill grants. It runs in the same container, Job and filters.
pub(crate) fn launch_env(env: &BTreeMap<String, String>, cwd: &Path, var: &dyn Fn(&str) -> Option<String>) -> Vec<(OsString, OsString)> {
    let mut out: BTreeMap<String, String> = env.clone();
    let has = |out: &BTreeMap<String, String>, name: &str| out.keys().any(|key| key.eq_ignore_ascii_case(name));
    let home = env.iter().find(|(name, _)| name.eq_ignore_ascii_case("HOME")).map(|(_, value)| value.clone()).filter(|home| !home.is_empty()).unwrap_or_else(|| cwd.to_string_lossy().into_owned());
    out.retain(|name, _| !name.eq_ignore_ascii_case("LOCALAPPDATA"));
    if let Some(local) = var("LOCALAPPDATA").filter(|local| !local.is_empty()) {
        out.insert("LOCALAPPDATA".to_owned(), local);
    }
    for name in ["USERPROFILE", "APPDATA"] {
        if !has(&out, name) {
            out.insert(name.to_owned(), home.clone());
        }
    }
    for name in ["SystemRoot", "windir", "ComSpec", "PATHEXT", "SystemDrive", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "OS"] {
        if !has(&out, name)
            && let Some(value) = var(name)
        {
            out.insert(name.to_owned(), value);
        }
    }
    out.into_iter().map(|(name, value)| (OsString::from(name), OsString::from(value))).collect()
}

/// The node's own variables, as a run's guard and its environment read them:
/// `LOCALAPPDATA` is where Windows says it is, whatever the variable does
/// (a container's own folders are made there), and the variable only where
/// Windows does not say.
#[cfg(windows)]
pub(crate) fn node_var(name: &str) -> Option<String> {
    if name == "LOCALAPPDATA"
        && let Ok(path) = appcontainer::known_folder(appcontainer::KnownFolder::LocalAppData)
        && let Ok(path) = path.into_os_string().into_string()
    {
        return Some(path);
    }
    std::env::var(name).ok()
}

/// Whether `program` may be started in a container: an absolute `.exe` or
/// `.com`, never a batch file (`cmd.exe` would read its arguments).
pub(crate) fn program_ok(program: &Path) -> Result<(), String> {
    let ext = program.extension().map(|ext| ext.to_string_lossy().to_ascii_lowercase());
    if !program.is_absolute() || !matches!(ext.as_deref(), Some("exe" | "com")) {
        return Err(format!("{} is not a program a call from elsewhere is started as on Windows (an absolute .exe): it is never run unconfined", program.display()));
    }
    Ok(())
}

/// A run's profile name: the install's prefix and a nonce of its own.
#[cfg(windows)]
fn profile_name(install: &Path) -> String {
    format!("{}{}", appcontainer::install_profile_prefix(install), &uuid::Uuid::new_v4().simple().to_string()[..20])
}

/// A confined run, started. Dropped, it is torn down: killed and every
/// process of it waited on, its grants revoked, its profile deleted (a pool
/// run's slot cleaned and given back), its ledger removed.
#[cfg(windows)]
pub(crate) struct Run {
    confined: Option<Confined>,
    /// Its slot in the proxied tier's pool; none for an offline run, whose
    /// profile is its own.
    slot: Option<Lease>,
    /// Its leave to use the broker, likewise.
    route: Option<Route>,
    job: Option<Arc<Job>>,
    profile: String,
    sid: appcontainer::Sid,
    granted: Vec<PathBuf>,
    ledger: PathBuf,
}

/// A started run and the near ends of its streams.
#[cfg(windows)]
pub(crate) struct Started {
    pub(crate) run: Run,
    pub(crate) stdin: Option<File>,
    pub(crate) stdout: File,
    pub(crate) stderr: File,
}

/// A run as an async caller holds it. Dropped (its caller gives up, or any
/// way out that says no more), the run is killed at once and torn down on
/// a thread that may block: a teardown waits on processes, and the runtime's
/// own threads never do.
#[cfg(windows)]
pub(crate) struct Guard {
    run: Option<Arc<Run>>,
    /// What the run uses while it lasts ([`Guard::holding`]).
    keeps: Option<Box<dyn Send>>,
}

#[cfg(windows)]
impl Guard {
    pub(crate) fn new(run: Run) -> Guard {
        Guard { run: Some(Arc::new(run)), keeps: None }
    }

    /// Keeps `what` (its folders, its secret files, its network) until the
    /// run is torn down, whichever way it ends: dropped after every process
    /// of it has ended and its grants are off, never while one may use it.
    pub(crate) fn holding(mut self, what: impl Send + 'static) -> Guard {
        self.keeps = Some(Box::new(what));
        self
    }

    /// The run, for a blocking wait of its own.
    pub(crate) fn run(&self) -> Arc<Run> {
        self.run.clone().expect("held until `end` or drop takes it, which end the guard")
    }

    pub(crate) fn kill(&self) {
        if let Some(run) = &self.run {
            run.kill();
        }
    }

    /// Kills it and waits until it is torn down.
    pub(crate) async fn end(mut self) {
        if let Some(torn) = self.tear() {
            let _ = torn.await;
        }
    }

    fn tear(&mut self) -> Option<tokio::task::JoinHandle<()>> {
        let run = self.run.take()?;
        run.kill();
        // One tuple: its fields are dropped in order, run or not.
        let held = (run, self.keeps.take());
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => Some(runtime.spawn_blocking(move || drop(held))),
            Err(_) => {
                drop(held);
                None
            }
        }
    }
}

#[cfg(windows)]
impl Drop for Guard {
    fn drop(&mut self) {
        self.tear();
    }
}

#[cfg(windows)]
impl Run {
    /// Waits up to `timeout` for its program to end: its exit code, or
    /// `None` while it runs. Blocks.
    pub(crate) fn wait(&self, timeout: Option<Duration>) -> std::io::Result<Option<u32>> {
        match &self.confined {
            Some(confined) => confined.wait(timeout),
            None => Ok(Some(1)),
        }
    }

    /// Kills it and everything it started.
    pub(crate) fn kill(&self) {
        if let Some(job) = &self.job {
            let _ = job.terminate(1);
        }
    }

    /// Its program's process id.
    #[cfg(test)]
    pub(crate) fn pid(&self) -> u32 {
        self.confined.as_ref().map_or(0, |confined| confined.pid)
    }

    /// Its profile's name.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn profile(&self) -> &str {
        &self.profile
    }
}

/// Logs where what this user may not delete was moved to out of a run's
/// folders (`of`): one folder for each deletion, whatever came of the rest.
#[cfg(windows)]
pub(crate) fn say_moved<'a>(of: &str, moved: impl IntoIterator<Item = &'a PathBuf>) {
    for path in moved {
        tracing::warn!(of, path = %path.display(), "a confined run left something this user may not delete: it was moved into this folder, unopened. It is tried again at each start; what stays, an administrator has to delete");
    }
}

/// Tries what earlier runs left and had to be moved away again, at the
/// node's start, before anything else is moved there: room for it, where any
/// of it can be deleted now. Never fails the start.
#[cfg(windows)]
pub fn retry_left_behind(install: &Path) {
    let own = install.join(crate::integrations::DIR).join(crate::integrations::LEFT_BEHIND);
    for (of, retried) in [("containers", appcontainer::retry_left_behind()), ("working folders", appcontainer::retry_shut(&own))] {
        match retried {
            Ok(appcontainer::Retried { deleted, kept, untried, first: Some((folder, why)) }) => {
                tracing::warn!(of, deleted, kept, untried, folder = %folder.display(), why, "what confined runs left and was moved away is still there in part, the first of it in this folder: it is tried again at the next start. If no program has it open, an administrator has to delete it");
            }
            Ok(appcontainer::Retried { deleted, untried, .. }) if untried > 0 => tracing::info!(of, deleted, untried, "not all that confined runs left and was moved away was tried, for want of time or as there is too much of it: the rest is tried at the next start"),
            Ok(appcontainer::Retried { deleted, .. }) if deleted > 0 => tracing::info!(of, deleted, "what confined runs left and was moved away is deleted now"),
            Ok(_) => {}
            Err(err) => tracing::warn!(of, "what confined runs left and was moved away could not be looked at: {err}"),
        }
    }
}

#[cfg(windows)]
impl Drop for Run {
    fn drop(&mut self) {
        // Nothing more of it is answered.
        drop(self.route.take());
        let mut clean = true;
        if let Some(job) = &self.job {
            let _ = job.terminate(1);
            // Every process of it, not its first alone: one still ending
            // holds its package SID and what it has open.
            match job.wait_empty(GONE_WAIT) {
                Ok(true) => {}
                Ok(false) => {
                    tracing::warn!(profile = %self.profile, "a confined run's processes were still ending {} seconds after they were killed", GONE_WAIT.as_secs());
                    clean = false;
                }
                Err(err) => {
                    tracing::warn!(profile = %self.profile, "whether a confined run's processes have ended cannot be read: {err}");
                    clean = false;
                }
            }
        }
        if let Some(confined) = self.confined.take() {
            let _ = confined.wait(Some(GONE_WAIT));
            drop(confined);
        }
        for path in &self.granted {
            if let Err(err) = appcontainer::revoke(path, &self.sid)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(path = %path.display(), "a confined run's grant could not be taken off: {err}");
                clean = false;
            }
        }
        // Its container's own folders and registry next, while the ledger
        // still says what is to be put right: a node stopped here, or a file
        // of it still open, and the next start does the rest.
        let mut aside = None;
        let emptied = match &self.slot {
            Some(slot) => slot.refresh(&mut aside),
            None => Profile::delete_within(&self.profile, &mut Patience::new(), &mut aside),
        };
        say_moved(&self.profile, &aside);
        if let Err(err) = emptied {
            tracing::warn!(profile = %self.profile, "what a confined run left in its container could not be deleted: {err}");
            clean = false;
        }
        // Kept for the next start's reconcile while anything is left.
        if clean
            && let Err(err) = std::fs::remove_file(&self.ledger)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(profile = %self.profile, "a confined run's ledger could not be removed: {err}");
            clean = false;
        }
        // Last of all: the next run may take it from here on, with a ledger
        // of the same name. One not clean is dropped as it is, which keeps
        // it out of use, and its ledger keeps it so over a restart.
        if let Some(slot) = self.slot.take()
            && clean
        {
            slot.give_back();
        }
    }
}

#[cfg(all(test, windows))]
thread_local! {
    /// How much longer a test has this thread's grants take.
    pub(crate) static GRANTS_TAKE: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

/// Starts `program` confined: its profile made (W0), or with `ticket` a
/// slot of the pool's leased (W1); its ledger written, its grants made,
/// then the program spawned in the container, the broker told of its Job
/// first. Fails closed: anything that cannot be made undoes what was, and
/// nothing runs; so too where the call's time is up before the program
/// would start ([`w1::Ticket::within`]), or its run is `called_off` by then
/// (its profile removed): looked at while it waits for a slot, before each
/// grant and last of all before the program starts. Blocks (for a slot, up to
/// [`w1::LEASE_WAIT`]).
#[cfg(windows)]
#[allow(clippy::too_many_arguments)] // a run's own parts, each named once
pub(crate) fn start(install: &Path, confine: &Confine, program: &Path, args: &[String], env: &BTreeMap<String, String>, cwd: &Path, stdin: bool, ticket: Option<w1::Ticket>, called_off: &dyn Fn() -> bool) -> Result<Started, String> {
    program_ok(program)?;
    let var = node_var;
    let grants = grants_of(confine);
    // A folder it writes that is refused refuses the run; one it only
    // reads or runs from is left out (never granted, never widened).
    let grants: Vec<(PathBuf, Grant)> = grants
        .into_iter()
        .filter_map(|(path, grant)| match refused_root(&path, install, &var) {
            None => Some(Ok((path, grant))),
            Some(why) if grant == Grant::ReadWrite => Some(Err(why)),
            Some(why) => {
                tracing::debug!("left out of a confined run's grants: {why}");
                None
            }
        })
        .collect::<Result<_, _>>()?;
    let until = ticket.as_ref().and_then(w1::Ticket::until);
    let (slot, profile, dir) = match &ticket {
        Some(ticket) => {
            let slot = ticket.lease(called_off)?;
            let profile = slot.profile().clone();
            (Some(slot), profile, w1::ledger_dir(install))
        }
        None => {
            let name = profile_name(install);
            let profile = Profile::ensure(&name, "Pill integration run", "A call from elsewhere, held offline").map_err(|err| {
                // Made, it may be, but not fit to run in.
                let _ = Profile::delete(&name);
                format!("the run's AppContainer could not be made: {err}")
            })?;
            (None, profile, ledger_dir(install))
        }
    };
    let name = profile.name().to_owned();
    let ledger = dir.join(format!("{name}.json"));
    let book = Ledger { profile: name.clone(), paths: grants.iter().map(|(path, _)| path.clone()).collect() };
    // Torn down from here on, whatever fails: `run` owns what is made.
    let mut run = Run { confined: None, slot, route: None, job: None, profile: name.clone(), sid: profile.sid().clone(), granted: Vec::new(), ledger: ledger.clone() };
    write_ledger(&dir, &book)?;
    for (path, grant) in &grants {
        w1::still_wanted(called_off())?;
        match appcontainer::grant(path, profile.sid(), grant.access()) {
            Ok(()) => run.granted.push(path.clone()),
            // A folder of the system's, or one this user may not change:
            // left as it is (a run then reads it as every container may,
            // or not at all), never widened. A folder the run writes must
            // be granted, or it does not run.
            Err(err) if *grant != Grant::ReadWrite && matches!(err.kind(), std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::NotFound) => {
                // Left as it was only if no entry was made before Windows
                // failed: a slot's package SID is the next run's too. (A
                // list that cannot be read was never changed: a grant reads
                // it first.)
                if appcontainer::names(path, profile.sid()).unwrap_or(false) {
                    run.granted.push(path.clone());
                    return Err(format!("{} was granted to the run in part and could not be left out: {err}", path.display()));
                }
                tracing::debug!(path = %path.display(), "left out of a confined run's grants: {err}");
            }
            Err(err) => {
                // Windows may have changed part of the folder before it
                // failed: taken off again with the rest.
                run.granted.push(path.clone());
                return Err(format!("{} could not be granted to the run: {err}", path.display()));
            }
        }
    }
    let piped = |on: bool| if on { Stdio::Piped } else { Stdio::Null };
    let launch = Launch {
        program: program.to_path_buf(),
        args: args.iter().map(OsString::from).collect(),
        cwd: cwd.to_path_buf(),
        env: launch_env(env, cwd, &var),
        stdin: piped(stdin),
        stdout: Stdio::Piped,
        stderr: Stdio::Piped,
        // None in either tier: a pool SID reaches the broker by its
        // loopback exemption, and a network capability would add nothing
        // but what the filters then have to block.
        capabilities: Vec::new(),
        lpac: false,
        no_child_processes: false,
        desktop: DesktopMode::Own,
        mitigations: DEFAULT_MITIGATIONS,
        limits: JobLimits::default(),
    };
    let job = Arc::new(Job::new(&launch.limits).map_err(|err| format!("the run's Job could not be made: {err}"))?);
    run.job = Some(job.clone());
    #[cfg(test)]
    std::thread::sleep(GRANTS_TAKE.get());
    // Its grants may have taken what was left of the call's time: never
    // started only to be killed. `run` gives the slot back, clean.
    w1::in_time(until, Instant::now())?;
    w1::still_wanted(called_off())?;
    run.route = ticket.map(|ticket| ticket.admit(job.clone()));
    let mut confined = appcontainer::spawn_in(&profile, &launch, job).map_err(|err| format!("{} could not start in its AppContainer: {err}", program.display()))?;
    let (stdin, stdout, stderr) = (confined.stdin.take(), confined.stdout.take(), confined.stderr.take());
    run.confined = Some(confined);
    // Both piped above, so both are there; were one not, the run had started.
    let stdout = stdout.ok_or_else(|| unopened("output"))?;
    let stderr = stderr.ok_or_else(|| unopened("error"))?;
    Ok(Started { run, stdin, stdout, stderr })
}

/// The ledger kept at `path`, where it is one of this install's (its
/// profile's name is `ours`). `Ok(None)`: read, and not one (no JSON, or
/// another's name), so it names nothing to touch. An error: not read this
/// time (another program holds it open), which says nothing of what it
/// names, so it is kept for the next start.
pub(crate) fn read_ledger(path: &Path, ours: &dyn Fn(&str) -> bool) -> std::io::Result<Option<Ledger>> {
    let bytes = std::fs::read(path)?;
    Ok(serde_json::from_slice::<Ledger>(&bytes).ok().filter(|book| ours(&book.profile)))
}

/// Takes every grant `book` names off again: what could not be.
#[cfg(windows)]
pub(crate) fn revoke_all(book: &Ledger) -> Vec<String> {
    let profile = match Profile::derive(&book.profile) {
        Ok(profile) => profile,
        Err(err) => return vec![format!("{}: {err}", book.profile)],
    };
    let revoked = |path: &PathBuf| match appcontainer::revoke(path, profile.sid()) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Some(format!("{}: {err}", path.display())),
        _ => None,
    };
    book.paths.iter().filter_map(revoked).collect()
}

/// Puts right what runs a crash cut short, at the node's start: each
/// ledger's grants revoked, its profile deleted and the ledger removed;
/// then every profile of this install's left with no ledger
/// ([`appcontainer::sweep_install`]). Bounded ([`RECONCILE_MOST`]
/// ledgers), and it waits for what another program holds no longer in all
/// than for one ([`Patience`]). One that cannot be put right holds up none
/// after it. Never fails the start: what it could not put right is said,
/// and left, with its ledger, for the next.
#[cfg(windows)]
pub fn reconcile(install: &Path) -> (Vec<String>, Vec<String>) {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    let dir = ledger_dir(install);
    let found: Vec<PathBuf> = std::fs::read_dir(&dir).map(|entries| entries.flatten().map(|entry| entry.path()).collect()).unwrap_or_default();
    // A ledger a crash cut short before its rename named nothing granted
    // yet ([`write_ledger`] runs before the first grant).
    for partial in found.iter().filter(|path| path.extension().is_some_and(|ext| ext == "partial")) {
        let _ = std::fs::remove_file(partial);
    }
    let mut ledgers: Vec<PathBuf> = found.into_iter().filter(|path| path.extension().is_some_and(|ext| ext == "json")).collect();
    ledgers.sort();
    let prefix = appcontainer::install_profile_prefix(install).to_ascii_lowercase();
    // Each ledger's grants first, then every profile once, and only then is
    // any waited for: one that is stuck takes nothing from the others.
    let mut books: Vec<(PathBuf, Ledger, bool, Option<PathBuf>)> = Vec::new();
    for path in ledgers.into_iter().take(RECONCILE_MOST) {
        let book = match read_ledger(&path, &|name| name.to_ascii_lowercase().starts_with(&prefix) && appcontainer::valid_name(name)) {
            Ok(Some(book)) => book,
            Ok(None) => {
                let _ = std::fs::remove_file(&path);
                continue;
            }
            Err(err) => {
                failed.push(format!("{}: not read ({err}), kept for the next start", path.display()));
                continue;
            }
        };
        let left = revoke_all(&book);
        let revoked = left.is_empty();
        failed.extend(left);
        books.push((path, book, revoked, None));
    }
    let mut patience = Patience::new();
    let mut stuck: Vec<String> = Vec::new();
    for ((path, book, revoked, aside), deleted) in appcontainer::in_rounds(books, &mut patience, std::thread::sleep, |(_, book, _, aside)| Profile::delete_within(&book.profile, &mut Patience::none(), aside)) {
        say_moved(&book.profile, &aside);
        match deleted {
            Ok(()) => {
                if revoked {
                    let _ = std::fs::remove_file(&path);
                    done.push(book.profile);
                }
            }
            Err(err) => {
                failed.push(format!("{}: {err}", book.profile));
                stuck.push(book.profile);
            }
        }
    }
    // But those just tried and said.
    let keep: Vec<&str> = stuck.iter().map(String::as_str).collect();
    match appcontainer::sweep_install(install, &keep, &mut patience) {
        Ok(swept) => {
            say_moved("a run with no ledger", &swept.moved);
            done.extend(swept.deleted);
            failed.extend(swept.failed);
        }
        Err(err) => failed.push(format!("the install's profiles: {err}")),
    }
    (done, failed)
}
