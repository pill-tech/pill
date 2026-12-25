//! What holds a channel plugin's process, whoever wrote it: the operating
//! system, not the plugin's word.
//!
//! - **Files.** It reads the system's folders, its own package, its program's
//!   and the `PATH`'s, the files its member approved
//!   (`permissions.files`) and what the host hands it ([`Exchange`]); it
//!   writes its own folder and nothing else. Never the hub's data (its keys,
//!   its record, other channels), nor the person's home.
//! - **Network.** One connection: to its [`crate::proxy::Proxy`], which
//!   reaches the hosts its member approved. It listens on nothing, and has no
//!   UDP and no socket to another program's path.
//! - **Processes.** It and all it starts are one tree, ended together
//!   ([`crate::rpc::Process`]).
//!
//! Linux: Landlock and seccomp, in a user and network namespace of its own
//! where the kernel gives one, else Landlock's TCP rules (the node's own
//! walls for an integration's run, [`pill_platform::confinement::linux`]).
//! macOS: Seatbelt. A plugin the member installed is never run where neither
//! can hold it; one shipped with pill.dev, whose code is the hub's own, still
//! is, with a warning, once each kind of walls was tried ([`start`]). Windows has no walls yet for a plugin: its process
//! tree and its proxy alone (`SECURITY.md`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use pill_platform::process::LaunchSpec;
use pill_platform::sealed_root;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::manifest::Permissions;
use crate::proxy::Proxy;
use crate::rpc::{Note, Process};

/// A plugin's process to start, and what it may reach.
pub(crate) struct Run<'a> {
    pub channel: &'a str,
    /// Its program, and the folder its package is in (where it runs).
    pub program: &'a Path,
    pub args: &'a [String],
    pub package: &'a Path,
    /// Its own folder: its home, written freely.
    pub data: &'a Path,
    /// Files passed to it and back; none for a check.
    pub exchange: Option<&'a Exchange>,
    pub approved: &'a Permissions,
    /// Shipped with pill.dev: run even where nothing can hold it.
    pub built_in: bool,
    /// The hub's data, never read but for what is named above.
    pub kept: &'a [PathBuf],
}

/// A plugin's process, what it notifies the host of, and its way out.
type Started = (Arc<Process>, UnboundedReceiver<Note>, Proxy);

/// Why a plugin did not start.
enum Failed {
    /// Its walls could not be put up on this machine.
    #[cfg_attr(windows, allow(dead_code))]
    Walls(String),
    /// Anything else: its program is not there, or does not run.
    Other(String),
}

impl From<String> for Failed {
    fn from(why: String) -> Self {
        Failed::Other(why)
    }
}

/// Starts `run` held, with the proxy that is its way out. Its notifications
/// arrive on the receiver, in order. Where this machine turns out not to put
/// one kind of walls up, the next it has is tried; past the last, one shipped
/// with pill.dev is started unheld, and no other is started. A plugin that
/// did not start for any other reason is never started with less.
pub(crate) async fn start(run: Run<'_>) -> Result<Started, String> {
    start_in(run, walls()).await
}

async fn start_in(run: Run<'_>, ways: Vec<Walls>) -> Result<Started, String> {
    // Its package and program are given to it whole: neither may be, or
    // have in it, what is the hub's alone.
    for own in [run.package, run.program] {
        if barred(&kept(&run), own, false) {
            return Err(format!("{} holds the hub's data, which no plugin may read", own.display()));
        }
    }
    let mut why = "this machine cannot hold a channel plugin to its own files and approved hosts (Linux needs Landlock, with unprivileged user namespaces or Linux 6.7 or later)".to_owned();
    for walls in ways {
        match started(&run, walls).await {
            Ok(started) => return Ok(started),
            Err(Failed::Other(why)) => return Err(why),
            Err(Failed::Walls(said)) => {
                eprintln!("pill-hub: channel {}'s plugin is not held this way: {said}", run.channel);
                why = said;
            }
        }
    }
    // Windows: no walls are built yet, for any plugin.
    if !run.built_in && !cfg!(windows) {
        return Err(format!("{why}; a plugin that did not come with pill.dev is never run unheld"));
    }
    eprintln!("pill-hub: channel {}'s plugin runs unheld: {why}", run.channel);
    started(&run, Walls::None).await.map_err(|failed| match failed {
        Failed::Walls(why) | Failed::Other(why) => why,
    })
}

async fn started(run: &Run<'_>, walls: Walls) -> Result<Started, Failed> {
    let absolute = |path: &Path| std::path::absolute(path).map_err(|err| format!("{}: {err}", path.display()));
    let program = absolute(run.program)?;
    let mut spec = LaunchSpec::new(&program).args(run.args).current_dir(absolute(run.package)?).env_clear();
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    spec = spec.env("PATH", &path).env("HOME", run.data).env("TMPDIR", run.data.join("tmp")).env("LANG", "C.UTF-8").env("PILL_CHANNEL", run.channel);
    match walls {
        #[cfg(target_os = "linux")]
        Walls::Namespace => {
            // The proxy listens on the plugin's own loopback: the child makes
            // that socket before it runs its program, and hands it back.
            use std::os::fd::{AsRawFd, OwnedFd};
            let (ours, theirs) = std::os::unix::net::UnixDatagram::pair().map_err(|err| format!("the plugin's network: {err}"))?;
            spec = spec.envs(crate::proxy::env(std::net::SocketAddr::from(([127, 0, 0, 1], linux::PORT))));
            let (spec, reached) = linux::held(spec, run, &path, linux::PORT, Some(theirs.as_raw_fd()))?;
            let (process, notes) = Process::launch(spec).map_err(|why| reached.failed(why))?;
            drop(theirs);
            let started = match pill_platform::confinement::linux::received_listener(&OwnedFd::from(ours)) {
                Ok(listener) => Proxy::on(listener, run.approved.clone()).map_err(Failed::Other),
                Err(err) => Err(Failed::Walls(format!("the plugin's network: {err}"))),
            };
            match started {
                Ok(proxy) => Ok((process, notes, proxy)),
                Err(why) => {
                    process.kill();
                    Err(why)
                }
            }
        }
        #[cfg(target_os = "linux")]
        Walls::Ports => {
            let proxy = Proxy::start(run.approved.clone()).await?;
            let (spec, reached) = linux::held(spec.envs(proxy.env()), run, &path, proxy.addr.port(), None)?;
            let (process, notes) = Process::launch(spec).map_err(|why| reached.failed(why))?;
            Ok((process, notes, proxy))
        }
        #[cfg(all(test, target_os = "linux"))]
        Walls::Refused => {
            let proxy = Proxy::start(run.approved.clone()).await?;
            let (spec, reached) = linux::entering(spec, || Err(std::io::Error::from_raw_os_error(libc::EPERM)))?;
            let (process, notes) = Process::launch(spec).map_err(|why| reached.failed(why))?;
            Ok((process, notes, proxy))
        }
        #[cfg(target_os = "macos")]
        Walls::Seatbelt => {
            let proxy = Proxy::start(run.approved.clone()).await?;
            let profile = seatbelt(&readable(run, &path).into_iter().chain(handed(run)).collect::<Vec<_>>(), &writable(run), &private(run), proxy.addr.port());
            spec = spec.envs(proxy.env()).wrapped(SANDBOX_EXEC, ["-p".to_owned(), profile]).map_err(|err| Failed::Walls(err.to_string()))?;
            let (process, notes) = Process::launch(spec)?;
            Ok((process, notes, proxy))
        }
        Walls::None => {
            let proxy = Proxy::start(run.approved.clone()).await?;
            let (process, notes) = Process::launch(spec.envs(proxy.env()))?;
            Ok((process, notes, proxy))
        }
    }
}

/// How this machine holds a plugin.
enum Walls {
    /// Linux: Landlock, in a namespace whose loopback has the proxy alone.
    #[cfg(target_os = "linux")]
    Namespace,
    /// Linux: Landlock, its TCP rules too.
    #[cfg(target_os = "linux")]
    Ports,
    #[cfg(target_os = "macos")]
    Seatbelt,
    /// A test's: ones this machine refuses to put up.
    #[cfg(all(test, target_os = "linux"))]
    Refused,
    /// Nothing but its process tree and the proxy it is told of ([`start`]
    /// alone says when).
    None,
}

/// How this machine can hold a plugin, the best first; none where it cannot.
fn walls() -> Vec<Walls> {
    #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(unused_mut))]
    let mut ways = Vec::new();
    #[cfg(target_os = "linux")]
    {
        use pill_platform::confinement::linux::{abi, userns_works};
        let abi = abi();
        if abi >= 1 && userns_works() {
            ways.push(Walls::Namespace);
        }
        if abi >= 4 {
            ways.push(Walls::Ports);
        }
    }
    #[cfg(target_os = "macos")]
    if Path::new(SANDBOX_EXEC).is_file() {
        ways.push(Walls::Seatbelt);
    }
    ways
}

/// `path` as named and as it really is. Of one not there (yet), what is
/// there of the way to it as that really is.
fn both_ways(path: &Path) -> Vec<PathBuf> {
    let mut out = vec![path.to_path_buf()];
    let real = path.ancestors().find_map(|above| Some(std::fs::canonicalize(above).ok()?.join(path.strip_prefix(above).ok()?)));
    out.extend(real.map(|real| real.components().collect()).filter(|real: &PathBuf| real != path));
    out
}

/// Whether `path`, by any of its names, holds one of `kept` or (`inside`) is
/// in one: all of its names are then kept from a plugin, since a rule on one
/// opens the very file.
fn barred(kept: &[PathBuf], path: &Path, inside: bool) -> bool {
    both_ways(path).iter().any(|way| kept.iter().any(|kept| kept.starts_with(way) || (inside && way.starts_with(kept))))
}

/// The hub's data, by every name of it.
fn kept(run: &Run<'_>) -> Vec<PathBuf> {
    run.kept.iter().flat_map(|kept| both_ways(kept)).collect()
}

/// The person's home, both ways: nothing of it is read for its own sake.
fn homes() -> Vec<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).filter(|home| home.is_absolute() && home.parent().is_some()).map(|home| both_ways(&home)).unwrap_or_default()
}

/// Folders and files a plugin reads and runs from beside the system's: its
/// package, its program with what is installed beside it, and the `PATH`'s.
/// Never the home, one above it, nor (unless named to it) the hub's data.
#[cfg_attr(windows, allow(dead_code))]
fn readable(run: &Run<'_>, path: &std::ffi::OsStr) -> Vec<PathBuf> {
    let (homes, kept) = (homes(), kept(run));
    let mut found: Vec<PathBuf> = Vec::new();
    let mut programs = vec![run.program.to_path_buf()];
    // A script's interpreter (`#!/usr/bin/env node`), wherever it lies: one
    // of its package's own, or none of the hub's.
    programs.extend(interpreters(run.program, path).into_iter().filter(|program| program.starts_with(run.package) || !barred(&kept, program, true)));
    for program in programs.iter().flat_map(|program| both_ways(program)) {
        found.extend(program.parent().map(beside).unwrap_or_default());
        found.push(program);
    }
    for dir in std::env::split_paths(path).filter(|dir| dir.is_absolute() && !barred(&kept, dir, true)) {
        found.extend(both_ways(&dir).iter().flat_map(|dir| beside(dir)));
    }
    let mut found: Vec<PathBuf> = found.iter().filter(|one| both_ways(one).iter().all(|way| way.parent().is_some()) && !barred(&homes, one, false) && !barred(&kept, one, true)).flat_map(|one| both_ways(one)).collect();
    // Named to it, wherever they lie: its package, and its program itself.
    found.extend(both_ways(run.package));
    found.extend(both_ways(run.program));
    let mut out: Vec<PathBuf> = Vec::new();
    for one in found.into_iter().filter(|one| one.exists()) {
        if !out.contains(&one) {
            out.push(one);
        }
    }
    out
}

/// A folder programs are in, and what they load from beside it: the `lib` of
/// a `bin`, and the whole of a version manager's own folder, whose programs
/// (`shims`, Volta's `bin`) run what is installed elsewhere in it. Never what
/// else is there (`~/.cargo/credentials.toml` beside `~/.cargo/bin`).
fn beside(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![dir.to_path_buf()];
    let Some(root) = dir.parent() else { return out };
    let named = |path: &Path, names: &[&str]| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| names.contains(&name));
    if named(dir, &["shims"]) || named(root, &[".volta", ".bun", ".deno"]) {
        out.push(root.to_path_buf());
    } else if named(dir, &["bin", "sbin"]) {
        out.extend(["lib", "lib64", "libexec", "pyvenv.cfg"].map(|name| root.join(name)));
    }
    out
}

/// The programs a script's `#!` line runs: the one it names, and the one
/// `/usr/bin/env` finds on `path`.
fn interpreters(script: &Path, path: &std::ffi::OsStr) -> Vec<PathBuf> {
    use std::io::Read;
    let mut head = Vec::new();
    let _ = std::fs::File::open(script).and_then(|file| file.take(512).read_to_end(&mut head));
    let Some(line) = head.strip_prefix(b"#!").and_then(|rest| rest.split(|byte| *byte == b'\n').next()) else { return Vec::new() };
    let line = String::from_utf8_lossy(line).into_owned();
    let mut words = line.split_whitespace();
    let Some(first) = words.next().map(PathBuf::from).filter(|first| first.is_absolute()) else { return Vec::new() };
    let mut out = Vec::new();
    if first.file_name().is_some_and(|name| name == "env") {
        let name = words.find(|word| !word.starts_with('-') && !word.contains('='));
        out.extend(name.and_then(|name| std::env::split_paths(path).map(|dir| dir.join(name)).find(|file| file.is_absolute() && file.is_file())));
    }
    out.push(first);
    out
}

/// Files its member approved that it may read (`permissions.files`): whole
/// paths, `~/` the person's home. Never the hub's data, by whatever name.
#[cfg_attr(windows, allow(dead_code))]
fn approved_files(run: &Run<'_>) -> Vec<PathBuf> {
    let home = homes().into_iter().next();
    let named = run.approved.files.iter().filter_map(|file| match file.strip_prefix("~/") {
        Some(rest) => home.as_ref().map(|home| home.join(rest)),
        None => Some(PathBuf::from(file)),
    });
    let kept = kept(run);
    named.filter(|file| file.is_absolute() && !file.components().any(|part| part == std::path::Component::ParentDir) && !barred(&kept, file, true)).flat_map(|file| both_ways(&file)).collect()
}

/// What it reads, never runs, beside [`readable`]: the files its member
/// approved, and those the host hands it.
#[cfg_attr(windows, allow(dead_code))]
fn handed(run: &Run<'_>) -> Vec<PathBuf> {
    approved_files(run).into_iter().chain(run.exchange.iter().flat_map(|exchange| both_ways(&exchange.outward))).collect()
}

/// The folders it writes, which no path of its own leads out of.
#[cfg_attr(windows, allow(dead_code))]
fn writable(run: &Run<'_>) -> Vec<PathBuf> {
    std::iter::once(run.data).chain(run.exchange.map(|exchange| exchange.inward.as_path())).flat_map(both_ways).collect()
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use pill_platform::confinement::linux::{abi, enter, proxied_plan, Access, Grant, UserNs, SYSTEM_RUN};
    use std::os::fd::RawFd;
    use std::sync::atomic::AtomicU32;

    /// How far a child came in putting its walls up, between its fork and
    /// its program: said in a page it shares with the hub.
    pub(super) struct Reached(std::ptr::NonNull<AtomicU32>);

    // SAFETY: the page is there until this is dropped, and is touched as the
    // atomic it is alone.
    unsafe impl Send for Reached {}
    // SAFETY: as above.
    unsafe impl Sync for Reached {}

    const BEGUN: u32 = 1;
    const UP: u32 = 2;

    impl Reached {
        fn new() -> Result<Reached, String> {
            // SAFETY: a new page of its own, whose zeroes are an atomic 0.
            let page = unsafe { libc::mmap(std::ptr::null_mut(), std::mem::size_of::<AtomicU32>(), libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED | libc::MAP_ANONYMOUS, -1, 0) };
            if page == libc::MAP_FAILED {
                return Err(format!("the plugin's walls: {}", std::io::Error::last_os_error()));
            }
            std::ptr::NonNull::new(page.cast()).map(Reached).ok_or_else(|| "the plugin's walls: no page".to_owned())
        }

        fn at(&self) -> &AtomicU32 {
            // SAFETY: see `Send`.
            unsafe { self.0.as_ref() }
        }

        /// Whose fault it is that the program did not start: its walls', if
        /// the child had begun them and not ended.
        pub(super) fn failed(&self, why: String) -> Failed {
            if self.at().load(Ordering::SeqCst) == BEGUN {
                Failed::Walls(format!("its walls did not go up: {why}"))
            } else {
                Failed::Other(why)
            }
        }
    }

    impl Drop for Reached {
        fn drop(&mut self) {
            // SAFETY: the page mapped in `new`, not used after.
            unsafe { libc::munmap(self.0.as_ptr().cast(), std::mem::size_of::<AtomicU32>()) };
        }
    }

    /// `spec` whose child does `enter` before its program runs. `enter` makes
    /// system calls alone, on data made before the fork.
    pub(super) fn entering(spec: LaunchSpec, enter: impl Fn() -> std::io::Result<()> + Send + Sync + 'static) -> Result<(LaunchSpec, Arc<Reached>), String> {
        let reached = Arc::new(Reached::new()?);
        let says = reached.clone();
        // SAFETY: the closure runs in the child between fork and exec: two
        // atomic stores in a page mapped before the fork, and `enter`.
        let spec = unsafe {
            spec.pre_exec(Arc::new(move || {
                says.at().store(BEGUN, Ordering::SeqCst);
                enter()?;
                says.at().store(UP, Ordering::SeqCst);
                Ok(())
            }))
        };
        Ok((spec, reached))
    }

    /// The proxy's port on a plugin's own loopback, where nothing else is.
    pub(super) const PORT: u16 = 3128;

    /// `spec` held to what `run` names and to the proxy on `port`; in a
    /// namespace of its own when the proxy's listening socket is to come
    /// back on `listen`.
    pub(super) fn held(spec: LaunchSpec, run: &Run<'_>, path: &std::ffi::OsStr, port: u16, listen: Option<RawFd>) -> Result<(LaunchSpec, Arc<Reached>), Failed> {
        let plan = proxied_plan(&grants(run, path), port, listen.map(|sock| UserNs::new(Some((port, sock)))), abi()).map_err(Failed::Walls)?;
        Ok(entering(spec, move || enter(&plan))?)
    }

    pub(super) fn grants(run: &Run<'_>, path: &std::ffi::OsStr) -> Vec<Grant> {
        let kept = kept(run);
        let mut out = Vec::new();
        let mut give = |path: PathBuf, access: Access| {
            if let Ok(meta) = std::fs::metadata(&path) {
                out.push(Grant { path, dir: meta.is_dir(), access });
            }
        };
        for path in SYSTEM_RUN {
            for path in clear(Path::new(path), &kept) {
                give(path, Access::ReadRun);
            }
        }
        // Where `/etc/resolv.conf`, `/etc/localtime` and their like lead.
        for link in ["/etc/resolv.conf", "/etc/hosts", "/etc/localtime"] {
            if let Ok(real) = std::fs::canonicalize(link) {
                give(real, Access::Read);
            }
        }
        for path in readable(run, path) {
            give(path, Access::ReadRun);
        }
        for path in handed(run) {
            give(path, Access::Read);
        }
        for path in writable(run) {
            give(path, Access::Write);
        }
        out
    }

    /// `path`, or where it holds something `kept`, what else is in it:
    /// Landlock gives folders whole and takes nothing back out of one.
    fn clear(path: &Path, kept: &[PathBuf]) -> Vec<PathBuf> {
        let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if kept.iter().any(|kept| real.starts_with(kept)) {
            return Vec::new();
        }
        if !kept.iter().any(|kept| kept.starts_with(&real)) {
            return vec![path.to_path_buf()];
        }
        let Ok(entries) = std::fs::read_dir(&real) else { return Vec::new() };
        // (A link's target is not in this folder: giving it whole would not
        // give that either.)
        entries.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_symlink())).flat_map(|entry| clear(&entry.path(), kept)).collect()
    }
}

#[cfg(target_os = "macos")]
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// What macOS keeps from a plugin of all it may read by default: the
/// person's home, every volume, the temporary folders, the Keychains and the
/// hub's data.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn private(run: &Run<'_>) -> Vec<PathBuf> {
    let shared = ["/Users", "/Volumes", "/private/tmp", "/private/var/folders", "/private/var/root", "/Library/Keychains"].map(PathBuf::from);
    homes().into_iter().chain(shared).chain(kept(run)).collect()
}

/// The Seatbelt profile of a plugin (the last rule that matches wins): it
/// writes `write` alone; of `private` it reads `read` and `write` alone; its
/// one connection is to `port` on this machine; and it asks nothing of the
/// Keychain, the resolver, launchd, another app or another process.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn seatbelt(read: &[PathBuf], write: &[PathBuf], private: &[PathBuf], port: u16) -> String {
    let quoted = |path: &Path| format!("\"{}\"", path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""));
    let all = |kind: &str, paths: &[PathBuf]| paths.iter().map(|path| format!("({kind} {})", quoted(path))).collect::<Vec<_>>().join(" ");
    let own: Vec<PathBuf> = read.iter().chain(write).cloned().collect();
    let mut above: Vec<PathBuf> = Vec::new();
    for dir in own.iter().flat_map(|path| path.ancestors().skip(1)) {
        if !above.iter().any(|known| known == dir) {
            above.push(dir.to_path_buf());
        }
    }
    const SERVICES: &[&str] = &[
        "com.apple.SecurityServer", "com.apple.securityd.xpc", "com.apple.secd", "com.apple.security.agent", "com.apple.security.authhost", "com.apple.security.KeychainStoring", "com.apple.ctkd.token-client",
        "com.apple.dnssd.service", "com.apple.mDNSResponder", "com.apple.mDNSResponderHelper",
    ];
    let services = SERVICES.iter().map(|name| format!("(global-name \"{name}\")")).collect::<Vec<_>>().join(" ");
    format!(
        "(version 1)\n(allow default)\n\
         (deny file-write* file-link)\n\
         (allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/tty\") (literal \"/dev/dtracehelper\") (regex #\"^/dev/fd/\"))\n\
         (deny file-read* {private})\n\
         (allow file-read-metadata {above})\n\
         (allow file-read* {own})\n\
         (allow file-write* {write})\n\
         (deny network*)\n\
         (allow network-outbound (remote tcp \"localhost:{port}\"))\n\
         (deny mach-lookup {services})\n\
         (deny job-creation)\n(deny appleevent-send)\n(deny lsopen)\n\
         (deny process-info*)\n(allow process-info* (target same-sandbox))\n(deny signal)\n(allow signal (target same-sandbox))\n(deny sysctl-read (sysctl-name-prefix \"kern.procargs\"))\n",
        private = all("subpath", private),
        above = all("literal", &above),
        own = all("subpath", &own),
        write = all("subpath", write),
    )
}

static MADE: AtomicU64 = AtomicU64::new(0);

/// This process's own mark in the names of the folders it makes. Its pid
/// alone is not one: a container's hub has the same at every start.
fn mark() -> &'static str {
    static MARK: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MARK.get_or_init(|| {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
        format!("{}x{nanos}", std::process::id())
    })
}

/// A folder of `kind` made new in `base` (itself made where it is not there),
/// the hub's alone from its first moment.
pub(crate) fn private_folder(base: &Path, kind: &str) -> Result<PathBuf, String> {
    let failed = |err: std::io::Error| format!("{}: {err}", base.display());
    sealed_root::create_dir_all_mode(base, 0o700).map_err(failed)?;
    for _ in 0..16 {
        let dir = base.join(format!("{kind}-{}-{}", mark(), MADE.fetch_add(1, Ordering::Relaxed)));
        match make_private(&dir) {
            Ok(()) => return Ok(dir),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(failed(err)),
        }
    }
    Err(format!("{}: no folder could be made there", base.display()))
}

/// One folder, made with its permissions, never given them after.
fn make_private(dir: &Path) -> std::io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// Where files pass between the host and one running plugin, which reads
/// nothing of the hub's: what the host hands it (`outward`, read alone) and
/// what it hands back (`inward`, written). The folder they are in is the
/// hub's, so neither can be put out of the way for a link. Removed with the
/// plugin's run.
pub(crate) struct Exchange {
    dir: PathBuf,
    outward: PathBuf,
    inward: PathBuf,
}

impl Drop for Exchange {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A file in an [`Exchange`], gone when dropped.
pub(crate) struct Passed {
    pub path: PathBuf,
    /// Its own folder, where it has one.
    folder: Option<PathBuf>,
}

impl Drop for Passed {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        if let Some(folder) = &self.folder {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

impl Exchange {
    /// A new one in `base`. What a hub that stopped short left there goes.
    pub fn new(base: &Path) -> Result<Exchange, String> {
        let dir = private_folder(base, "exchange")?;
        let exchange = Exchange { outward: dir.join("out"), inward: dir.join("in"), dir };
        for folder in [&exchange.outward, &exchange.inward] {
            make_private(folder).map_err(|err| format!("{}: {err}", folder.display()))?;
        }
        Ok(exchange)
    }

    /// Clears `base` of the folders of processes that are gone: once, as a
    /// host starts.
    pub fn sweep(base: &Path) {
        for entry in std::fs::read_dir(base).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let mut parts = name.split('-');
            if matches!(parts.next(), Some("exchange" | "probe")) && parts.next().is_some_and(|whose| whose != mark()) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    /// A copy of the plain file at `path` for the plugin to read, under its
    /// own name. Never a link's, and never the file itself: a plugin that
    /// could write it would write what the hub keeps.
    pub fn hand_out(&self, path: &Path) -> Result<Passed, String> {
        let failed = |err: std::io::Error| format!("{}: {err}", path.display());
        let mut from = sealed_root::open_no_follow(std::fs::OpenOptions::new().read(true), path, true).map_err(failed)?;
        if !from.metadata().map_err(failed)?.is_file() {
            return Err(format!("{} is not a plain file", path.display()));
        }
        let name = path.file_name().ok_or_else(|| format!("{} names no file", path.display()))?;
        let folder = private_folder(&self.outward, "file")?;
        let passed = Passed { path: folder.join(name), folder: Some(folder) };
        let mut to = sealed_root::create_new_no_follow(&passed.path, 0o600).map_err(failed)?;
        std::io::copy(&mut from, &mut to).map_err(failed)?;
        Ok(passed)
    }

    /// An empty file for the plugin to write, named as `dest` is.
    pub fn take_in(&self, dest: &Path) -> Result<Passed, String> {
        let name = dest.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let path = self.inward.join(format!("{}-{name}", MADE.fetch_add(1, Ordering::Relaxed)));
        sealed_root::create_new_no_follow(&path, 0o600).map_err(|err| format!("{}: {err}", path.display()))?;
        Ok(Passed { path, folder: None })
    }
}

/// Why a file a plugin wrote was not taken.
#[derive(Debug)]
pub(crate) enum NotTaken {
    /// It is not one it could have written: a link, or no plain file.
    Refused(String),
    /// More than was asked for.
    TooLarge,
    Failed(String),
}

/// Copies what a plugin wrote at `from` into `dest`, at most `most` bytes:
/// how many. Read from the one file opened, so nothing put in its place
/// meanwhile is read: a plain file with one name, never a link of either
/// kind (another name of a file the plugin may not read).
pub(crate) fn taken(from: &Path, dest: &Path, most: u64) -> Result<u64, NotTaken> {
    use std::io::Read;
    let failed = |path: &Path, err: std::io::Error| NotTaken::Failed(format!("{}: {err}", path.display()));
    let file = sealed_root::open_no_follow(std::fs::OpenOptions::new().read(true), from, true).map_err(|err| if sealed_root::is_link_or_not_dir(&err) { NotTaken::Refused("what it fetched is not a plain file".into()) } else { failed(from, err) })?;
    let meta = file.metadata().map_err(|err| failed(from, err))?;
    if !meta.is_file() || sealed_root::FileIdentity::links(&file).map_err(|err| failed(from, err))? != 1 {
        return Err(NotTaken::Refused("what it fetched is not a plain file".into()));
    }
    if meta.len() > most {
        return Err(NotTaken::TooLarge);
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut to = sealed_root::open_no_follow(&mut options, dest, false).map_err(|err| failed(dest, err))?;
    let copied = std::io::copy(&mut file.take(most.saturating_add(1)), &mut to).map_err(|err| failed(dest, err))?;
    if copied > most {
        return Err(NotTaken::TooLarge);
    }
    Ok(copied)
}

#[cfg(test)]
mod tests;
