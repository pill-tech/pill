//! The Node.js an npm harness is installed and run with.
//!
//! Most harnesses Pill ships are npm packages, and a new Mac, Windows PC or
//! Linux desktop has no Node.js at all. One the person installed is used
//! where it is there and new enough for the harness; else the LTS
//! `pill/packaging/harness-pins.json` pins is fetched from nodejs.org into
//! the harnesses folder and used from there alone: it is put on no `PATH`,
//! and nothing outside `<harnesses>/_node` is written.
//!
//! - **Looked for everywhere a person's Node.js is.** The process's `PATH`,
//!   the usual folders, every version manager's, and the login shell's
//!   `PATH` last (asking it runs a shell; a macOS app started by Finder has
//!   a `PATH` of the system's folders alone).
//! - **Asked before it is trusted.** A `node` that does not start, or whose
//!   version the harness does not take, is passed over ([`Wants`]).
//! - **Never a path that goes.** A version manager's shim runs whichever
//!   Node.js the folder it is called in asks for, and an fnm shell's folder
//!   ends with that shell: the real `node` behind either is named instead.
//! - **Verified, atomic, once.** The archive's SHA-256 is checked as it
//!   streams in, it is unpacked and started in a `.tmp-node-*` folder, its
//!   marker written last, and that folder renamed into place. Installers
//!   running at once wait on one lock, so it is fetched once.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::harness_install::{HARNESS_PINS_JSON, INSTALL_MARKER, TmpGuard};

/// Where the managed Node.js is, in a harnesses folder: `_node/<version>`.
/// No harness is named so (`harness_id`s have no `_`).
pub const NODE_DIR: &str = "_node";
/// What a Node.js download says it is.
const USER_AGENT: &str = "pill-node";
/// How long a `node` or `npm` found has to answer a question that needs no
/// network. A new binary's first start waits on the OS's malware scan.
pub(crate) const PROBE_WAIT: Duration = Duration::from_secs(20);
/// The most an archive may unpack to, and the most entries it may have.
const UNPACKED_CAP: u64 = 1024 * 1024 * 1024;
const ENTRIES_CAP: usize = 100_000;
/// The archive's top folders no harness needs: C headers and manuals, which
/// are most of its files.
const LEFT_OUT: &[&str] = &["include", "share"];

/// The Node.js versions a harness takes: its package's `engines.node`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wants {
    said: String,
    any: Vec<semver::VersionReq>,
}

impl Wants {
    /// `^22.13.0 || >=24`: any of the ranges.
    pub fn parse(said: &str) -> anyhow::Result<Wants> {
        let any = said.split("||").map(|range| semver::VersionReq::parse(range.trim())).collect::<Result<_, _>>().map_err(|err| anyhow::anyhow!("{said:?} is no range of Node.js versions: {err}"))?;
        Ok(Wants { said: said.to_owned(), any })
    }

    pub fn takes(&self, version: &semver::Version) -> bool {
        self.any.is_empty() || self.any.iter().any(|range| range.matches(version))
    }
}

/// The Node.js build pinned for each platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodePin {
    pub version: String,
    /// Its archive's address and SHA-256 (lowercase hex), by platform
    /// ([`crate::harness_install::platform`]).
    pub platforms: BTreeMap<String, (String, String)>,
}

/// The pinned Node.js, read once from the pins file.
pub fn node_pin() -> &'static NodePin {
    static PIN: std::sync::OnceLock<NodePin> = std::sync::OnceLock::new();
    PIN.get_or_init(|| parse_pin(HARNESS_PINS_JSON).expect("pill/packaging/harness-pins.json pins Node.js"))
}

fn parse_pin(text: &str) -> anyhow::Result<NodePin> {
    let all: serde_json::Value = serde_json::from_str(text)?;
    let node = &all["node"];
    let version = node["version"].as_str().ok_or_else(|| anyhow::anyhow!("Node.js has no pinned version"))?.to_owned();
    semver::Version::parse(&version)?;
    anyhow::ensure!(node["digest"].as_str() == Some("sha256"), "Node.js: its digest is not sha256");
    let platforms = crate::harness_install::pinned_platforms("node", &node["platforms"])?;
    Ok(NodePin { version, platforms })
}

/// A Node.js found, or fetched: the `npm` to install with and the `node`
/// that runs it and what it installs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runtime {
    /// None: an `npm` with no `node` beside it, which finds one itself.
    pub node: Option<PathBuf>,
    /// npm's launcher, or its `npm-cli.js`, which `node` runs.
    pub npm: PathBuf,
    /// The one in [`NODE_DIR`].
    pub managed: bool,
}

impl Runtime {
    /// `npm`, its `node`'s folder first on `PATH` (so `#!/usr/bin/env node`,
    /// its own and an install script's, finds that one). An `npm-cli.js` is
    /// run by `node` itself: on Windows never through `npm.cmd`, whose
    /// arguments `cmd.exe` would read in its own way.
    pub fn npm_command(&self) -> Command {
        let mut command = match &self.node {
            Some(node) if self.npm.extension().is_some_and(|ext| ext == "js") => {
                let mut command = Command::new(node);
                command.arg(&self.npm);
                command
            }
            _ => Command::new(&self.npm),
        };
        if let Some(bin) = self.node.as_deref().unwrap_or(&self.npm).parent() {
            command.env("PATH", crate::harness_install::path_with_first(bin, std::env::var_os("PATH").as_deref()));
        }
        command
    }

    /// Whether its `npm` starts at all.
    pub fn npm_starts(&self) -> bool {
        let mut command = self.npm_command();
        command.arg("--version");
        said_within(command, PROBE_WAIT).is_some()
    }
}

/// Where Node.js is usually installed besides `PATH` and the version
/// managers' folders.
pub const STANDARD_DIRS: &[&str] = &["/opt/node/24/bin", "/opt/homebrew/bin", "/usr/local/bin"];

/// What `node` says it is: its version, and the real file behind a shim.
pub type Asked = Option<(semver::Version, PathBuf)>;

/// Where a search looks, so a test can say.
pub struct Look<'a> {
    pub var: &'a dyn Fn(&str) -> Option<OsString>,
    pub standard: &'a [&'a str],
    /// The login shell's `PATH` (on Windows the registry's), asked last.
    pub login: &'a dyn Fn() -> Option<OsString>,
    pub ask: &'a dyn Fn(&Path) -> Asked,
}

/// This machine's own, as it is.
fn here<T>(search: impl FnOnce(&Look<'_>) -> T) -> T {
    search(&Look { var: &|name| std::env::var_os(name), standard: STANDARD_DIRS, login: &zeron_harness::shell_env::user_path, ask: &ask })
}

/// The Node.js a harness that `wants` it is installed with: the machine's
/// own, else the managed one in `dir` where it is there already.
pub fn find(dir: &Path, wants: &Wants) -> Option<Runtime> {
    here(|look| find_in(look, dir, node_pin(), wants, false))
}

/// The `node` to run a harness's script with, found as [`find`] does.
pub fn find_node(dir: &Path, wants: &Wants) -> Option<PathBuf> {
    here(|look| find_in(look, dir, node_pin(), wants, true))?.node
}

/// [`find`], or the pinned one fetched into `dir`.
pub fn ensure(dir: &Path, wants: &Wants) -> anyhow::Result<Runtime> {
    match find(dir, wants) {
        Some(found) => Ok(found),
        None => fetch(dir),
    }
}

/// `with_node`: only one whose `node` is known.
pub fn find_in(look: &Look<'_>, dir: &Path, pin: &NodePin, wants: &Wants, with_node: bool) -> Option<Runtime> {
    let split = |path: Option<OsString>| -> Vec<PathBuf> { path.map(|path| std::env::split_paths(&path).collect()).unwrap_or_default() };
    let mut seen = std::collections::HashSet::new();
    let mut first = |dirs: Vec<PathBuf>| {
        dirs.into_iter()
            // Never looked up from the folder this happens to run in.
            .filter(|dir| dir.is_absolute() && seen.insert(dir.clone()))
            .find_map(|dir| runtime_in(&dir, wants, look.ask).filter(|found| !with_node || found.node.is_some()))
    };
    let mut dirs = split((look.var)("PATH"));
    dirs.extend(look.standard.iter().map(PathBuf::from));
    dirs.extend(zeron_harness::node_manager_bins(&|name: &str| (look.var)(name)));
    if cfg!(windows) {
        // Where the Node.js installer puts it: a service's `PATH` may not
        // name it.
        for name in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
            dirs.extend((look.var)(name).filter(|dir| !dir.is_empty()).map(|dir| PathBuf::from(dir).join("nodejs")));
        }
    }
    first(dirs).or_else(|| first(split((look.login)()))).or_else(|| managed_in(dir, pin).filter(|_| pinned_takes(pin, wants)))
}

fn pinned_takes(pin: &NodePin, wants: &Wants) -> bool {
    semver::Version::parse(&pin.version).is_ok_and(|version| wants.takes(&version))
}

/// The Node.js whose commands are in `dir`, where it has an `npm`, and its
/// `node` starts and is one the harness takes.
fn runtime_in(dir: &Path, wants: &Wants, ask: &dyn Fn(&Path) -> Asked) -> Option<Runtime> {
    let npm = npm_in(dir)?;
    let Some(node) = node_in(dir) else { return Some(Runtime { node: None, npm, managed: false }) };
    let (version, real) = ask(&node)?;
    if !wants.takes(&version) {
        return None;
    }
    if !goes(dir) {
        return Some(Runtime { node: Some(node), npm, managed: false });
    }
    let npm = real.parent().and_then(npm_in).unwrap_or(npm);
    Some(Runtime { node: Some(real), npm, managed: false })
}

/// Whether what is in `dir` is not to be named in a harness's wrapper: a
/// version manager's shims (mise, asdf, nodenv, Volta), or an fnm shell's
/// own folder.
fn goes(dir: &Path) -> bool {
    dir.components().any(|part| {
        let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        name == "shims" || name == ".volta" || name == "volta" || name.starts_with("fnm_multishells")
    })
}

fn node_in(dir: &Path) -> Option<PathBuf> {
    Some(dir.join(format!("node{}", std::env::consts::EXE_SUFFIX))).filter(|node| crate::setup::runnable(node))
}

/// `npm` in `dir`: its launcher; on Windows the `npm-cli.js` that is beside
/// its `node.exe` ([`Runtime::npm_command`]).
fn npm_in(dir: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        node_in(dir)?;
        return Some(windows_npm_cli(dir)).filter(|cli| cli.is_file());
    }
    Some(dir.join("npm")).filter(|npm| crate::setup::runnable(npm))
}

fn windows_npm_cli(root: &Path) -> PathBuf {
    root.join("node_modules").join("npm").join("bin").join("npm-cli.js")
}

/// Asks `node` its version and its own path, from the person's home (a shim
/// there takes their default version, never a project's).
fn ask(node: &Path) -> Asked {
    let mut command = Command::new(node);
    command.args(["-p", "process.version + '\\n' + process.execPath"]).env_remove("NODE_OPTIONS");
    if let Some(home) = std::env::home_dir().filter(|home| home.is_dir()) {
        command.current_dir(home);
    }
    let said = said_within(command, PROBE_WAIT)?;
    let mut lines = said.lines().map(str::trim).filter(|line| !line.is_empty());
    let version = semver::Version::parse(lines.next()?.trim_start_matches('v')).ok()?;
    let real = PathBuf::from(lines.next()?);
    real.is_absolute().then_some((version, real))
}

/// What `command` writes on its output, where it ends well within `wait`
/// ([`output_within`]).
fn said_within(command: Command, wait: Duration) -> Option<String> {
    let output = output_within(command, wait).filter(|output| output.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `command`'s status and the end of what it writes, where it ends within
/// `wait`, well or not; ended with all it started, and none, otherwise.
pub(crate) fn output_within(mut command: Command, wait: Duration) -> Option<std::process::Output> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = crate::harness_install::spawn_written(&mut command).ok()?;
    let mut ends = crate::connections::Ends::new(Some(child.id()));
    let (stdout, stderr) = (crate::harness_install::drain(child.stdout.take()), crate::harness_install::drain(child.stderr.take()));
    let until = std::time::Instant::now() + wait;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if std::time::Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
            _ => break None,
        }
    };
    ends.fire();
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let status = status?;
    let stdout = stdout.recv_timeout(Duration::from_secs(2)).ok()?;
    let stderr = stderr.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    Some(std::process::Output { status, stdout, stderr })
}

// --- the managed one ---------------------------------------------------------

/// The managed Node.js in the harnesses folder `dir`, where its install is
/// complete: its marker holds the digest pinned here.
fn managed_in(dir: &Path, pin: &NodePin) -> Option<Runtime> {
    let (_, sha) = pin.platforms.get(crate::harness_install::platform()?)?;
    let root = dir.join(NODE_DIR).join(&pin.version);
    let marker = std::fs::read_to_string(root.join(INSTALL_MARKER)).ok()?;
    (marker.trim() == format!("sha256:{sha}")).then_some(())?;
    unpacked(&root)
}

/// The Node.js unpacked at `root`, laid out as its archive for this
/// platform is. Its npm is always run by its own `node`.
fn unpacked(root: &Path) -> Option<Runtime> {
    let (node, npm) = if cfg!(windows) {
        (root.join("node.exe"), windows_npm_cli(root))
    } else {
        (root.join("bin").join("node"), root.join("lib").join("node_modules").join("npm").join("bin").join("npm-cli.js"))
    };
    (crate::setup::runnable(&node) && npm.is_file()).then_some(Runtime { node: Some(node), npm, managed: true })
}

/// The pinned Node.js in the harnesses folder `dir`, fetched there now
/// unless it is there.
pub fn fetch(dir: &Path) -> anyhow::Result<Runtime> {
    fetch_pin(dir, node_pin())
}

/// [`fetch`], of `pin`.
pub fn fetch_pin(dir: &Path, pin: &NodePin) -> anyhow::Result<Runtime> {
    let platform = crate::harness_install::platform();
    let (url, sha) = platform.and_then(|platform| pin.platforms.get(platform)).ok_or_else(|| {
        anyhow::anyhow!("no npm was found, and Node.js has no build Pill can fetch for this platform ({}-{}): install Node.js first", std::env::consts::OS, std::env::consts::ARCH)
    })?;
    if let Some(there) = managed_in(dir, pin) {
        return Ok(there);
    }
    let root = dir.join(NODE_DIR);
    std::fs::create_dir_all(&root).map_err(|err| anyhow::anyhow!("cannot make {}: {err}", root.display()))?;
    // Installers of several harnesses run at once after onboarding: one
    // fetches, the rest wait and find it. Where the disk takes no lock each
    // fetches its own, and the rename below keeps the first.
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(root.join(".lock"));
    let held = lock.as_ref().ok().filter(|file| file.lock().is_ok());
    if let Some(there) = managed_in(dir, pin) {
        return Ok(there);
    }
    if held.is_some() {
        // What an installer killed as it fetched left: no other is at it now.
        for left in std::fs::read_dir(&root)?.flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with(".tmp-node-")) {
            drop(TmpGuard::new(left.path()));
        }
    }
    println!("No Node.js this harness can use was found: fetching Node.js {} for Pill's own use", pin.version);
    let staging = root.join(format!(".tmp-node-{}-{}-{}", pin.version, std::process::id(), uuid::Uuid::new_v4().simple()));
    let mut guard = TmpGuard::new(staging.clone());
    std::fs::create_dir(&staging)?;
    let archive = staging.join(".download");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(crate::harness_install::download_verified(url, sha, &archive, USER_AGENT)).map_err(|err| anyhow::anyhow!("Node.js {} could not be fetched: {err:#}", pin.version))?;
    if url.ends_with(".zip") { unpack_zip(&archive, &staging) } else { unpack_tar_gz(&archive, &staging) }.map_err(|err| anyhow::anyhow!("Node.js {} could not be unpacked: {err:#}", pin.version))?;
    std::fs::remove_file(&archive)?;
    let made = unpacked(&staging).ok_or_else(|| anyhow::anyhow!("{url} holds no node and npm where they are expected"))?;
    let said = made.node.as_deref().and_then(ask).map(|(version, _)| version.to_string());
    anyhow::ensure!(
        said.as_deref() == Some(pin.version.as_str()),
        "Node.js {} was fetched but does not start on this machine: install Node.js with its own installer or your system's packages, then try again",
        pin.version
    );
    std::fs::write(staging.join(INSTALL_MARKER), format!("sha256:{sha}\n"))?;
    let folder = root.join(&pin.version);
    if managed_in(dir, pin).is_none() {
        crate::harness_install::put_folder(&staging, &folder)?;
        guard.disarm();
    }
    managed_in(dir, pin).ok_or_else(|| anyhow::anyhow!("Node.js {} was installed but is not at {}", pin.version, folder.display()))
}

/// Where an entry of the archive goes under `into`: its path less the one
/// folder the archive holds. None: nothing of it is kept. An error: a path
/// that would leave `into`, or one with a `:` in any part, on every system:
/// past a path's start Windows still takes `C:x` for a plain name, but joining
/// it drops all that came before, and `a:b` is another stream of the file `a`.
fn place(into: &Path, name: &Path) -> anyhow::Result<Option<PathBuf>> {
    let mut parts = Vec::new();
    for part in name.components() {
        match part {
            Component::Normal(part) if !part.as_encoded_bytes().contains(&b':') => parts.push(part),
            Component::CurDir => {}
            _ => anyhow::bail!("an unsafe path ({})", name.display()),
        }
    }
    match parts.get(1) {
        None => Ok(None),
        Some(top) if LEFT_OUT.iter().any(|out| OsStr::new(out) == *top) => Ok(None),
        Some(_) => Ok(Some(parts[1..].iter().fold(into.to_path_buf(), |path, part| path.join(part)))),
    }
}

/// What may still be unpacked: [`ENTRIES_CAP`] entries of [`UNPACKED_CAP`]
/// bytes in all.
struct Left {
    entries: usize,
    bytes: u64,
}

impl Left {
    fn new() -> Left {
        Left { entries: ENTRIES_CAP, bytes: UNPACKED_CAP }
    }

    /// One more entry, of `bytes`.
    fn take(&mut self, bytes: u64) -> anyhow::Result<()> {
        let left = self.entries.checked_sub(1).zip(self.bytes.checked_sub(bytes));
        (self.entries, self.bytes) = left.ok_or_else(|| anyhow::anyhow!("it is larger than Node.js ever is"))?;
        Ok(())
    }
}

/// `from` written to the new file `to`: how many bytes it came to.
fn write_out(from: &mut impl std::io::Read, to: &Path, mode: Option<u32>) -> anyhow::Result<u64> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    let bytes = std::io::copy(from, &mut file)?;
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(mode & 0o755 | 0o600))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(bytes)
}

/// Its links are made last, each in a folder made before any of them: no
/// file, folder or link is ever put through a link of the archive's, wherever
/// that one leads.
fn unpack_tar_gz(archive: &Path, into: &Path) -> anyhow::Result<()> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(std::io::BufReader::new(std::fs::File::open(archive)?)));
    let mut left = Left::new();
    let mut links = Vec::new();
    for entry in tar.entries()? {
        let mut entry = entry?;
        // As its header says: the reader gives no more of it than that.
        left.take(entry.size())?;
        let name = entry.path()?.into_owned();
        let Some(to) = place(into, &name)? else { continue };
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            std::fs::create_dir_all(&to)?;
        } else if kind.is_file() {
            let mode = entry.header().mode().ok();
            write_out(&mut entry, &to, mode)?;
        } else if kind.is_symlink() {
            let link = entry.link_name()?.ok_or_else(|| anyhow::anyhow!("a link to nothing ({})", name.display()))?;
            anyhow::ensure!(stays_in(into, &to, &link), "a link that leaves it ({} to {})", name.display(), link.display());
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            links.push((link.into_owned(), to));
        } else {
            anyhow::bail!("neither a file, a folder nor a link ({})", name.display());
        }
    }
    // `npm` and `npx` in `bin`: only for what an install script runs.
    #[cfg(unix)]
    for (link, to) in links {
        std::os::unix::fs::symlink(&link, &to).map_err(|err| anyhow::anyhow!("a link that could not be made ({}): {err}", to.display()))?;
    }
    Ok(())
}

/// Whether a relative link at `at` to `link` ends inside `into`. A `..` after
/// a name is refused: that name may itself be a link, and `..` then climbs
/// from where it leads, not from here.
fn stays_in(into: &Path, at: &Path, link: &Path) -> bool {
    let Some(Ok(from)) = at.parent().map(|parent| parent.strip_prefix(into)) else { return false };
    let (mut depth, mut named) = (from.components().count(), false);
    for part in link.components() {
        match part {
            Component::Normal(_) => named = true,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 && !named => depth -= 1,
            _ => return false,
        }
    }
    true
}

/// Whether a zip entry is a folder, else a plain file; what it is instead,
/// where it is neither. Its Unix file type is read from the mode the zip
/// reader gives and from the upper half of its external attributes itself
/// (some versions of the reader leave it out of an entry that says MS-DOS made
/// it), and is refused by either. Whatever its name, its type or its MS-DOS
/// folder attribute calls a folder is one, and holds no bytes.
pub(crate) fn zip_entry_is_dir<R: std::io::Read + ?Sized>(entry: &zip::read::ZipFile<'_, R>) -> Result<bool, &'static str> {
    use zip::HasZipMetadata as _;
    let attributes = entry.get_metadata().external_attributes;
    let types = [entry.unix_mode().unwrap_or(0), attributes >> 16].map(|mode| mode & 0o170_000);
    if types.iter().any(|kind| !matches!(kind, 0 | 0o040_000 | 0o100_000)) {
        return Err("a link or special file");
    }
    let dir = entry.is_dir() || attributes & 0x10 != 0 || types.contains(&0o040_000);
    if dir && entry.size() != 0 {
        return Err("a folder that holds bytes");
    }
    if !dir && !entry.is_file() {
        return Err("not a plain file");
    }
    Ok(dir)
}

fn unpack_zip(archive: &Path, into: &Path) -> anyhow::Result<()> {
    unpack_zip_within(archive, into, Left::new())
}

/// [`unpack_zip`], of no more than is `left`.
fn unpack_zip_within(archive: &Path, into: &Path, mut left: Left) -> anyhow::Result<()> {
    use std::io::Read as _;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(archive)?))?;
    for at in 0..zip.len() {
        let mut entry = zip.by_index(at)?;
        // What it says it unpacks to, which it is held to as it is written.
        left.take(0)?;
        let size = entry.size();
        anyhow::ensure!(size <= left.bytes, "it is larger than Node.js ever is");
        // Its name itself is asked for a `:` ([`place`]): the reader drops a
        // drive it starts with (`C:x` comes back as `x`).
        let name = entry.enclosed_name().filter(|_| !entry.name().contains(':')).ok_or_else(|| anyhow::anyhow!("an unsafe path ({})", entry.name()))?;
        let Some(to) = place(into, &name)? else { continue };
        if zip_entry_is_dir(&entry).map_err(|what| anyhow::anyhow!("{what} ({})", name.display()))? {
            std::fs::create_dir_all(&to)?;
            continue;
        }
        let mode = entry.unix_mode();
        // The zip reader inflates an entry to whatever its data comes to: one
        // byte past the size it says is enough to tell.
        let written = write_out(&mut entry.by_ref().take(size.saturating_add(1)), &to, mode)?;
        anyhow::ensure!(written == size, "{} is not of the size it says", name.display());
        left.bytes -= size;
    }
    Ok(())
}

/// Zips of one entry whose headers say what no zip writer would.
#[cfg(test)]
pub(crate) mod odd_zips {
    use std::io::Write as _;

    /// What made an entry, as its central record says: MS-DOS, Unix, NTFS.
    pub(crate) const MADE_BY: [u8; 3] = [0, 3, 10];

    /// Entries never unpacked: what each is, what its name ends in, its
    /// external attributes, its bytes, and what the refusal says.
    pub(crate) const REFUSED: [(&str, &str, u32, &[u8], &str); 15] = [
        ("a link", "", 0o120_777 << 16, b"target", "link or special file"),
        ("a FIFO", "", 0o010_644 << 16, b"", "link or special file"),
        ("a character device", "", 0o020_644 << 16, b"", "link or special file"),
        ("a block device", "", 0o060_644 << 16, b"", "link or special file"),
        ("a socket", "", 0o140_755 << 16, b"", "link or special file"),
        ("an unknown type", "", 0o150_644 << 16, b"", "link or special file"),
        ("a FIFO marked as a folder", "", (0o010_644 << 16) | 0x10, b"", "link or special file"),
        ("a FIFO named like a folder", "/", 0o010_644 << 16, b"", "link or special file"),
        ("a link marked as a folder", "", (0o120_777 << 16) | 0x10, b"target", "link or special file"),
        ("a link named like a folder", "/", 0o120_777 << 16, b"target", "link or special file"),
        ("a folder by its type, with bytes", "", 0o040_755 << 16, b"bytes", "folder that holds bytes"),
        ("a folder by its attribute, with bytes", "", 0x10, b"bytes", "folder that holds bytes"),
        ("a file marked as a folder, with bytes", "", (0o100_644 << 16) | 0x10, b"bytes", "folder that holds bytes"),
        ("a file named like a folder, with bytes", "/", 0o100_644 << 16, b"bytes", "folder that holds bytes"),
        ("no type, named like a folder, with bytes", "/", 0, b"bytes", "folder that holds bytes"),
    ];

    /// Plain files, by their external attributes.
    pub(crate) const FILES: [u32; 4] = [0o100_644 << 16, 0o644 << 16, 0x20, 0];

    /// Empty folders: what the name ends in, and the external attributes.
    pub(crate) const FOLDERS: [(&str, u32); 5] = [("/", (0o040_755 << 16) | 0x10), ("/", 0), ("", 0o040_755 << 16), ("", 0x10), ("", (0o100_644 << 16) | 0x10)];

    /// A zip of `name` alone, made by `made_by` with these external
    /// attributes.
    pub(crate) fn zip_of(name: &str, made_by: u8, attributes: u32, body: &[u8]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
        zip.write_all(body).unwrap();
        let mut bytes = zip.finish().unwrap().into_inner();
        let central = bytes.windows(4).rposition(|at| at == b"PK\x01\x02").unwrap();
        bytes[central + 5] = made_by;
        bytes[central + 38..central + 42].copy_from_slice(&attributes.to_le_bytes());
        bytes
    }

    /// A zip of `names`, each `body` deflated, whose directory says each
    /// unpacks to `says` bytes.
    pub(crate) fn deflated(names: &[&str], body: &[u8], says: u32) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for name in names {
            zip.start_file(*name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
            zip.write_all(body).unwrap();
        }
        let mut bytes = zip.finish().unwrap().into_inner();
        let entries: Vec<usize> = bytes.windows(4).enumerate().filter(|(_, at)| *at == b"PK\x01\x02").map(|(at, _)| at).collect();
        assert_eq!(entries.len(), names.len());
        for at in entries {
            assert_eq!(bytes[at + 24..at + 28], (body.len() as u32).to_le_bytes());
            bytes[at + 24..at + 28].copy_from_slice(&says.to_le_bytes());
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-node-runtime-{name}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(std::fs::canonicalize(dir).unwrap())
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn wants(said: &str) -> Wants {
        Wants::parse(said).unwrap()
    }

    /// A Node.js at `dir`, as an installer lays its commands out there:
    /// `npm` beside `node`, or on Windows its `npm-cli.js` below it.
    fn put(dir: &Path) -> Runtime {
        let node = dir.join(format!("node{}", std::env::consts::EXE_SUFFIX));
        let npm = if cfg!(windows) { windows_npm_cli(dir) } else { dir.join("npm") };
        for file in [&node, &npm] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        Runtime { node: Some(node), npm, managed: false }
    }

    /// A search with these variables alone, the login shell's `PATH` and
    /// each `node`'s version as given (22.24.0 for one not named).
    fn search(vars: &[(&str, &Path)], login: Option<&Path>, versions: &[(&Path, &str)], dir: &Path, wanted: &str) -> Option<Runtime> {
        let var = |name: &str| vars.iter().find(|(have, _)| *have == name).map(|(_, value)| value.as_os_str().to_owned());
        let ask = |node: &Path| -> Asked {
            let said = versions.iter().find(|(at, _)| node.starts_with(at)).map_or("22.24.0", |(_, version)| version);
            Some((semver::Version::parse(said).ok()?, node.to_path_buf()))
        };
        find_in(&Look { var: &var, standard: &[], login: &|| login.map(|path| path.as_os_str().to_owned()), ask: &ask }, dir, node_pin(), &wants(wanted), false)
    }

    #[test]
    fn node_is_pinned_for_every_platform_pill_runs_on() {
        let pin = node_pin();
        assert_eq!(pin.version.split('.').next(), Some("22"), "an LTS every shipped harness takes");
        assert_eq!(pin.platforms.keys().map(String::as_str).collect::<Vec<_>>(), ["darwin-aarch64", "darwin-x86_64", "linux-aarch64", "linux-x86_64", "win32-aarch64", "win32-x86_64"]);
        for (platform, (url, _)) in &pin.platforms {
            let name = platform.replace("aarch64", "arm64").replace("x86_64", "x64").replace("win32", "win");
            let ending = if platform.starts_with("win32") { "zip" } else { "tar.gz" };
            assert_eq!(url, &format!("https://nodejs.org/dist/v{0}/node-v{0}-{name}.{ending}", pin.version), "{platform}");
        }
        assert!(crate::harness_install::platform().is_none_or(|here| pin.platforms.contains_key(here)));
    }

    #[test]
    fn a_harnesss_range_of_versions_is_read_as_npm_writes_it() {
        let takes = |said: &str, version: &str| wants(said).takes(&semver::Version::parse(version).unwrap());
        assert!(takes("^22.13.0 || ^24.0.0", "22.24.0") && takes("^22.13.0 || ^24.0.0", "24.9.1"));
        assert!(!takes("^22.13.0 || ^24.0.0", "22.12.9") && !takes("^22.13.0 || ^24.0.0", "23.1.0"));
        assert!(takes(">=16", "16.0.0") && !takes(">=16", "14.21.3"));
        assert!(Wants::default().takes(&semver::Version::new(0, 1, 0)));
        assert!(Wants::parse("lts/*").is_err());
    }

    /// Node.js is found wherever a person's is, with nothing of it on the
    /// process's `PATH` (a macOS app started by Finder, a service).
    #[test]
    fn node_is_found_wherever_a_person_keeps_it() {
        let root = Scratch::new("places");
        let (home, bare, nowhere) = (root.join("home"), root.join("bare"), root.join("harnesses"));
        std::fs::create_dir_all(&bare).unwrap();
        assert_eq!(search(&[("PATH", &bare), ("HOME", &home), ("USERPROFILE", &home)], None, &[], &nowhere, ">=18"), None, "a new machine");

        let on_path = root.join("on-path");
        let there = put(&on_path);
        assert_eq!(search(&[("PATH", &on_path)], None, &[], &nowhere, ">=18"), Some(there));
        // The login shell's alone: Homebrew's, or any the shell sets up.
        let shell = root.join("shell");
        let there = put(&shell);
        assert_eq!(search(&[("PATH", &bare), ("HOME", &home)], Some(&shell), &[], &nowhere, ">=18"), Some(there));

        let kept: &[(&str, &str)] = if cfg!(windows) {
            &[("ProgramFiles", "nodejs"), ("NVM_SYMLINK", ""), ("LOCALAPPDATA", "Programs/nodejs"), ("APPDATA", "fnm/aliases/default"), ("USERPROFILE", "AppData/Local/Programs/nodejs"), ("FNM_DIR", "aliases/default")]
        } else {
            &[
                ("HOME", ".nvm/versions/node/v22.24.0/bin"),
                ("HOME", "Library/Application Support/fnm/aliases/default/bin"),
                ("HOME", ".local/share/fnm/aliases/default/bin"),
                ("HOME", ".local/share/mise/shims"),
                ("HOME", ".asdf/shims"),
                ("HOME", ".nodenv/shims"),
                ("HOME", ".volta/bin"),
                ("NVM_DIR", "versions/node/v24.1.0/bin"),
                ("FNM_DIR", "aliases/default/bin"),
                ("VOLTA_HOME", "bin"),
            ]
        };
        for (at, (var, below)) in kept.iter().enumerate() {
            let base = root.join(format!("kept-{at}"));
            let dir = below.split('/').filter(|part| !part.is_empty()).fold(base.clone(), |path, part| path.join(part));
            let there = put(&dir);
            assert_eq!(search(&[("PATH", &bare), (var, &base)], None, &[], &nowhere, ">=18"), Some(there), "{var}/{below}");
        }
    }

    /// A Node.js the harness does not take, or that does not start, is
    /// passed over for the next.
    #[test]
    fn a_node_too_old_or_broken_is_passed_over() {
        let root = Scratch::new("old");
        let (old, new, nowhere) = (root.join("old"), root.join("new"), root.join("harnesses"));
        put(&old);
        assert_eq!(search(&[("PATH", &old)], None, &[(&old, "18.20.0")], &nowhere, ">=22.19.0"), None);
        assert!(search(&[("PATH", &old)], None, &[(&old, "18.20.0")], &nowhere, ">=16").is_some(), "one harness's is another's");
        let there = put(&new);
        assert_eq!(search(&[("PATH", &old)], Some(&new), &[(&old, "18.20.0")], &nowhere, ">=22.19.0"), Some(there.clone()));
        assert_eq!(search(&[("PATH", &old)], Some(&new), &[(&old, "does not start")], &nowhere, ">=16"), Some(there));
    }

    /// Behind a version manager's shim the real `node` is named, with its
    /// own npm: a shim runs what the folder it is called in asks for.
    #[cfg(unix)]
    #[test]
    fn a_shims_own_node_is_named() {
        let root = Scratch::new("shims");
        let (shims, real) = (root.join(".asdf/shims"), root.join(".asdf/installs/nodejs/22.24.0/bin"));
        put(&shims);
        let there = put(&real);
        let var = |name: &str| (name == "PATH").then(|| shims.clone().into_os_string());
        let ask = |_: &Path| -> Asked { Some((semver::Version::new(22, 24, 0), real.join("node"))) };
        let look = Look { var: &var, standard: &[], login: &|| None, ask: &ask };
        assert_eq!(find_in(&look, &root, node_pin(), &wants(">=18"), false), Some(there));
        assert!(goes(Path::new("/run/user/1000/fnm_multishells/12_34/bin")) && goes(Path::new("/Users/a/.volta/bin")));
        assert!(!goes(Path::new("/opt/homebrew/bin")) && !goes(Path::new("/Users/a/.nvm/versions/node/v22.1.0/bin")));
    }

    /// An `npm` with no `node` beside it is npm all the same, but never a
    /// `node` to name.
    #[cfg(unix)]
    #[test]
    fn an_npm_alone_installs_and_names_no_node() {
        let root = Scratch::new("alone");
        std::fs::remove_file(put(&root).node.unwrap()).unwrap();
        let var = |name: &str| (name == "PATH").then(|| root.as_os_str().to_owned());
        let look = Look { var: &var, standard: &[], login: &|| None, ask: &|_| panic!("there is none to ask") };
        assert_eq!(find_in(&look, &root, node_pin(), &wants(">=18"), false), Some(Runtime { node: None, npm: root.join("npm"), managed: false }));
        assert_eq!(find_in(&look, &root, node_pin(), &wants(">=18"), true), None);
    }

    /// A Node.js release in small: a `node` that says it is `version`, npm,
    /// the links beside it, and headers no harness needs.
    #[cfg(unix)]
    fn release(version: &str) -> Vec<u8> {
        let top = format!("node-v{version}-test");
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        let mut file = |name: &str, body: &str, mode: u32| {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(mode);
            tar.append_data(&mut header, format!("{top}/{name}"), body.as_bytes()).unwrap();
        };
        file("bin/node", &format!("#!/bin/sh\n[ \"$1\" = -p ] && printf 'v{version}\\n%s\\n' \"$0\" && exit 0\necho \"node ran $*\"\n"), 0o755);
        file("lib/node_modules/npm/bin/npm-cli.js", "// npm\n", 0o644);
        file("include/node/node.h", "/* */", 0o644);
        file("LICENSE", "MIT", 0o644);
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_size(0);
        tar.append_link(&mut link, format!("{top}/bin/npm"), "../lib/node_modules/npm/bin/npm-cli.js").unwrap();
        tar.into_inner().unwrap().finish().unwrap()
    }

    /// `body` served over loopback, to `most` requests; and how many came.
    #[cfg(unix)]
    fn serve(body: Vec<u8>) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/node.tar.gz", listener.local_addr().unwrap());
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (mut head, mut buf) = (Vec::new(), [0u8; 1024]);
                while !head.windows(4).any(|end| end == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => head.extend_from_slice(&buf[..read]),
                    }
                }
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(&body);
            }
        });
        (url, hits)
    }

    #[cfg(unix)]
    fn pinned(version: &str, url: &str, body: &[u8]) -> NodePin {
        use sha2::Digest as _;
        let sha = sha2::Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect::<String>();
        let platform = crate::harness_install::platform().expect("a platform Pill runs on").to_owned();
        NodePin { version: version.to_owned(), platforms: BTreeMap::from([(platform, (url.to_owned(), sha))]) }
    }

    /// With none on the machine the pinned Node.js is fetched, checked,
    /// started and kept, once however many ask at the same time; its npm is
    /// run by it, with no other on `PATH`.
    #[cfg(unix)]
    #[test]
    fn a_machine_with_no_node_is_given_the_pinned_one_once() {
        let root = Scratch::new("fetch");
        let dir = root.join("harness es");
        let body = release("22.99.0");
        let (url, hits) = serve(body.clone());
        let pin = pinned("22.99.0", &url, &body);
        let folder = dir.join(NODE_DIR).join("22.99.0");
        // One an installer killed as it fetched left.
        std::fs::create_dir_all(dir.join(NODE_DIR).join(".tmp-node-22.99.0-1-dead/bin")).unwrap();
        let asked: Vec<_> = (0..4)
            .map(|_| {
                let (dir, pin) = (dir.clone(), pin.clone());
                std::thread::spawn(move || fetch_pin(&dir, &pin).unwrap())
            })
            .collect();
        for one in asked {
            let given = one.join().unwrap();
            assert_eq!(given, Runtime { node: Some(folder.join("bin/node")), npm: folder.join("lib/node_modules/npm/bin/npm-cli.js"), managed: true });
        }
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1, "fetched once");
        let left: Vec<String> = std::fs::read_dir(dir.join(NODE_DIR)).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name != ".lock").collect();
        assert_eq!(left, ["22.99.0"], "nothing half-made is left");
        assert!(!folder.join("include").exists() && folder.join("LICENSE").is_file() && !folder.join(".download").exists());
        assert!(folder.join("bin/npm").is_file(), "its npm link, for what an install script runs");

        // Found again where the machine has none, never where it is not what
        // is pinned.
        let look = Look { var: &|_| None, standard: &[], login: &|| None, ask: &|_| None };
        let given = find_in(&look, &dir, &pin, &wants(">=18"), true).expect("found again");
        assert!(given.managed);
        assert_eq!(find_in(&look, &dir, &pin, &wants(">=23"), true), None, "one the harness does not take");
        let other = NodePin { platforms: pin.platforms.iter().map(|(at, (url, _))| (at.clone(), (url.clone(), "0".repeat(64)))).collect(), ..pin.clone() };
        assert_eq!(find_in(&look, &dir, &other, &wants(">=18"), true), None, "another build under its name");
        let mut npm = given.npm_command();
        let out = npm.arg("pack").env("PATH", "/usr/bin:/bin").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), format!("node ran {} pack", given.npm.display()));
    }

    /// An archive that is not the pinned one, or a Node.js that does not
    /// start here, leaves nothing behind.
    #[cfg(unix)]
    #[test]
    fn a_node_that_is_not_the_pinned_one_or_does_not_start_is_not_kept() {
        let root = Scratch::new("refused");
        let body = release("22.99.0");
        let (url, _) = serve(body.clone());
        let nothing_kept = || {
            let left: Vec<_> = std::fs::read_dir(root.join(NODE_DIR)).unwrap().flatten().map(|entry| entry.file_name()).filter(|name| name != ".lock").collect();
            assert!(left.is_empty(), "{left:?}");
        };
        let err = format!("{:#}", fetch_pin(&root, &pinned("22.99.0", &url, b"another archive")).unwrap_err());
        assert!(err.contains("is not the pinned"), "{err}");
        nothing_kept();
        // It says another version than its archive's.
        let err = format!("{:#}", fetch_pin(&root, &pinned("22.99.1", &url, &body)).unwrap_err());
        assert!(err.contains("does not start on this machine") && err.contains("install Node.js"), "{err}");
        nothing_kept();
        let none = NodePin { version: "22.99.0".into(), platforms: BTreeMap::new() };
        let err = format!("{:#}", fetch_pin(&root, &none).unwrap_err());
        assert!(err.contains("install Node.js first"), "{err}");
    }

    /// The Windows archive: its one folder taken off, `node.exe` at the top.
    #[test]
    fn a_windows_release_is_unpacked() {
        use std::io::Write as _;
        let root = Scratch::new("zip");
        let at = root.join("node.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&at).unwrap());
        for (name, body) in [("node-v1-win-x64/node.exe", "MZ"), ("node-v1-win-x64/node_modules/npm/bin/npm-cli.js", "npm"), ("node-v1-win-x64/share/x", "x")] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let into = root.join("into");
        unpack_zip(&at, &into).unwrap();
        assert_eq!(std::fs::read(into.join("node.exe")).unwrap(), b"MZ");
        assert_eq!(std::fs::read(windows_npm_cli(&into)).unwrap(), b"npm");
        assert!(!into.join("share").exists());
    }

    /// A `:` in any part of an entry's name is refused, in a tar and a zip
    /// alike, kept or not, and nothing is written.
    #[test]
    fn an_entry_named_for_a_drive_or_a_stream_is_refused() {
        let root = Scratch::new("drives");
        let (at, into) = (root.join("node.archive"), root.join("into"));
        for name in ["a/C:x", "C:x", "a/D:y/x", "C:/x", "a\\C:x", "a/b.exe:x", "a/include/C:x"] {
            let err = place(&into, Path::new(name)).expect_err(name).to_string();
            assert!(err.contains("an unsafe path"), "{name}: {err}");

            let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o644);
            header.set_size(1);
            // As it is: the builder itself refuses a drive's name on Windows.
            header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            tar.append(&header, &b"x"[..]).unwrap();
            std::fs::write(&at, tar.into_inner().unwrap().finish().unwrap()).unwrap();
            let err = unpack_tar_gz(&at, &into).expect_err(name).to_string();
            assert!(err.contains("an unsafe path"), "tar {name}: {err}");

            for made_by in odd_zips::MADE_BY {
                std::fs::write(&at, odd_zips::zip_of(name, made_by, 0x20, b"x")).unwrap();
                let err = unpack_zip(&at, &into).expect_err(name).to_string();
                assert!(err.contains("an unsafe path"), "zip {name}, made by {made_by}: {err}");
            }
            assert!(!into.exists(), "{name}: something was written");
        }
    }

    /// A zip's links, special files and folders that hold bytes are refused
    /// whatever made it says it runs on, and nothing of them is written.
    #[test]
    fn a_zips_entry_is_a_plain_file_or_an_empty_folder() {
        let root = Scratch::new("odd-zip");
        let (at, into) = (root.join("node.zip"), root.join("into"));
        for made_by in odd_zips::MADE_BY {
            for (what, ending, attributes, body, says) in odd_zips::REFUSED {
                std::fs::write(&at, odd_zips::zip_of(&format!("node-v1/odd{ending}"), made_by, attributes, body)).unwrap();
                let err = unpack_zip(&at, &into).expect_err(what).to_string();
                assert!(err.contains(says), "{what}, made by {made_by}: {err}");
                assert!(!into.exists(), "{what}, made by {made_by}: something was written");
            }
            for attributes in odd_zips::FILES {
                std::fs::write(&at, odd_zips::zip_of("node-v1/node.exe", made_by, attributes, b"MZ")).unwrap();
                unpack_zip(&at, &into).unwrap();
                assert_eq!(std::fs::read(into.join("node.exe")).unwrap(), b"MZ", "{attributes:#x}, made by {made_by}");
                std::fs::remove_dir_all(&into).unwrap();
            }
            for (ending, attributes) in odd_zips::FOLDERS {
                std::fs::write(&at, odd_zips::zip_of(&format!("node-v1/lib{ending}"), made_by, attributes, b"")).unwrap();
                unpack_zip(&at, &into).unwrap();
                assert!(into.join("lib").is_dir(), "{attributes:#x}, made by {made_by}");
                std::fs::remove_dir_all(&into).unwrap();
            }
        }
    }

    /// A zip's entry is written no further than one byte past the size it
    /// says, and refused unless it is that size; and what its entries say
    /// together is held to what is left.
    #[test]
    fn a_zip_is_held_to_the_sizes_it_says_and_to_what_is_left() {
        let root = Scratch::new("lying-zip");
        let (at, into) = (root.join("node.zip"), root.join("into"));
        let body = vec![0u8; 64 * 1024];
        let size = body.len() as u32;
        let unpack = |zip: Vec<u8>, entries: usize, bytes: u64| {
            std::fs::write(&at, zip).unwrap();
            let _ = std::fs::remove_dir_all(&into);
            unpack_zip_within(&at, &into, Left { entries, bytes }).map_err(|err| err.to_string())
        };
        let lying = |says: u32| odd_zips::deflated(&["node-v1/node.exe"], &body, says);
        let written = || std::fs::metadata(into.join("node.exe")).unwrap().len();
        for (says, wrote) in [(0, 1), (1, 2), (size - 1, u64::from(size)), (size + 1, u64::from(size))] {
            let err = unpack(lying(says), 1, u64::MAX).unwrap_err();
            assert!(err.contains("not of the size it says"), "{says}: {err}");
            assert_eq!(written(), wrote, "{says}: stopped there");
        }
        let err = unpack(lying(size), 1, u64::from(size) - 1).unwrap_err();
        assert!(err.contains("larger than Node.js"), "{err}");
        assert!(!into.join("node.exe").exists(), "refused before it was written");
        unpack(lying(size), 1, u64::from(size)).unwrap();
        assert_eq!(std::fs::read(into.join("node.exe")).unwrap(), body);
        // Two of them, each within it alone.
        let two = || odd_zips::deflated(&["node-v1/node.exe", "node-v1/other.exe"], &body, size);
        assert!(unpack(two(), 2, 2 * u64::from(size) - 1).unwrap_err().contains("larger than Node.js"));
        assert!(unpack(two(), 1, u64::MAX).is_err(), "nor more entries");
        unpack(two(), 2, 2 * u64::from(size)).unwrap();
    }

    /// Links that each stay inside, but whose paths go through one another,
    /// put nothing outside: no file is written through one, nor is another
    /// link made through one.
    #[cfg(unix)]
    #[test]
    fn nothing_is_unpacked_through_an_archives_own_links() {
        #[derive(Clone, Copy)]
        enum Put {
            Link(&'static str),
            File(&'static str),
        }
        use Put::{File, Link};
        let unpack = |entries: &[(&str, Put)]| {
            let root = Scratch::new("links");
            let (at, into) = (root.join("node.tar.gz"), root.join("a").join("into"));
            let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
            for (name, put) in entries {
                let mut header = tar::Header::new_gnu();
                header.set_mode(0o644);
                match put {
                    Link(to) => {
                        header.set_entry_type(tar::EntryType::Symlink);
                        header.set_size(0);
                        tar.append_link(&mut header, format!("top/{name}"), to).unwrap();
                    }
                    File(body) => {
                        header.set_size(body.len() as u64);
                        tar.append_data(&mut header, format!("top/{name}"), body.as_bytes()).unwrap();
                    }
                }
            }
            std::fs::write(&at, tar.into_inner().unwrap().finish().unwrap()).unwrap();
            let done = unpack_tar_gz(&at, &into);
            let beside: Vec<_> = std::fs::read_dir(root.join("a")).unwrap().flatten().map(|entry| entry.file_name()).collect();
            assert_eq!(beside, ["into"], "nothing beside it");
            (root, into, done)
        };
        // A link to the top, a file and a link through it: where the first is
        // to be, there is a folder.
        for (what, through) in [("a file", ("b/c/up/x", File("x"))), ("a link", ("b/c/up/x", Link("../../../y")))] {
            for link_first in [true, false] {
                let mut entries = vec![("b/c/up", Link("../..")), through];
                if !link_first {
                    entries.reverse();
                }
                let (_root, into, done) = unpack(&entries);
                let err = done.expect_err(what).to_string();
                assert!(err.contains("a link that could not be made"), "{what}: {err}");
                assert!(std::fs::symlink_metadata(into.join("x")).is_err(), "{what} was put through the link");
            }
        }
        // A link's file is written though it comes after the link.
        let (_root, into, done) = unpack(&[("bin/npm", Link("../lib/npm.js")), ("lib/npm.js", File("npm"))]);
        done.unwrap();
        assert_eq!(std::fs::read(into.join("bin/npm")).unwrap(), b"npm");
    }

    #[test]
    fn an_archives_paths_and_links_stay_inside() {
        let into = Path::new("/into");
        assert_eq!(place(into, Path::new("top/bin/node")).unwrap(), Some(into.join("bin").join("node")));
        assert_eq!(place(into, Path::new("top")).unwrap(), None);
        assert_eq!(place(into, Path::new("top/include/node/v8.h")).unwrap(), None);
        assert!(place(into, Path::new("top/../../etc/passwd")).is_err());
        assert!(place(into, Path::new("/etc/passwd")).is_err());
        let npm = into.join("bin").join("npm");
        assert!(stays_in(into, &npm, Path::new("../lib/node_modules/npm/bin/npm-cli.js")));
        assert!(!stays_in(into, &npm, Path::new("../../etc/passwd")));
        assert!(!stays_in(into, &npm, Path::new("/etc/passwd")));
        // Through another link of the archive's: `l1` may lead elsewhere.
        assert!(!stays_in(into, &npm, Path::new("l1/../outside")));
        assert!(!stays_in(into, &npm, Path::new("../l1/../lib/npm")));
    }
}
