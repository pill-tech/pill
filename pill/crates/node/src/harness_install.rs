//! `pill-node install-harness <harness>`: the CLI harnesses Pill ships
//! (Claude Code, Codex, Codex Security, OpenCode, Pi and Muse Code)
//! installed at the builds `pill/packaging/harness-pins.json` pins, each
//! checked against its pinned digest before anything of it is kept.
//!
//! - **One source of truth.** The pins file is embedded here
//!   ([`HARNESS_PINS_JSON`]); no version or digest is written twice.
//! - **Verified before it is kept.** Muse's binary is fetched over HTTPS and
//!   its SHA-256 checked as it streams in; an npm harness's tarball is packed
//!   (`npm pack`, scripts off) and its SHA-512 checked in Rust against the
//!   pin's `integrity` before `npm install` installs that very file.
//! - **No Node.js needed first.** Where the machine has no npm the harness
//!   can use, a pinned Node.js is fetched and used ([`crate::node_runtime`]).
//! - **Atomic.** Each install is staged in a `.tmp-*` folder beside where it
//!   goes, its `.pill-install-ok` (the digest it was checked against)
//!   written last, then renamed into `<dir>/<harness>/<version>`; a failure
//!   leaves nothing behind ([`TmpGuard`]), and what an install that was
//!   killed left is swept ([`sweep_stale_tmps`]). The entrypoint
//!   `<dir>/bin/<bin>` (`<bin>.cmd` on Windows) is a small wrapper, written
//!   aside and renamed.
//! - **Idempotent.** A completed install whose marker holds the digest
//!   expected is never fetched again.
//! - **Known without running it.** What is installed is written in
//!   `<dir>/.versions.json` ([`VERSIONS_FILE`], [`Recorded`]), so its version
//!   is read, not asked; and Pi's compiled code is kept in
//!   `<dir>/compile-cache` ([`COMPILE_CACHE_DIR`]) for its first start, the
//!   version before's until the new one has run.
//! - **Nothing of a node.** Only `<dir>` is written: no id, key or store.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use sha2::Digest as _;

use crate::node_runtime::{self, Runtime, Wants};

/// The pins every built-in harness is installed and smoke-tested at.
pub const HARNESS_PINS_JSON: &str = include_str!("../../../packaging/harness-pins.json");

/// The harnesses Pill ships, in the order a warm base installs them.
pub const SHIPPED: &[&str] = &["antigravity", "claude-code", "codex", "codex-security", "opencode", "pi", "muse"];

/// The shipped harnesses this module installs (Antigravity's adapter is the
/// harness crate's own install).
pub const MANAGED: &[&str] = &["claude-code", "codex", "codex-security", "opencode", "pi", "muse"];

/// Where a provider's image may hold managed harnesses already installed,
/// in the layout of [`harnesses_dir`] (complete once `.pill-install-ok` is
/// there).
pub const SYSTEM_HARNESSES_DIR: &str = "/opt/pill-harnesses/managed";
/// Names another folder for [`SYSTEM_HARNESSES_DIR`].
pub const SYSTEM_HARNESSES_VAR: &str = "PILL_SYSTEM_HARNESSES_DIR";
/// Where the node's managed commands are (`{harnesses_dir}/bin`), for the
/// node's and the engine's lookups (the harness crate reads it by this
/// name): looked in first, never put on `PATH`.
pub const MANAGED_HARNESS_BIN_VAR: &str = zeron_harness::MANAGED_HARNESS_BIN_VAR;
/// Names the node's own harnesses folder (else `{data}/engine/harnesses`).
pub const HARNESSES_DIR_VAR: &str = "PILL_HARNESSES_DIR";
/// What marks a completed install: the digest it was verified against.
pub const INSTALL_MARKER: &str = ".pill-install-ok";
/// In a harnesses folder, what is installed there: a JSON object of each
/// harness's name and its [`Recorded`]. Replaced whole by a rename, under
/// [`VERSIONS_LOCK`].
pub const VERSIONS_FILE: &str = ".versions.json";
/// The empty file locked while [`VERSIONS_FILE`] is changed: harnesses are
/// installed side by side.
const VERSIONS_LOCK: &str = ".versions.lock";
/// In a harnesses folder, the code Node.js compiled as the installer first
/// ran a harness ([`compile_cache_in`]).
pub const COMPILE_CACHE_DIR: &str = "compile-cache";
/// Node.js's own variable for where it keeps compiled code.
pub const COMPILE_CACHE_VAR: &str = "NODE_COMPILE_CACHE";

/// What a Muse download says it is: Muse's own launcher.
pub(crate) const MUSE_USER_AGENT: &str = "muse-code/launcher-4";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// A download with no bytes for this long is given up.
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// The most a binary download may be. (Muse Code 1.5.4 is 601 MB for macOS on
/// x86_64.)
const DOWNLOAD_CAP: u64 = 1024 * 1024 * 1024;

/// How a pinned harness is fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// An npm package, its tarball's `sha512-<base64>` pinned.
    Npm { package: String, integrity: String, ignore_scripts: bool },
    /// One binary per platform, each's SHA-256 (lowercase hex) pinned.
    Binary { platforms: BTreeMap<String, (String, String)> },
}

/// One harness's pinned build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub harness: String,
    pub version: String,
    /// The command it is run as (`<dir>/bin/<bin>`).
    pub bin: String,
    pub source: Source,
    /// The Node.js its package takes; any, for a binary.
    pub node: Wants,
}

impl Pin {
    /// The digest a pinned install's marker holds on this platform:
    /// `sha512-<base64>` for npm, `sha256:<hex>` for a binary; none for a
    /// binary with no build for this platform.
    pub fn digest(&self) -> Option<String> {
        match &self.source {
            Source::Npm { integrity, .. } => Some(integrity.clone()),
            Source::Binary { platforms } => platforms.get(platform()?).map(|(_, sha)| format!("sha256:{sha}")),
        }
    }

    /// The executable inside an install's folder, as npm links it.
    pub fn entry(&self) -> PathBuf {
        match &self.source {
            Source::Npm { .. } => Path::new("pkg").join("node_modules").join(".bin").join(&self.bin),
            Source::Binary { .. } => PathBuf::from(format!("{}{}", self.bin, std::env::consts::EXE_SUFFIX)),
        }
    }

    /// The file its wrapper runs, in its install at `folder`. npm links it
    /// in `.bin`; on Windows it writes a batch file there instead, so the
    /// package's own file is named, and run with no batch file between.
    pub fn target_in(&self, folder: &Path) -> PathBuf {
        match &self.source {
            Source::Npm { package, .. } if cfg!(windows) => package_bin(&folder.join("pkg").join("node_modules"), package, &self.bin).unwrap_or_else(|| folder.join(self.entry()).with_extension("cmd")),
            _ => folder.join(self.entry()),
        }
    }

    /// Its command's file name in `<dir>/bin`.
    pub fn command(&self) -> String {
        if cfg!(windows) { format!("{}.cmd", self.bin) } else { self.bin.clone() }
    }

    /// Its harness's name, for a person.
    fn name(&self) -> String {
        pill_proto::api::harness_display_name(&self.harness)
    }

    /// Whether its maker has a build for `platform` ([`platform`]): an npm
    /// package is taken to have one for each.
    fn builds_for(&self, platform: Option<&str>) -> bool {
        match &self.source {
            Source::Npm { .. } => true,
            Source::Binary { platforms } => platform.is_some_and(|platform| platforms.contains_key(platform)),
        }
    }

    pub fn is_npm(&self) -> bool {
        matches!(self.source, Source::Npm { .. })
    }
}

/// The file `package` (under `node_modules`) runs as `bin`: its
/// `package.json`'s `bin`, one path or one for each command. None where it
/// names no file inside the package.
fn package_bin(node_modules: &Path, package: &str, bin: &str) -> Option<PathBuf> {
    let root = package.split('/').fold(node_modules.to_path_buf(), |path, part| path.join(part));
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join("package.json")).ok()?).ok()?;
    let at = manifest["bin"].as_str().or_else(|| manifest["bin"][bin].as_str())?;
    let mut file = root;
    for part in at.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".") {
        if part == ".." || part.contains(':') {
            return None;
        }
        file.push(part);
    }
    file.is_file().then_some(file)
}

/// Every managed harness's pin, read once from [`HARNESS_PINS_JSON`].
pub fn pins() -> &'static [Pin] {
    static PINS: std::sync::OnceLock<Vec<Pin>> = std::sync::OnceLock::new();
    PINS.get_or_init(|| parse_pins(HARNESS_PINS_JSON).expect("pill/packaging/harness-pins.json names every managed harness"))
}

/// `harness`'s pin (by any name of it), if it is a managed harness.
pub fn pin(harness: &str) -> Option<&'static Pin> {
    let id = pill_proto::api::harness_id(harness);
    pins().iter().find(|pin| pin.harness == id)
}

/// The pins file's managed harnesses, typed.
pub fn parse_pins(text: &str) -> anyhow::Result<Vec<Pin>> {
    let all: serde_json::Value = serde_json::from_str(text)?;
    let mut out = Vec::new();
    for harness in MANAGED {
        let entry = &all["harnesses"][*harness];
        let step = &entry["install"]["pinned"][0];
        let version = step["version"].as_str().ok_or_else(|| anyhow::anyhow!("{harness}: no pinned version"))?.to_owned();
        anyhow::ensure!(entry["version"].as_str() == Some(version.as_str()), "{harness}: its first pinned step is not its pinned version");
        let text = |key: &str| step[key].as_str().map(str::to_owned).ok_or_else(|| anyhow::anyhow!("{harness}: pinned step has no {key}"));
        let (bin, source) = match step["kind"].as_str() {
            Some("npm") => {
                let integrity = text("integrity")?;
                anyhow::ensure!(integrity.starts_with("sha512-"), "{harness}: integrity is not sha512");
                (text("bin")?, Source::Npm { package: text("package")?, integrity, ignore_scripts: step["ignore_scripts"].as_bool().unwrap_or(false) })
            }
            Some("binary") => {
                anyhow::ensure!(step["digest"].as_str() == Some("sha256"), "{harness}: binary digest is not sha256");
                let platforms = pinned_platforms(harness, &step["platforms"])?;
                (text("name")?, Source::Binary { platforms })
            }
            other => anyhow::bail!("{harness}: pinned kind {other:?} is not installed by pill-node"),
        };
        let node = step["node"].as_str().map(Wants::parse).transpose()?.unwrap_or_default();
        out.push(Pin { harness: (*harness).to_owned(), version, bin, source, node });
    }
    Ok(out)
}

/// A harness's build for the guests of Isolated VMs (`crate::vm::layer`): its
/// maker's own, for Linux on the machine's own processor, fetched by this
/// node where the guest image carries none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestPin {
    pub harness: String,
    /// The command it is run as (`bin/<program>` of what is kept).
    pub program: String,
    pub version: String,
    /// What it is put together from, in this order.
    pub archives: Vec<GuestArchive>,
    /// Files of Pill's own beside them, by where they go: the command that
    /// starts a harness which is a script (`bin/pi`).
    pub write: std::collections::BTreeMap<String, String>,
    /// The digest of all the files kept of it (`vm::layer`'s `tree_sum`).
    pub tree_sha256: String,
}

/// One download of a [`GuestPin`], and what is kept of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestArchive {
    /// Its address, and its SHA-256 (lowercase hex).
    pub url: String,
    pub sha256: String,
    pub kind: GuestArchiveKind,
    /// What is kept of it: a file by its name there, or a folder's all (a name
    /// that ends in `/`), and where it goes. Of a [`GuestArchiveKind::File`],
    /// whose one file has no name, the empty name.
    pub take: std::collections::BTreeMap<String, String>,
    /// What of that is left out after all, by where it would go.
    pub leave: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuestArchiveKind {
    #[default]
    Tgz,
    Zip,
    /// No archive: the program itself.
    File,
}

impl GuestArchive {
    /// Where the archive's file `name` goes, if it is kept.
    pub fn place(&self, name: &str) -> Option<String> {
        let place = self.take.iter().find_map(|(from, to)| if from.ends_with('/') { name.strip_prefix(from.as_str()).map(|rest| format!("{to}{rest}")) } else { (name == from).then(|| to.clone()) })?;
        (!self.leave.iter().any(|left| place.starts_with(left.as_str()))).then_some(place)
    }
}

/// The dependency trees of the guest builds that are npm packages, by the name
/// a pin gives (`lock`): written by `pill/scripts/guest-pins.py`, never by hand.
const GUEST_LOCKS: &[(&str, &str)] = &[
    ("pi", include_str!("../../../packaging/guest-locks/pi.json")),
    ("codex-security", include_str!("../../../packaging/guest-locks/codex-security.json")),
    ("cursor", include_str!("../../../packaging/guest-locks/cursor.json")),
    ("hermes", include_str!("../../../packaging/guest-locks/hermes.json")),
];

/// The builds for the guests of this machine, read once from
/// [`HARNESS_PINS_JSON`]. A guest is always of its machine's own processor
/// (`crate::vm::image::this_arch`): Linux on aarch64 on an Apple silicon Mac.
pub fn guest_pins() -> &'static [GuestPin] {
    static PINS: std::sync::OnceLock<Vec<GuestPin>> = std::sync::OnceLock::new();
    PINS.get_or_init(|| parse_guest_pins(HARNESS_PINS_JSON, std::env::consts::ARCH).expect("pill/packaging/harness-pins.json pins its builds for guests"))
}

/// A lowercase SHA-256.
fn is_sha256(sum: &str) -> bool {
    sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// One archive as the pins, or a lock beside them, write it.
fn guest_archive(harness: &str, at: &serde_json::Value) -> anyhow::Result<GuestArchive> {
    let text = |key: &str| at[key].as_str().map(str::to_owned).ok_or_else(|| anyhow::anyhow!("{harness}: its build for guests has no {key}"));
    let (url, sha256) = (text("url")?, text("sha256")?);
    anyhow::ensure!(url.starts_with("https://"), "{harness}: its build for guests is not https");
    anyhow::ensure!(is_sha256(&sha256), "{harness}: its build for guests has a bad sha256");
    let or_none = |key: &str| if at[key].is_null() { serde_json::json!([]) } else { at[key].clone() };
    Ok(GuestArchive {
        url,
        sha256,
        kind: if at["kind"].is_null() { GuestArchiveKind::default() } else { serde_json::from_value(at["kind"].clone())? },
        take: serde_json::from_value(at["take"].clone())?,
        leave: serde_json::from_value(or_none("leave"))?,
    })
}

/// The pins file's builds for guests on `arch` (`x86_64`, `aarch64`), typed.
/// Each is of its harness's own pinned version: one repinned without the
/// other is an error. (`linux-<arch>-musl` names a build that needs nothing of
/// the image's C library, `linux-<arch>` one for its glibc. A harness of two
/// programs has a list there.)
pub fn parse_guest_pins(text: &str, arch: &str) -> anyhow::Result<Vec<GuestPin>> {
    let all: serde_json::Value = serde_json::from_str(text)?;
    let mut out = Vec::new();
    for (harness, entry) in all["harnesses"].as_object().ok_or_else(|| anyhow::anyhow!("no harnesses"))? {
        let guest = &entry["guest"];
        let at = [format!("linux-{arch}-musl"), format!("linux-{arch}")].iter().map(|platform| &guest[platform.as_str()]).find(|at| !at.is_null()).cloned();
        let builds = match at {
            None => continue,
            Some(serde_json::Value::Array(builds)) => builds,
            Some(one) => vec![one],
        };
        let steps = entry["install"]["pinned"].as_array().cloned().unwrap_or_default();
        for build in builds {
            // The step of the install it is the same build as, for a guest.
            let program = build["program"].as_str();
            let of = build["of"].as_str().or(program);
            let step = match of {
                Some(of) => steps.iter().find(|step| step["name"] == of),
                None => steps.first(),
            };
            let step = step.ok_or_else(|| anyhow::anyhow!("{harness}: its build for guests is of no pinned step"))?;
            let version = step["version"].as_str().ok_or_else(|| anyhow::anyhow!("{harness}: no pinned version"))?.to_owned();
            let program = program.or_else(|| step["bin"].as_str()).or_else(|| step["name"].as_str()).ok_or_else(|| anyhow::anyhow!("{harness}: its build for guests names no program"))?.to_owned();
            let mut archives = Vec::new();
            if build["url"].is_string() {
                let archive = guest_archive(harness, &build)?;
                anyhow::ensure!(archive.url.contains(&version), "{harness}: its build for guests ({}) is not its pinned version, {version}", archive.url);
                archives.push(archive);
            }
            if let Some(name) = build["lock"].as_str() {
                let lock = GUEST_LOCKS.iter().find(|(known, _)| *known == name).ok_or_else(|| anyhow::anyhow!("{harness}: no guest lock {name}"))?.1;
                let lock: serde_json::Value = serde_json::from_str(lock)?;
                anyhow::ensure!(lock["version"].as_str() == Some(version.as_str()), "{harness}: its guest lock is not its pinned version, {version}");
                for one in lock[format!("linux-{arch}")].as_array().ok_or_else(|| anyhow::anyhow!("{harness}: its guest lock has nothing for {arch}"))? {
                    archives.push(guest_archive(harness, one)?);
                }
            }
            anyhow::ensure!(!archives.is_empty(), "{harness}: its build for guests is of nothing");
            let tree_sha256 = build["tree_sha256"].as_str().unwrap_or_default().to_owned();
            anyhow::ensure!(is_sha256(&tree_sha256), "{harness}: its build for guests has a bad tree_sha256");
            let write = if build["write"].is_null() { Default::default() } else { serde_json::from_value(build["write"].clone())? };
            out.push(GuestPin { harness: harness.clone(), program, version, archives, write, tree_sha256 });
        }
    }
    Ok(out)
}

/// A pin's builds by platform, each an `https` address and its SHA-256.
pub(crate) fn pinned_platforms(of: &str, builds: &serde_json::Value) -> anyhow::Result<BTreeMap<String, (String, String)>> {
    let mut platforms = BTreeMap::new();
    for (name, at) in builds.as_object().ok_or_else(|| anyhow::anyhow!("{of}: no platforms"))? {
        let url = at["url"].as_str().ok_or_else(|| anyhow::anyhow!("{of}/{name}: no url"))?;
        let sha = at["sha256"].as_str().ok_or_else(|| anyhow::anyhow!("{of}/{name}: no sha256"))?;
        anyhow::ensure!(url.starts_with("https://"), "{of}/{name}: not https");
        anyhow::ensure!(sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{of}/{name}: bad sha256");
        platforms.insert(name.clone(), (url.to_owned(), sha.to_owned()));
    }
    Ok(platforms)
}

/// This build's platform, as the pins name it.
pub fn platform() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("darwin-aarch64")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("darwin-x86_64")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x86_64")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("linux-aarch64")
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some("win32-x86_64")
    } else if cfg!(all(windows, target_arch = "aarch64")) {
        Some("win32-aarch64")
    } else {
        None
    }
}

/// This machine's system, as a person says it.
fn system_name() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    }
}

/// Whether this build of Pill can install `harness` here: Muse Code has no
/// build for Windows. None: Pill installs it and it has one; else why not.
pub fn no_build_here(harness: &str) -> Option<String> {
    no_build_for(harness, platform())
}

/// [`no_build_here`], on `platform`.
pub(crate) fn no_build_for(harness: &str, platform: Option<&str>) -> Option<String> {
    let pin = pin(harness)?;
    (!pin.builds_for(platform)).then(|| format!("{} has no build for {} ({}): its maker does not publish one", pin.name(), system_name(), std::env::consts::ARCH))
}

/// The variable that points the engine at a harness's own executable: a
/// build named there is the member's, never upgraded.
pub fn override_var(harness: &str) -> Option<&'static str> {
    Some(match pill_proto::api::harness_id(harness).as_str() {
        "claude-code" => "CLAUDE_CODE_EXECUTABLE",
        "codex" => "CODEX_EXECUTABLE",
        "codex-security" => "CODEX_SECURITY_EXECUTABLE",
        "opencode" => "OPENCODE_EXECUTABLE",
        "pi" => "PI_EXECUTABLE",
        "muse" => "MUSE_EXECUTABLE",
        _ => return None,
    })
}

/// The node's own harnesses folder: `PILL_HARNESSES_DIR`, else
/// `{data}/engine/harnesses`.
pub fn harnesses_dir(data: &Path) -> PathBuf {
    harnesses_dir_with(data, |name| std::env::var(name).ok())
}

pub fn harnesses_dir_with(data: &Path, var: impl Fn(&str) -> Option<String>) -> PathBuf {
    match var(HARNESSES_DIR_VAR).filter(|dir| !dir.trim().is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => data.join("engine").join("harnesses"),
    }
}

/// The system harnesses folder a node links from: `PILL_SYSTEM_HARNESSES_DIR`,
/// else [`SYSTEM_HARNESSES_DIR`].
pub fn system_harnesses_dir() -> PathBuf {
    std::env::var(SYSTEM_HARNESSES_VAR).ok().filter(|dir| !dir.trim().is_empty()).map_or_else(|| PathBuf::from(SYSTEM_HARNESSES_DIR), PathBuf::from)
}

/// `PATH` with `dir` first, once.
pub fn path_with_first(dir: &Path, path: Option<&std::ffi::OsStr>) -> std::ffi::OsString {
    let rest: Vec<PathBuf> = path.map(|path| std::env::split_paths(path).filter(|at| at != dir).collect()).unwrap_or_default();
    std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(rest)).unwrap_or_else(|_| dir.as_os_str().to_owned())
}

/// Whether what a harness says its version is (`said`, its first line)
/// meets `floor`: semver precedence, with Muse's `R<num>.<num>`
/// pre-release compared by number. Where the floor is a Muse release, a
/// word of `said` that carries one wins over a bare version before it
/// (Muse says `Muse Code 1.5.0 (1.5.0-R11039.1)`). Unreadable either way:
/// it does (a stand-in or a build the member chose is never taken for a
/// stale one).
pub fn version_meets_floor(said: &str, floor: &str) -> bool {
    let Ok(want) = semver::Version::parse(floor) else { return true };
    let versions = said_versions(said);
    let have = match muse_release(&want.pre) {
        Some(_) => versions.iter().find(|v| muse_release(&v.pre).is_some()).or(versions.first()),
        None => versions.first(),
    };
    let Some(have) = have.cloned() else { return true };
    let core = |v: &semver::Version| (v.major, v.minor, v.patch);
    match core(&have).cmp(&core(&want)) {
        std::cmp::Ordering::Greater => return true,
        std::cmp::Ordering::Less => return false,
        std::cmp::Ordering::Equal => {}
    }
    match (muse_release(&have.pre), muse_release(&want.pre)) {
        (Some(have), Some(want)) => have >= want,
        _ => have.cmp_precedence(&want).is_ge(),
    }
}

/// The versions what a harness says (`said`) names, word by word.
fn said_versions(said: &str) -> Vec<semver::Version> {
    said.split_whitespace()
        .map(|word| word.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | '[' | ']')).trim_start_matches(['v', 'V']).trim_end_matches(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .filter_map(|word| semver::Version::parse(word).ok())
        .collect()
}

/// Whether what a harness says (`said`) names the very version `wanted`,
/// never one it is only part of (`0.20.1` in `0.20.10`). No for a `wanted`
/// that is no version in full.
pub(crate) fn says_version(said: &str, wanted: &str) -> bool {
    semver::Version::parse(wanted.trim_start_matches(['v', 'V'])).is_ok_and(|wanted| said_versions(said).contains(&wanted))
}

/// The version what a harness says (`said`) names, alone: a Muse release
/// where one is named (`Muse Code 1.5.0 (1.5.0-R11039.1)` is
/// `1.5.0-R11039.1`), else its first version. None: none readable.
pub fn version_said(said: &str) -> Option<String> {
    let versions = said_versions(said);
    versions.iter().find(|v| muse_release(&v.pre).is_some()).or(versions.first()).map(ToString::to_string)
}

/// A Muse pre-release (`R11039.1`) as numbers.
fn muse_release(pre: &semver::Prerelease) -> Option<Vec<u64>> {
    let rest = pre.as_str().strip_prefix('R')?;
    rest.split('.').map(|part| part.parse::<u64>().ok()).collect()
}

/// A version named on the command line: ASCII letters, digits and `._+-`,
/// no leading `-`, no `..`, no `/`; a leading `v` before a digit dropped.
pub fn checked_version(given: &str) -> anyhow::Result<String> {
    let given = given.trim();
    anyhow::ensure!(
        !given.is_empty() && !given.starts_with('-') && !given.contains("..") && given.len() <= 128 && given.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c)),
        "{given:?} is not a version"
    );
    Ok(match given.strip_prefix(['v', 'V']) {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest.to_owned(),
        _ => given.to_owned(),
    })
}

/// The OpenCode versions its runs no longer take, as its settings name them
/// (`setup.unsupported` in `harnesses/opencode.json`): those refused, and
/// those taken all the same.
const OPENCODE_UNSUPPORTED: (&[&str], &[&str]) = (&["0.*", "1.*", "2.0.*", "2.1.*", "2.2.*", "2.3.0"], &["0.0.0-*"]);

/// The versions a harness's runs no longer take, refused before anything is
/// fetched: OpenCode before 2.3.1 (but its `0.0.0-*` pre-releases), Pi before
/// 1.x.
pub fn version_policy(harness: &str, version: &str) -> anyhow::Result<()> {
    match harness {
        "opencode" => {
            let words = |patterns: &[&str]| patterns.iter().map(|pattern| (*pattern).to_owned()).collect();
            let rule = pill_proto::wire::UnsupportedVersions { versions: words(OPENCODE_UNSUPPORTED.0), except: words(OPENCODE_UNSUPPORTED.1), ..Default::default() };
            anyhow::ensure!(!rule.rules_out(version), "OpenCode 2.3.1 or later is required: {version} is an earlier release");
            Ok(())
        }
        "pi" if version.starts_with("0.") => anyhow::bail!("Pi 1.x is required: {version} is a Pi 0 release"),
        _ => Ok(()),
    }
}

/// What an install did.
#[derive(Debug)]
pub struct Installed {
    pub harness: String,
    pub version: String,
    pub digest: String,
    /// The install's folder (`<dir>/<harness>/<version>`).
    pub folder: PathBuf,
    /// Its entrypoint (`<dir>/bin/<bin>`).
    pub wrapper: PathBuf,
    /// False: a completed install was there; nothing was fetched.
    pub fetched: bool,
}

/// Removes a staging folder unless disarmed: whatever goes wrong, nothing
/// half-made is left.
pub struct TmpGuard(Option<PathBuf>);

impl TmpGuard {
    pub fn new(path: PathBuf) -> Self {
        TmpGuard(Some(path))
    }
    pub fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TmpGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = make_writable(&path);
            let _ = std::fs::remove_dir_all(&path);
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// npm leaves some folders read-only: made writable again before a removal.
fn make_writable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::symlink_metadata(path)?;
        if meta.is_dir() {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(meta.permissions().mode() | 0o700));
            for entry in std::fs::read_dir(path)?.flatten() {
                let _ = make_writable(&entry.path());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// How old a staging entry that names no process must be to be swept: longer
/// than any install takes.
const STALE_AFTER: Duration = Duration::from_secs(2 * 3600);

/// Removes what installs into `dir` that were killed (out of time, out of
/// memory: no [`TmpGuard`] ran) left half-made: `.tmp-*` in it, and `.tmp-*`
/// and `.verify-*` in its `bin`. Never one of a process still there (another
/// harness installing meanwhile, or this one). At best: one that will not go
/// is left for the next sweep.
pub fn sweep_stale_tmps(dir: &Path) {
    for (folder, prefixes) in [(dir.to_path_buf(), &[".tmp-"][..]), (dir.join("bin"), &[".tmp-", ".verify-"][..])] {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if prefixes.iter().any(|prefix| name.starts_with(prefix)) && stale(&name, &entry.path()) {
                drop(TmpGuard::new(entry.path()));
            }
        }
    }
}

/// Whether the staging entry `name` at `path` is no running install's: its
/// process is gone ([`crate::process::alive`]), or, where it names none, it
/// is older than [`STALE_AFTER`].
fn stale(name: &str, path: &Path) -> bool {
    match tmp_pid(name) {
        Some(pid) => !crate::process::alive(pid),
        None => std::fs::symlink_metadata(path).and_then(|meta| meta.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > STALE_AFTER)),
    }
}

/// The process that made a staging entry: the number right before the UUID
/// in its name, whatever comes after (`.verify-<pid>-<uuid>-<command>`) or
/// before (`.tmp-<harness>-<version>-<pid>-<uuid>`).
fn tmp_pid(name: &str) -> Option<i32> {
    let parts: Vec<&str> = name.split('-').collect();
    let uuid = parts.iter().rposition(|part| part.len() == 32 && part.bytes().all(|b| b.is_ascii_hexdigit()))?;
    parts[uuid.checked_sub(1)?].parse().ok().filter(|pid| *pid > 0)
}

/// Whether `folder` holds a completed install: its marker holds `expected`
/// (any `sha512-`/`sha256:` digest where none is expected: a named
/// version, checked when it was installed) and its entry runs.
pub fn complete(folder: &Path, pin: &Pin, expected: Option<&str>) -> bool {
    let Ok(marker) = std::fs::read_to_string(folder.join(INSTALL_MARKER)) else { return false };
    let marker = marker.trim();
    let digest_ok = match expected {
        Some(expected) => marker == expected,
        None => marker.starts_with("sha512-") || marker.starts_with("sha256:"),
    };
    digest_ok && crate::setup::runnable(&pin.target_in(folder))
}

/// Install `harness` into `dir` at its pin, or at `version` (npm harnesses
/// alone, verified against what the registry says of it). `system`: a
/// read-only image folder linked from first, where it is not `dir`.
pub fn install(harness: &str, dir: &Path, version: Option<&str>, system: Option<&Path>) -> anyhow::Result<Installed> {
    let id = pill_proto::api::harness_id(harness);
    let pin = pin(&id).ok_or_else(|| anyhow::anyhow!("{harness} is not a harness pill-node installs"))?;
    let wanted = match version {
        None => pin.version.clone(),
        Some(given) => checked_version(given)?,
    };
    let pinned = wanted == pin.version;
    if !pinned {
        anyhow::ensure!(pin.is_npm(), "{id} installs its pinned build alone ({}), not {wanted}", pin.version);
        version_policy(&id, &wanted)?;
    }
    let expected = if pinned {
        Some(pin.digest().ok_or_else(|| anyhow::anyhow!(no_build_here(&id).unwrap_or_default()))?)
    } else {
        None
    };
    std::fs::create_dir_all(dir).map_err(|err| anyhow::anyhow!("cannot make {}: {err}", dir.display()))?;
    // Never Windows' `\\?\` form: npm and a batch file take no such path.
    let dir = zeron_harness::plain_path(std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()));
    sweep_stale_tmps(&dir);
    let system = system.filter(|system| std::fs::canonicalize(system).map_or(true, |at| at != dir));
    if let Some(system) = system {
        let linked = crate::sandbox_server::link_system_harnesses(system, &dir);
        if !linked.is_empty() {
            println!("linked from {}: {}", system.display(), linked.join(", "));
        }
    }
    let folder = dir.join(&id).join(&wanted);
    if complete(&folder, pin, expected.as_deref()) {
        let digest = std::fs::read_to_string(folder.join(INSTALL_MARKER))?.trim().to_owned();
        // The Node.js it was installed with may be gone since.
        node_ready(&dir, pin, &folder)?;
        let wrapper = put_command(&dir, pin, &wanted, &digest, system)?;
        keep_known(&dir, pin, &wanted, &folder, &wrapper);
        return Ok(Installed { harness: id, version: wanted, digest, folder, wrapper, fetched: false });
    }
    let staging = dir.join(format!(".tmp-{id}-{wanted}-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
    let mut guard = TmpGuard::new(staging.clone());
    std::fs::create_dir(&staging)?;
    let digest = match &pin.source {
        Source::Binary { platforms } => {
            let (url, sha) = platforms.get(platform().unwrap_or_default()).ok_or_else(|| anyhow::anyhow!("{id} has no build for this platform"))?;
            let to = staging.join(pin.entry());
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            runtime.block_on(download_verified(url, sha, &to, MUSE_USER_AGENT))?;
            set_mode(&to, 0o755)?;
            format!("sha256:{sha}")
        }
        Source::Npm { package, integrity, ignore_scripts } => {
            let asked = Package { name: package, version: &wanted, bin: &pin.bin, pinned: pinned.then_some(integrity.as_str()), ignore_scripts: *ignore_scripts };
            npm_install_with_any(&dir, &staging, pin, &asked)?
        }
    };
    if let Some(expected) = &expected {
        anyhow::ensure!(&digest == expected, "{id} {wanted}: verified {digest}, not the pinned {expected}");
    }
    write_new(&staging.join(INSTALL_MARKER), format!("{digest}\n").as_bytes())?;
    std::fs::create_dir_all(dir.join(&id))?;
    // Another install of this version finished meanwhile: it is kept (it
    // may be running), and this one's staging goes.
    if complete(&folder, pin, expected.as_deref()) {
        let digest = std::fs::read_to_string(folder.join(INSTALL_MARKER))?.trim().to_owned();
        // The Node.js it was installed with may be gone since.
        node_ready(&dir, pin, &folder)?;
        let wrapper = put_command(&dir, pin, &wanted, &digest, system)?;
        keep_known(&dir, pin, &wanted, &folder, &wrapper);
        return Ok(Installed { harness: id, version: wanted, digest, folder, wrapper, fetched: false });
    }
    put_folder(&staging, &folder)?;
    guard.disarm();
    node_ready(&dir, pin, &folder)?;
    let wrapper = verify_and_put(&dir, pin, &wanted, &digest, &folder)?;
    record_or_warn(&dir, pin, &wanted, &folder);
    Ok(Installed { harness: id, version: wanted, digest, folder, wrapper, fetched: true })
}

/// `staging` renamed to `folder`, in place of whatever incomplete or other
/// build is there under that name.
pub(crate) fn put_folder(staging: &Path, folder: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(folder).is_ok() {
        let _ = make_writable(folder);
        std::fs::remove_dir_all(folder).or_else(|_| std::fs::remove_file(folder))?;
    }
    while_held(|| std::fs::rename(staging, folder))
}

/// `change` tried again for a moment while Windows says another process
/// holds the file open: the malware scanner reads what was just written,
/// and a command that just ended lets go of its own late.
fn while_held(mut change: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let until = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match change() {
            // Access denied, a sharing violation, a lock violation.
            Err(err) if cfg!(windows) && matches!(err.raw_os_error(), Some(5 | 32 | 33)) && std::time::Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            done => return done,
        }
    }
}

fn write_new(path: &Path, body: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(body)?;
    file.sync_all()
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

/// A path in single quotes, for `sh`.
fn sh_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// A wrapper's own lines, `# ` before each: the harness, its version and
/// digest (so a version cache keyed by a file's size and time misses after
/// an upgrade), and what it runs, which the harness crate reads back
/// ([`zeron_harness::managed_wrapper_in`]) to find a package's root and, on
/// Windows, to start it with no `cmd.exe` between.
fn wrapper_lines(pin: &Pin, target: &str, version: &str, digest: &str, node: Option<(&str, &[String])>) -> Vec<String> {
    let prefix: String = digest.chars().filter(|c| c.is_ascii_alphanumeric() || "+/=:-".contains(*c)).take(24).collect();
    let mut lines = vec![format!("# pill-harness: {} {version} {prefix}", pin.harness), format!("{}{target}", zeron_harness::MANAGED_WRAPPER_TARGET)];
    if let Some((node, args)) = node {
        lines.push(format!("{}{node}", zeron_harness::MANAGED_WRAPPER_NODE));
        lines.extend(args.iter().map(|arg| format!("{}{arg}", zeron_harness::MANAGED_WRAPPER_NODE_ARG)));
    }
    lines
}

/// The wrapper `<dir>/bin/<bin>` runs a version's entry through: its own
/// lines ([`wrapper_lines`]), then the command. It never changes `PATH`: a
/// Node script is run by the `node` its install found (`node`, with the
/// arguments its shebang gives it), anything else directly.
pub fn wrapper_text(pin: &Pin, target: &Path, version: &str, digest: &str, node: Option<&(PathBuf, Vec<String>)>) -> String {
    let shown = node.map(|(node, args)| (node.to_string_lossy(), args.as_slice()));
    let mut text = "#!/bin/sh\n".to_owned();
    for line in wrapper_lines(pin, &target.to_string_lossy(), version, digest, shown.as_ref().map(|(node, args)| (node.as_ref(), *args))) {
        text.push_str(&line);
        text.push('\n');
    }
    match node {
        Some((node, args)) => {
            let args: String = args.iter().map(|arg| format!(" {}", sh_quote(Path::new(arg)))).collect();
            text.push_str(&format!("exec {}{args} {} \"$@\"\n", sh_quote(node), sh_quote(target)));
        }
        None => text.push_str(&format!("exec {} \"$@\"\n", sh_quote(target))),
    }
    text
}

/// [`wrapper_text`] as a Windows batch file, `<dir>\\bin\\<bin>.cmd`. `cmd.exe`
/// reads a batch file in the console's code page, so a path under `dir` is
/// said from the wrapper's own folder (`%~dp0`), whatever letters the
/// person's name has, and any other with letters past ASCII is read as UTF-8
/// (`chcp 65001`).
pub fn windows_wrapper_text(pin: &Pin, dir: &str, target: &str, version: &str, digest: &str, node: Option<(&str, &[String])>) -> String {
    let said = |path: &str| {
        let under = path.strip_prefix(dir).and_then(|rest| rest.strip_prefix('\\'));
        // `%` in a batch file begins a variable; doubled, it is itself.
        match under {
            Some(rest) => format!("\"%~dp0..\\{}\"", rest.replace('%', "%%")),
            None => format!("\"{}\"", path.replace('%', "%%")),
        }
    };
    let mut command: Vec<String> = Vec::new();
    if let Some((node, args)) = node {
        command.push(said(node));
        command.extend(args.iter().map(|arg| format!("\"{}\"", arg.replace('%', "%%"))));
    }
    command.push(said(target));
    let command = command.join(" ");
    let mut text = "@echo off\r\n".to_owned();
    for line in wrapper_lines(pin, target, version, digest, node) {
        text.push_str(&format!("REM {}\r\n", line.trim_start_matches("# ")));
    }
    if !command.is_ascii() {
        text.push_str("chcp 65001 >nul\r\n");
    }
    text.push_str(&format!("{command} %*\r\n"));
    text
}

/// What a Node shebang asks for besides `node` itself: `#!/usr/bin/env
/// node`, `#!/usr/bin/env -S node --flag` or `#!/path/to/node --flag`.
/// None: not a Node script.
pub fn node_shebang(first_line: &str) -> Option<Vec<String>> {
    let rest = first_line.strip_prefix("#!")?.trim();
    let mut words = rest.split_whitespace();
    let program = words.next()?;
    let is_node = |word: &str| Path::new(word).file_name().is_some_and(|name| name == "node");
    if is_node(program) {
        return Some(words.map(str::to_owned).collect());
    }
    if Path::new(program).file_name().is_some_and(|name| name == "env") {
        let mut words = words.skip_while(|word| word.starts_with('-'));
        let program = words.next()?;
        return is_node(program).then(|| words.map(str::to_owned).collect());
    }
    None
}

/// The first line of `path` (up to [`FIRST_LINE_CAP`] bytes, however long
/// a shebang's arguments run), without its newline.
fn first_line(path: &Path) -> Option<String> {
    use std::io::{BufRead as _, Read as _};
    let file = std::fs::File::open(path).ok()?;
    let mut line = Vec::new();
    std::io::BufReader::new(file.take(FIRST_LINE_CAP)).read_until(b'\n', &mut line).ok()?;
    let line = String::from_utf8_lossy(&line);
    Some(line.trim_end_matches(['\n', '\r']).to_owned())
}

/// The most of a script's first line read for its shebang.
const FIRST_LINE_CAP: u64 = 64 * 1024;

/// The arguments `node` runs `target` with, where it is a Node script: its
/// shebang's, or none for a JavaScript file with no shebang.
fn node_script(target: &Path) -> Option<Vec<String>> {
    let first = first_line(target)?;
    node_shebang(&first).or_else(|| {
        let script = target.extension().is_some_and(|ext| ["js", "mjs", "cjs"].iter().any(|js| ext.eq_ignore_ascii_case(js)));
        (script && !first.starts_with("#!")).then(Vec::new)
    })
}

/// A Node.js for what `pin` installed at `folder` to run on, fetched where
/// it is a Node script and the machine has none it takes.
fn node_ready(dir: &Path, pin: &Pin, folder: &Path) -> anyhow::Result<()> {
    if pin.is_npm() && node_script(&pin.target_in(folder)).is_some() && node_runtime::find_node(dir, &pin.node).is_none() {
        node_runtime::fetch(dir)?;
    }
    Ok(())
}

/// The wrapper text for `version` of `pin` installed in `dir`.
fn wrapper_for(dir: &Path, pin: &Pin, version: &str, digest: &str) -> anyhow::Result<String> {
    let target = pin.target_in(&dir.join(&pin.harness).join(version));
    let node = if pin.is_npm() { node_script(&target).and_then(|args| Some((node_runtime::find_node(dir, &pin.node)?, args))) } else { None };
    for path in std::iter::once(&target).chain(node.as_ref().map(|(node, _)| node)) {
        anyhow::ensure!(!path.to_string_lossy().contains(['\n', '\r', '"']), "{} cannot be named in a wrapper", path.display());
    }
    if cfg!(windows) {
        let node = node.as_ref().map(|(node, args)| (node.to_string_lossy(), args.as_slice()));
        return Ok(windows_wrapper_text(pin, &dir.to_string_lossy(), &target.to_string_lossy(), version, digest, node.as_ref().map(|(node, args)| (node.as_ref(), *args))));
    }
    Ok(wrapper_text(pin, &target, version, digest, node.as_ref()))
}

/// `text` written as an executable file beside `to`, then renamed onto it.
fn put_executable(to: &Path, text: &str) -> anyhow::Result<()> {
    let bin = to.parent().ok_or_else(|| anyhow::anyhow!("{} has no folder", to.display()))?;
    let name = to.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let aside = bin.join(format!(".tmp-{name}-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
    let written = (|| {
        write_new(&aside, text.as_bytes())?;
        set_mode(&aside, 0o755)?;
        // Onto a file already there on every platform: Rust's rename
        // replaces one on Windows too.
        while_held(|| std::fs::rename(&aside, to))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&aside);
    }
    Ok(written?)
}

/// `<dir>/bin/<bin>` pointed at `<dir>/<harness>/<version>`, written aside
/// and renamed into place (left as it is where it says this already).
pub fn write_wrapper(dir: &Path, pin: &Pin, version: &str, digest: &str) -> anyhow::Result<PathBuf> {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin)?;
    let text = wrapper_for(dir, pin, version, digest)?;
    let to = bin.join(pin.command());
    if std::fs::read_to_string(&to).is_ok_and(|have| have == text) && crate::setup::runnable(&to) {
        return Ok(to);
    }
    put_executable(&to, &text)?;
    Ok(to)
}

/// [`write_wrapper`] for an install that was here already: where the image's
/// own command (`system`) says the same but for its folder, `<dir>/bin/<bin>`
/// is, or stays, a link to that one ([`crate::sandbox_server::share_command`]),
/// with no moment as a second file the engine would compare with it.
fn put_command(dir: &Path, pin: &Pin, version: &str, digest: &str, system: Option<&Path>) -> anyhow::Result<PathBuf> {
    if let Some(system) = system {
        let text = wrapper_for(dir, pin, version, digest)?;
        match crate::sandbox_server::share_command(system, dir, pin, &text) {
            Ok(true) => return Ok(dir.join("bin").join(pin.command())),
            Ok(false) => {}
            Err(err) => eprintln!("{}: its command could not be made the image's own, and is written beside it: {err}", pin.harness),
        }
    }
    write_wrapper(dir, pin, version, digest)
}

/// How long a new install's `--version` may take before it is taken for
/// broken, and removed: its first start waits while the system's malware
/// scanner (Windows Defender) reads a binary of a few hundred megabytes.
const VERIFY_WAIT: Duration = Duration::from_secs(60);

/// What [`VERSIONS_FILE`] says of one harness. No more than this is ever
/// written there: nothing of a person, a node or its settings.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Recorded {
    /// The version installed, as its folder is named.
    pub version: String,
    /// The file its command runs, from the harnesses folder (so that the
    /// folder can be copied elsewhere whole).
    pub path: String,
    /// That file's size in bytes, and when it was last written in seconds
    /// since 1970, links followed: with either changed the record is void.
    pub size: u64,
    pub mtime_secs: u64,
}

/// The size of the file at `path` and when it was written, as [`Recorded`]
/// has them.
fn stat_of(path: &Path) -> std::io::Result<(u64, u64)> {
    let meta = std::fs::metadata(path)?;
    let written = meta.modified()?.duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    Ok((meta.len(), written))
}

/// The version `<dir>/bin/<bin>` says it runs (its `pill-harness:` line).
pub(crate) fn wrapper_version(dir: &Path, pin: &Pin) -> Option<String> {
    let command = std::fs::read_to_string(dir.join("bin").join(pin.command())).ok()?;
    command.lines().find_map(|line| {
        let mut words = line.split_once("pill-harness: ")?.1.split_whitespace();
        (words.next()? == pin.harness).then(|| words.next().map(str::to_owned))?
    })
}

/// All of `<dir>/.versions.json`, by harness. One that is missing or cannot
/// be read says nothing.
fn read_versions(dir: &Path) -> serde_json::Map<String, serde_json::Value> {
    std::fs::read(dir.join(VERSIONS_FILE)).ok().and_then(|body| serde_json::from_slice(&body).ok()).unwrap_or_default()
}

/// The version of the harness installed in the harnesses folder `dir`, as
/// [`VERSIONS_FILE`] has it: only while the file it names is as it was
/// written, and the command there runs that version. Three small reads,
/// nothing run. An image whose files were all given the time 0 still counts.
pub fn recorded_version(dir: &Path, pin: &Pin) -> Option<String> {
    let recorded: Recorded = serde_json::from_value(read_versions(dir).remove(&pin.harness)?).ok()?;
    let (size, written) = stat_of(&dir.join(&recorded.path)).ok()?;
    let same = size == recorded.size && (written == recorded.mtime_secs || written == 0);
    (same && wrapper_version(dir, pin)? == recorded.version).then_some(recorded.version)
}

/// [`recorded_version`] of `harness` run as `command`, with the harnesses
/// folder that says so: the one `command` is in the `bin` of, else the one
/// its link leads to (a provider's image). None for any other command.
pub fn recorded_command(harness: &str, command: &Path) -> Option<(String, PathBuf)> {
    let pin = pin(harness)?;
    let of = |command: &Path| {
        let bin = command.parent().filter(|bin| bin.file_name().is_some_and(|name| name == "bin"))?;
        let dir = (command.file_name()? == pin.command().as_str()).then(|| bin.parent())??;
        Some((recorded_version(dir, pin)?, dir.to_path_buf()))
    };
    of(command).or_else(|| of(&std::fs::canonicalize(command).ok()?))
}

/// The version recorded for the command at `command`, whichever harness's it
/// is ([`recorded_command`]).
pub(crate) fn recorded_as(command: &Path) -> Option<String> {
    let name = command.file_name()?.to_str()?;
    let pin = pins().iter().find(|pin| pin.command() == name)?;
    recorded_command(&pin.harness, command).map(|(version, _)| version)
}

/// Writes what is installed in `folder` into `<dir>/.versions.json`, the
/// other harnesses' entries as they were.
fn record(dir: &Path, pin: &Pin, version: &str, folder: &Path) -> anyhow::Result<()> {
    let target = pin.target_in(folder);
    let (size, mtime_secs) = stat_of(&target)?;
    let path = target.strip_prefix(dir)?.to_string_lossy().into_owned();
    let entry = serde_json::to_value(Recorded { version: version.to_owned(), path, size, mtime_secs })?;
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(VERSIONS_LOCK))?;
    lock.lock()?;
    let mut all = read_versions(dir);
    if all.get(&pin.harness) == Some(&entry) {
        return Ok(());
    }
    all.insert(pin.harness.clone(), entry);
    let aside = dir.join(format!(".tmp-versions-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
    let _aside = TmpGuard::new(aside.clone());
    write_new(&aside, &serde_json::to_vec_pretty(&all)?)?;
    while_held(|| std::fs::rename(&aside, dir.join(VERSIONS_FILE)))?;
    Ok(())
}

/// [`record`], which no install fails for: without it the version is asked
/// of the harness, as before.
fn record_or_warn(dir: &Path, pin: &Pin, version: &str, folder: &Path) {
    if let Err(err) = record(dir, pin, version, folder) {
        eprintln!("{} {version} is installed, but {VERSIONS_FILE} could not be written: {err:#}", pin.harness);
    }
}

/// Where Node.js keeps what it compiled of this harness, for one whose start
/// gains by it: Pi alone. Its modules load a quarter faster from there.
/// Codex's launcher is one small file that gains nothing, the others are no
/// Node.js programs or gain only in a command a run rarely starts, and the
/// variable would reach every command their agents start
/// ([`crate::harness_tools::compile_cache_for`]).
fn compile_cache_in(dir: &Path, pin: &Pin) -> Option<PathBuf> {
    (pin.harness == "pi").then(|| dir.join(COMPILE_CACHE_DIR))
}

/// For an install that was here already: its record, and its compiled code
/// where there is none or it is another build's: compiled aside, and put in
/// place of what was there only once it ran ([`put_compile_cache`]). No
/// install fails for either.
fn keep_known(dir: &Path, pin: &Pin, version: &str, folder: &Path, command: &Path) {
    if let Some(cache) = compile_cache_in(dir, pin)
        && (!cache.is_dir() || recorded_version(dir, pin).as_deref() != Some(version))
    {
        let staging = compile_cache_aside(dir);
        let _staging = TmpGuard::new(staging.clone());
        let kept = run_version(command, verify_home_in(dir, &|name: &str| std::env::var(name).ok()).as_deref(), Some(&staging))
            .and_then(|()| Ok(put_compile_cache(dir, &staging, &cache)?));
        if let Err(err) = kept {
            eprintln!("{} {version} is installed, but its compiled code could not be kept: {err:#}", pin.harness);
        }
    }
    record_or_warn(dir, pin, version, folder);
}

/// A new install's wrapper, first written beside the real one
/// (`.verify-*`) and run with `--version` (its own updates off): only an
/// install that answers is put in place of `<dir>/bin/<bin>`. One that
/// does not is removed (`folder`) and the wrapper there before is kept, with
/// the code compiled for it: this one's is compiled aside (`.tmp-*`), and
/// takes its place last ([`put_compile_cache`]).
fn verify_and_put(dir: &Path, pin: &Pin, version: &str, digest: &str, folder: &Path) -> anyhow::Result<PathBuf> {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin)?;
    let text = wrapper_for(dir, pin, version, digest)?;
    // Its command's own ending: Windows runs a file by it.
    let verify = bin.join(format!(".verify-{}-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple(), pin.command()));
    let staged = compile_cache_in(dir, pin).map(|cache| (compile_cache_aside(dir), cache));
    let _staged = staged.as_ref().map(|(staging, _)| TmpGuard::new(staging.clone()));
    let checked = (|| -> anyhow::Result<()> {
        write_new(&verify, text.as_bytes())?;
        set_mode(&verify, 0o755)?;
        run_version(&verify, verify_home_in(dir, &|name: &str| std::env::var(name).ok()).as_deref(), staged.as_ref().map(|(staging, _)| staging.as_path()))
    })();
    let _ = std::fs::remove_file(&verify);
    if let Err(why) = checked {
        let _ = make_writable(folder);
        let _ = std::fs::remove_dir_all(folder);
        anyhow::bail!("{} {version} was installed but does not run ({why:#}); it was taken out again", pin.harness);
    }
    let to = bin.join(pin.command());
    put_executable(&to, &text)?;
    if let Some((staging, cache)) = &staged
        && let Err(err) = put_compile_cache(dir, staging, cache)
    {
        eprintln!("{} {version} is installed, but its compiled code could not be kept: {err}", pin.harness);
    }
    Ok(to)
}

/// A name in `dir` for compiled code on its way in or out, swept like any
/// other staging ([`sweep_stale_tmps`]).
fn compile_cache_aside(dir: &Path) -> PathBuf {
    dir.join(format!(".tmp-{COMPILE_CACHE_DIR}-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()))
}

/// What Node.js compiled into `staging` put in place of `cache`, by renames:
/// a harness starting meanwhile finds the one whole, or the other, or none
/// for a moment, never half of one. What an older version left is of no use
/// to this one, so it goes even where Node.js kept nothing in `staging`.
fn put_compile_cache(dir: &Path, staging: &Path, cache: &Path) -> std::io::Result<()> {
    let old = compile_cache_aside(dir);
    let _old = TmpGuard::new(old.clone());
    for (from, to) in [(cache, old.as_path()), (staging, cache)] {
        if std::fs::symlink_metadata(from).is_ok() {
            while_held(|| std::fs::rename(from, to))?;
        }
    }
    Ok(())
}

/// How much of a `--version`'s output (its last bytes) is kept for its error.
const VERIFY_KEEP: usize = 4096;

/// Set by a warm base's staging alone: a new install's `--version` runs in
/// a throwaway home, so what a first run writes is never baked into the
/// image's own home. Never on macOS (the person's Keychain is found through
/// their own `HOME`), and never otherwise: a member's or a sandbox's
/// version managers (Volta, asdf, mise) find their shims through theirs.
pub const VERIFY_ISOLATED_HOME_VAR: &str = "PILL_INSTALL_VERIFY_ISOLATED_HOME";

/// The XDG folders a `--version` is given inside its throwaway home.
const VERIFY_XDG: &[(&str, &str)] = &[("XDG_CONFIG_HOME", ".config"), ("XDG_CACHE_HOME", ".cache"), ("XDG_DATA_HOME", ".local/share"), ("XDG_STATE_HOME", ".local/state")];

/// Where a new install's `--version` keeps its throwaway home: inside the
/// harnesses folder `dir` (a `.tmp-*` there, which a failed staging sweeps)
/// where [`VERIFY_ISOLATED_HOME_VAR`] asks for one off macOS; else none.
fn verify_home_in(dir: &Path, var: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    (!cfg!(target_os = "macos") && var(VERIFY_ISOLATED_HOME_VAR).as_deref() == Some("1")).then(|| dir.to_path_buf())
}

/// A throwaway home under `under`, with its XDG folders: none where it
/// cannot be made (the check then runs in the home it has: a folder this
/// install could not make is never the harness's failure).
fn throwaway_home(under: &Path) -> Option<(TmpGuard, PathBuf)> {
    let home = under.join(format!(".tmp-verify-home-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
    let made = std::fs::create_dir(&home).map(|()| TmpGuard::new(home.clone()));
    let guard = match made {
        Ok(guard) => guard,
        Err(err) => {
            eprintln!("warning: no throwaway home for a version check in {}: {err}", under.display());
            return None;
        }
    };
    if let Err(err) = VERIFY_XDG.iter().try_for_each(|(_, at)| std::fs::create_dir_all(home.join(at))) {
        eprintln!("warning: no throwaway home for a version check in {}: {err}", under.display());
        return None;
    }
    Some((guard, home))
}

/// `command --version`, within [`VERIFY_WAIT`], must end well. With
/// `isolated_under` (a warm base's staging: [`verify_home_in`]) it runs
/// with a throwaway `HOME` and XDG folders there, removed after; else in
/// the installer's own. Its output is read as it comes (a chatty one never
/// stalls on a full pipe), and kept for its error alone. It runs in a
/// process group of its own, killed whichever way the check ends (it
/// ended, it was late, or this unwound), as the node's other version
/// probes are: what a launcher starts on `--version` is never left running.
/// With `compile_cache`, Node.js keeps the code it compiles there
/// ([`compile_cache_in`]).
fn run_version(command: &Path, isolated_under: Option<&Path>, compile_cache: Option<&Path>) -> anyhow::Result<()> {
    run_version_within(command, isolated_under, compile_cache, VERIFY_WAIT)
}

/// [`run_version`], waited for at most `wait`.
fn run_version_within(command: &Path, isolated_under: Option<&Path>, compile_cache: Option<&Path>, wait: Duration) -> anyhow::Result<()> {
    let mut run = Command::new(command);
    run.arg("--version").envs(crate::setup::PROBE_NO_AUTO_UPDATE_ENV.iter().copied());
    if let Some(cache) = compile_cache {
        // `NODE_OPTIONS` can have Node.js load the installer's own modules,
        // whose code would be kept with the harness's.
        run.env(COMPILE_CACHE_VAR, cache).env_remove("NODE_OPTIONS");
    }
    let _home = isolated_under.and_then(throwaway_home).map(|(guard, home)| {
        run.env("HOME", &home);
        for (var, under) in VERIFY_XDG {
            run.env(var, home.join(under));
        }
        guard
    });
    run.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut run, 0);
    let mut child = spawn_written(&mut run)?;
    let mut ends = crate::connections::Ends::new(Some(child.id()));
    let (stdout, stderr) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let until = std::time::Instant::now() + wait;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            // Ended: what it left behind in its group goes too, so its
            // pipes close and are read to their end.
            ends.fire();
            break Some(status);
        }
        if std::time::Instant::now() >= until {
            ends.fire();
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    match status {
        Some(status) if status.success() => Ok(()),
        Some(status) => {
            // A child of it may hold the pipes open: what was read is
            // taken within a moment in all, not waited on.
            let by = std::time::Instant::now() + Duration::from_millis(500);
            let tail = |from: std::sync::mpsc::Receiver<Vec<u8>>| {
                let left = by.saturating_duration_since(std::time::Instant::now());
                String::from_utf8_lossy(&from.recv_timeout(left).unwrap_or_default()).trim().to_owned()
            };
            let said = [tail(stderr), tail(stdout)].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
            anyhow::bail!("`--version` exited with {status}: {said}")
        }
        None => anyhow::bail!("`--version` did not answer in {} s", wait.as_secs().max(1)),
    }
}

/// `run` started, though its file was only just written: while another
/// thread of this process forks, its child holds every file open for
/// writing in that moment until it execs, and running the file meanwhile
/// fails with `ETXTBSY`. Tried again for a moment, then the error stands.
#[cfg(unix)]
pub(crate) fn spawn_written(run: &mut Command) -> std::io::Result<std::process::Child> {
    let until = std::time::Instant::now() + Duration::from_secs(1);
    loop {
        match run.spawn() {
            Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) && std::time::Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
            spawned => return spawned,
        }
    }
}

/// Elsewhere a file just written is never busy that way: `run` starts at once.
#[cfg(not(unix))]
pub(crate) fn spawn_written(run: &mut Command) -> std::io::Result<std::process::Child> {
    crate::process::with_spawn_lock(|| run.spawn())
}

/// `from` read to its end on a thread of its own, its last [`VERIFY_KEEP`]
/// bytes sent once it ends.
pub(crate) fn drain<R: std::io::Read + Send + 'static>(from: Option<R>) -> std::sync::mpsc::Receiver<Vec<u8>> {
    let (send, kept) = std::sync::mpsc::channel();
    if let Some(mut from) = from {
        std::thread::spawn(move || {
            let (mut tail, mut buf) = (Vec::new(), [0u8; 8192]);
            while let Ok(read @ 1..) = from.read(&mut buf) {
                tail.extend_from_slice(&buf[..read]);
                if tail.len() > VERIFY_KEEP {
                    tail.drain(..tail.len() - VERIFY_KEEP);
                }
            }
            let _ = send.send(tail);
        });
    }
    kept
}

/// `url` fetched into `to`, its SHA-256 checked as it streams in against
/// `sha256` (lowercase hex): `to` is removed on any failure. A failure
/// another attempt could fix (a dropped connection, a 5xx, a 408 or 429, a
/// stall) is retried, from the start, after the shared installer pauses. One
/// that begins on `https` is never redirected off it.
pub async fn download_verified(url: &str, sha256: &str, to: &Path, user_agent: &str) -> anyhow::Result<()> {
    download_verified_with(url, sha256, to, user_agent, zeron_harness::archive_install::DOWNLOAD_RETRY_DELAYS, DOWNLOAD_CAP).await
}

/// [`download_verified`], pausing `delays` between attempts and refusing more
/// than `cap` bytes.
async fn download_verified_with(url: &str, sha256: &str, to: &Path, user_agent: &str, delays: &[Duration], cap: u64) -> anyhow::Result<()> {
    let result = download_retried(url, sha256, to, user_agent, delays, cap).await;
    if result.is_err() {
        let _ = std::fs::remove_file(to);
    }
    result
}

async fn download_retried(url: &str, sha256: &str, to: &Path, user_agent: &str, delays: &[Duration], cap: u64) -> anyhow::Result<()> {
    let client = &download_client(url, user_agent).build()?;
    zeron_harness::archive_install::retry_download(url, delays, move || async move {
        let result = download_inner(client, url, sha256, to, cap).await;
        if result.is_err() {
            // `to` is opened `create_new`: the next attempt starts with none.
            let _ = std::fs::remove_file(to);
        }
        result
    })
    .await
    .map_err(|(error, attempts)| if attempts > 1 { anyhow::anyhow!("{error:#} (after {attempts} attempts)") } else { error })
}

/// What fetches `url`: where that is `https`, `https` alone, so no redirect
/// leads to an address anyone on the way could answer for. (A test's own
/// server is plain `http`.)
fn download_client(url: &str, user_agent: &str) -> reqwest::ClientBuilder {
    reqwest::Client::builder().user_agent(user_agent).connect_timeout(CONNECT_TIMEOUT).https_only(is_https(url))
}

/// Whether `url` is an `https` one, read as the client itself reads it (space
/// before it, or its scheme in capitals, changes nothing).
fn is_https(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| url.scheme() == "https")
}

async fn download_inner(client: &reqwest::Client, url: &str, sha256: &str, to: &Path, cap: u64) -> Result<(), zeron_harness::archive_install::DownloadAttempt<anyhow::Error>> {
    use zeron_harness::archive_install::DownloadAttempt::{Fail, Retry};
    use zeron_harness::archive_install::{is_retryable_http_status, is_retryable_reqwest_error};
    let transport = |e: reqwest::Error| if is_retryable_reqwest_error(&e) { Retry(anyhow::Error::from(e)) } else { Fail(anyhow::Error::from(e)) };
    let response = tokio::time::timeout(STALL_TIMEOUT, client.get(url).send())
        .await
        .map_err(|_| Retry(anyhow::anyhow!("{url}: no answer in {} s", STALL_TIMEOUT.as_secs())))?
        .map_err(transport)?;
    let status = response.status();
    let mut response = response.error_for_status().map_err(|e| if is_retryable_http_status(status) { Retry(anyhow::Error::from(e)) } else { Fail(anyhow::Error::from(e)) })?;
    if let Some(length) = response.content_length()
        && length > cap
    {
        return Err(Fail(anyhow::anyhow!("{url}: {length} bytes is more than the {cap} allowed")));
    }
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(to).map_err(|e| Fail(anyhow::Error::from(e)))?;
    let mut hasher = sha2::Sha256::new();
    let mut total: u64 = 0;
    loop {
        let chunk = tokio::time::timeout(STALL_TIMEOUT, response.chunk())
            .await
            .map_err(|_| Retry(anyhow::anyhow!("{url}: the download stalled for {} s", STALL_TIMEOUT.as_secs())))?
            .map_err(transport)?;
        let Some(chunk) = chunk else { break };
        total += chunk.len() as u64;
        if total > cap {
            return Err(Fail(anyhow::anyhow!("{url}: more than the {cap} bytes allowed")));
        }
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|e| Fail(anyhow::Error::from(e)))?;
    }
    file.sync_all().map_err(|e| Fail(anyhow::Error::from(e)))?;
    let got: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != sha256 {
        return Err(Fail(anyhow::anyhow!("{url}: SHA-256 {got} is not the pinned {sha256}")));
    }
    Ok(())
}

/// `command.output()` with its start under the process-wide spawn lock
/// (`crate::process::spawn_lock`), waited on outside it: what `output()`
/// does (no input, both outputs read), without letting a confined child's
/// streams be inherited while it starts.
fn output_locked(command: &mut Command) -> std::io::Result<std::process::Output> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    crate::process::with_spawn_lock(|| command.spawn())?.wait_with_output()
}

/// Which of npm's two release cutoffs is overridden, never both: npm 11.10.0
/// to 11.14.1 take `before` and `min-release-age` for exclusive, and refuse to
/// run at all where both are set to anything, by whatever `.npmrc` or variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CutoffOverride {
    /// `before=null`. Lifts either cutoff, except on those versions, which
    /// refuse it beside a `min-release-age` of the person's.
    Before,
    /// `min-release-age=0`, for that one case: an older npm does not know it,
    /// and those versions refuse it beside a `before`.
    MinReleaseAge,
}

impl CutoffOverride {
    /// The one npm takes, as `probe` (an [`npm_command`] with
    /// [`CutoffOverride::Before`]) finds without the network. Any other failure,
    /// or no answer within `wait`, is not about the cutoffs, and is left for
    /// the run that follows to say.
    fn taken_by(mut probe: Command, wait: Duration) -> CutoffOverride {
        probe.args(["config", "get", "registry"]);
        let refused = node_runtime::output_within(probe, wait)
            .is_some_and(|output| !output.status.success() && [&output.stderr, &output.stdout].iter().any(|said| String::from_utf8_lossy(said).to_ascii_lowercase().contains("cannot be provided when using")));
        if refused { CutoffOverride::MinReleaseAge } else { CutoffOverride::Before }
    }

    /// Its variable. npm skips an empty value, so neither is one.
    fn env(self) -> (&'static str, &'static str) {
        match self {
            CutoffOverride::Before => ("npm_config_before", "null"),
            CutoffOverride::MinReleaseAge => ("npm_config_min_release_age", "0"),
        }
    }
}

/// `npm` ([`Runtime::npm_command`]) with an isolated cache, no telemetry,
/// notices or audit, and no release-age cutoff.
///
/// The person's own npm settings stay in force (their registry, proxy, CA and
/// sign-in may be the only way to the package), except `min-release-age` and
/// `before`: npm answers `ETARGET` for a harness's exact version where it is
/// newer than the cutoff. That lifts the cutoff for all npm installs with it
/// too: the platform packages released alongside a harness, which need it, but
/// also any dependency a harness asks for by range (`@cursor/sdk` and
/// `@xai-official/grok` have some), then taken at its newest.
///
/// One variable does it, `cutoff`'s, as some versions of npm refuse the two
/// together: `before=null`, or `min-release-age=0` where
/// [`CutoffOverride::taken_by`] finds that refused.
/// npm reads the environment over every `.npmrc` (project, user and global),
/// and hands it to any npm an install script starts.
fn npm_command(runtime: &Runtime, cache: &Path, cutoff: CutoffOverride) -> Command {
    npm_command_from(runtime.npm_command(), cache, cutoff, std::env::vars_os().map(|(name, _)| name))
}

/// Whether npm reads the environment variable `name` as its `min-release-age`
/// or `before`: in any case, `-` and `_` alike.
fn is_npm_release_cutoff(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|name| matches!(name.to_ascii_lowercase().replace('-', "_").as_str(), "npm_config_min_release_age" | "npm_config_before"))
}

/// [`npm_command`] on `command`, which inherits the variables named
/// `inherited`. Another spelling of a cutoff would reach npm beside the one
/// set here, and win over it or be refused with it, so each is removed first.
fn npm_command_from(mut command: Command, cache: &Path, cutoff: CutoffOverride, inherited: impl IntoIterator<Item = std::ffi::OsString>) -> Command {
    for name in inherited.into_iter().filter(|name| is_npm_release_cutoff(name)) {
        command.env_remove(name);
    }
    let (name, value) = cutoff.env();
    command
        .env(name, value)
        .env("npm_config_cache", cache)
        .env("npm_config_update_notifier", "false")
        .env("npm_config_fund", "false")
        .env("npm_config_audit", "false")
        .env("npm_config_progress", "false")
        .env("npm_config_loglevel", "error")
        .env("DO_NOT_TRACK", "1")
        .stdin(Stdio::null());
    command
}

/// The `sha512-<base64>` of a file, as npm's `integrity` writes it.
pub fn sha512_integrity(path: &Path) -> std::io::Result<String> {
    use base64::Engine as _;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = sha2::Sha512::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(format!("sha512-{}", base64::engine::general_purpose::STANDARD.encode(hasher.finalize())))
}

fn said(output: &std::process::Output) -> String {
    let text = format!("{}{}", String::from_utf8_lossy(&output.stderr), String::from_utf8_lossy(&output.stdout));
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(20)..].join("\n")
}

/// An npm package to install: at `version`, for its command `bin`.
struct Package<'a> {
    name: &'a str,
    version: &'a str,
    bin: &'a str,
    /// Its tarball's pinned digest; none for a named version.
    pinned: Option<&'a str>,
    ignore_scripts: bool,
}

/// [`npm_install`] with the machine's npm, or the managed one: where it has
/// none, and where its own does not even start.
fn npm_install_with_any(dir: &Path, staging: &Path, pin: &Pin, package: &Package<'_>) -> anyhow::Result<String> {
    let runtime = node_runtime::ensure(dir, &pin.node)?;
    let why = match npm_install(staging, &runtime, package) {
        Err(why) if !runtime.managed && !runtime.npm_starts() => why,
        done => return done,
    };
    eprintln!("{} does not start: {why:#}", runtime.npm.display());
    let runtime = node_runtime::fetch(dir)?;
    for left in std::fs::read_dir(staging)?.flatten() {
        drop(TmpGuard::new(left.path()));
    }
    npm_install(staging, &runtime, package)
}

/// `package` packed, checked and installed into `<staging>/pkg`: the
/// tarball's SHA-512 must be the pinned one (or, for a named version, what
/// npm says the registry's is), and only that file is installed. Gives its
/// digest.
fn npm_install(staging: &Path, npm: &Runtime, asked: &Package<'_>) -> anyhow::Result<String> {
    let Package { name: package, version, bin, pinned, ignore_scripts } = *asked;
    let (pack, cache, prefix) = (staging.join("pack"), staging.join("npm-cache"), staging.join("pkg"));
    std::fs::create_dir_all(&pack)?;
    std::fs::create_dir_all(&prefix)?;
    let spec = format!("{package}@{version}");
    // Where `pack` runs, so with the same `.npmrc`s; `install` keeps to it.
    let mut probe = npm_command(npm, &cache, CutoffOverride::Before);
    probe.current_dir(&pack);
    let cutoff = CutoffOverride::taken_by(probe, node_runtime::PROBE_WAIT);
    let mut pack_command = npm_command(npm, &cache, cutoff);
    pack_command.current_dir(&pack).args(["pack", "--json", "--ignore-scripts", &spec]);
    let output = output_locked(&mut pack_command).map_err(|err| anyhow::anyhow!("could not run {}: {err}", npm.npm.display()))?;
    anyhow::ensure!(output.status.success(), "npm pack {spec} failed:\n{}", said(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json = stdout.find('[').map(|at| &stdout[at..]).unwrap_or(&stdout);
    let packed: serde_json::Value = serde_json::from_str(json).map_err(|err| anyhow::anyhow!("npm pack {spec} said no JSON ({err}):\n{}", said(&output)))?;
    let packed = &packed[0];
    anyhow::ensure!(packed["name"].as_str().is_none_or(|name| name == package), "npm pack {spec} packed {}", packed["name"]);
    let tgz = match packed["filename"].as_str().map(|name| pack.join(name)).filter(|path| path.is_file()) {
        Some(path) => path,
        None => {
            let found: Vec<PathBuf> = std::fs::read_dir(&pack)?.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "tgz")).collect();
            anyhow::ensure!(found.len() == 1, "npm pack {spec} left {} tarballs", found.len());
            found.into_iter().next().unwrap_or_default()
        }
    };
    let digest = sha512_integrity(&tgz)?;
    match pinned {
        Some(pinned) => anyhow::ensure!(digest == pinned, "{spec}: its tarball is {digest}, not the pinned {pinned}"),
        None => {
            let reported = packed["integrity"].as_str().ok_or_else(|| anyhow::anyhow!("npm pack {spec} reported no integrity"))?;
            anyhow::ensure!(reported.starts_with("sha512-") && reported == digest, "{spec}: its tarball is {digest}, not the {reported} npm reported");
        }
    }
    // A project of its own, so npm never looks above it for one.
    std::fs::write(prefix.join("package.json"), "{\"private\":true}\n")?;
    let mut install = npm_command(npm, &cache, cutoff);
    install.current_dir(staging).arg("install").arg("--prefix").arg(&prefix).args(["--no-save", "--no-package-lock", "--loglevel=error"]);
    // Whatever the person's own npm settings say: a harness's platform
    // binary is an optional dependency, put in place by its install script.
    install.args(["--include=optional", if ignore_scripts { "--ignore-scripts" } else { "--ignore-scripts=false" }]);
    install.arg(&tgz);
    let output = output_locked(&mut install).map_err(|err| anyhow::anyhow!("could not run {}: {err}", npm.npm.display()))?;
    anyhow::ensure!(output.status.success(), "npm install {spec} failed:\n{}", said(&output));
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(prefix.join("node_modules").join(package).join("package.json"))?)?;
    anyhow::ensure!(manifest["version"].as_str() == Some(version), "{spec}: installed {}, not {version}", manifest["version"]);
    // On Windows npm's `.bin` holds batch files: the package's own file.
    let entry = if cfg!(windows) { package_bin(&prefix.join("node_modules"), package, bin) } else { Some(prefix.join("node_modules").join(".bin").join(bin)) };
    anyhow::ensure!(entry.as_deref().is_some_and(crate::setup::runnable), "{spec}: its command {bin} was not installed");
    let _ = std::fs::remove_dir_all(&pack);
    let _ = make_writable(&cache);
    let _ = std::fs::remove_dir_all(&cache);
    Ok(digest)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::test_files::ends;

    #[test]
    fn every_managed_harness_is_pinned_once_from_the_pins_file() {
        let all = pins();
        assert_eq!(all.iter().map(|pin| pin.harness.as_str()).collect::<Vec<_>>(), MANAGED);
        let raw: serde_json::Value = serde_json::from_str(HARNESS_PINS_JSON).unwrap();
        for pin in all {
            assert_eq!(raw["harnesses"][&pin.harness]["version"].as_str(), Some(pin.version.as_str()), "{}", pin.harness);
            assert!(pin.digest().is_some() || platform().is_none(), "{}", pin.harness);
        }
        let pi = pin("pi").unwrap();
        assert!(matches!(&pi.source, Source::Npm { ignore_scripts: true, package, .. } if package == "@earendil-works/pi-coding-agent"));
        assert_eq!(pi.entry(), Path::new("pkg/node_modules/.bin/pi"));
        let claude = pin("claude").unwrap();
        assert_eq!((claude.harness.as_str(), claude.bin.as_str()), ("claude-code", "claude"));
        let muse = pin("muse").unwrap();
        assert_eq!(muse.entry(), Path::new("muse"));
        if let (Some(platform), Source::Binary { platforms }) = (platform(), &muse.source) {
            assert_eq!(muse.digest(), Some(format!("sha256:{}", platforms[platform].1)));
        }
        assert!(pin("antigravity").is_none() && pin("cursor").is_none() && pin("nope").is_none());
    }

    #[test]
    fn a_staging_entrys_process_is_the_number_before_its_uuid() {
        let uuid = uuid::Uuid::new_v4().simple().to_string();
        for (name, pid) in [
            (format!(".tmp-codex-0.200.0-4321-{uuid}"), Some(4321)),
            (format!(".tmp-codex-security-1.0.0-beta-2-4321-{uuid}"), Some(4321)),
            (format!(".tmp-verify-home-4321-{uuid}"), Some(4321)),
            (format!(".tmp-claude-4321-{uuid}"), Some(4321)),
            (format!(".verify-4321-{uuid}-claude"), Some(4321)),
            (format!(".verify-4321-{uuid}-codex-security.cmd"), Some(4321)),
            (format!(".tmp-codex-{uuid}"), None),
            (format!(".tmp-codex-0-{uuid}"), None),
            (format!(".tmp-codex-99999999999-{uuid}"), None),
            (".tmp-codex-4321".to_owned(), None),
            (".tmp-".to_owned(), None),
        ] {
            assert_eq!(tmp_pid(&name), pid, "{name}");
        }
    }

    /// What a killed install left goes, read-only folders and all; what a
    /// process still there is making stays, as does anything that is no
    /// staging entry, and one whose process cannot be told until it is old.
    #[cfg(unix)]
    #[test]
    fn what_a_killed_install_left_is_swept_and_a_running_ones_is_not() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-sweep-{}", uuid::Uuid::new_v4().simple()));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        // Past any system's highest: no such process.
        let gone = 2_000_000_000;
        // One that ended and is not reaped yet: a zombie, as good as gone.
        let mut zombie = Command::new("true").spawn().unwrap();
        assert!(ends(zombie.id() as i32));
        let here = std::process::id();
        let uuid = || uuid::Uuid::new_v4().simple().to_string();
        let staged = |pid: u32| {
            let made = [dir.join(format!(".tmp-codex-0.200.0-{pid}-{}", uuid())), dir.join(format!(".tmp-verify-home-{pid}-{}", uuid())), bin.join(format!(".tmp-codex-{pid}-{}", uuid())), bin.join(format!(".verify-{pid}-{}-codex", uuid()))];
            for folder in &made[..2] {
                let deep = folder.join("pkg/node_modules");
                std::fs::create_dir_all(&deep).unwrap();
                std::fs::write(deep.join("file"), "x").unwrap();
                std::fs::set_permissions(deep.join("file"), std::fs::Permissions::from_mode(0o444)).unwrap();
                std::fs::set_permissions(&deep, std::fs::Permissions::from_mode(0o555)).unwrap();
            }
            for file in &made[2..] {
                std::fs::write(file, "#!/bin/sh\n").unwrap();
            }
            made
        };
        let (dead, running) = (staged(gone), staged(here));
        let unreaped = staged(zombie.id());
        let (young, old) = (dir.join(".tmp-codex"), dir.join(".tmp-older"));
        for file in [&young, &old] {
            std::fs::write(file, "").unwrap();
        }
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(std::time::SystemTime::now() - STALE_AFTER - Duration::from_secs(60)).unwrap();
        let others = [dir.join("codex/0.200.0"), dir.join("node/.tmp-node-22.0.0-1-x"), bin.join("codex")];
        for other in &others {
            std::fs::create_dir_all(other).unwrap();
        }

        sweep_stale_tmps(&dir);
        for path in dead.iter().chain(&unreaped).chain([&old]) {
            assert!(std::fs::symlink_metadata(path).is_err(), "{} was left", path.display());
        }
        for path in running.iter().chain([&young]).chain(&others) {
            assert!(path.exists(), "{} was taken", path.display());
        }
        zombie.wait().unwrap();
        // No folder there: nothing to do.
        sweep_stale_tmps(&dir.join("missing"));
        drop(TmpGuard::new(dir));
    }

    #[test]
    fn versions_are_compared_as_semver_and_muse_releases_by_number() {
        assert!(!version_meets_floor("2.1.339 (Claude Code)", "2.1.351"));
        assert!(version_meets_floor("2.1.351 (Claude Code)", "2.1.351"));
        assert!(version_meets_floor("2.2.0 (Claude Code)", "2.1.351"));
        assert!(!version_meets_floor("codex-cli 0.174.0", "0.178.0"));
        assert!(version_meets_floor("codex-cli 0.178.0", "0.178.0"));
        assert!(!version_meets_floor("1.8.0", "1.10.0"));
        assert!(version_meets_floor("1.10.0", "1.10.0"));
        assert!(!version_meets_floor("muse 1.5.0-R9999.1", "1.5.0-R11039.1"), "by number, not by letter");
        // What Muse really says.
        assert!(!version_meets_floor("Muse Code 1.5.0 (1.5.0-R9999.1)", "1.5.0-R11039.1"));
        assert!(version_meets_floor("Muse Code 1.5.0 (1.5.0-R11039.1)", "1.5.0-R11039.1"));
        assert!(version_meets_floor("Muse Code 1.5.0 (1.5.0-R12000.1)", "1.5.0-R11039.1"));
        assert!(!version_meets_floor("Muse Code 1.4.9 (1.4.9-R99999.1)", "1.5.0-R11039.1"));
        assert!(version_meets_floor("muse 1.5.0-R11039.1", "1.5.0-R11039.1"));
        assert!(version_meets_floor("muse 1.5.0-R11040.0", "1.5.0-R11039.1"));
        assert!(version_meets_floor("muse 1.5.1-R1.0", "1.5.0-R11039.1"));
        assert!(version_meets_floor("a test stand-in", "2.1.351"), "unreadable: fresh");
        assert!(version_meets_floor("", "2.1.351"));
        assert!(version_meets_floor("v2.6.0", "2.6.0"));
    }

    #[test]
    fn a_version_said_is_the_wanted_one_only_whole() {
        assert!(says_version("codex-cli 0.20.1", "0.20.1") && says_version("v0.20.1", "v0.20.1"));
        assert!(!says_version("codex-cli 0.20.10", "0.20.1") && !says_version("codex-cli 10.20.1", "0.20.1") && !says_version("codex-cli 0.20.1-alpha.1", "0.20.1"));
        assert!(says_version("Muse Code 1.5.0 (1.5.0-R11039.1)", "1.5.0-R11039.1") && !says_version("Muse Code 1.5.0 (1.5.0-R11039.1)", "1.5.0-R11039"));
        assert!(!says_version("codex-cli 0.20.1", "0.20") && !says_version("codex-cli", "0.20.1") && !says_version("codex-cli 0.20.1", ""));
    }

    #[test]
    fn the_version_a_harness_says_is_read_alone() {
        assert_eq!(version_said("2.1.351 (Claude Code)").as_deref(), Some("2.1.351"));
        assert_eq!(version_said("codex-cli 0.178.0").as_deref(), Some("0.178.0"));
        assert_eq!(version_said("Muse Code 1.5.0 (1.5.0-R11039.1)").as_deref(), Some("1.5.0-R11039.1"));
        assert_eq!(version_said("v2.6.0").as_deref(), Some("2.6.0"));
        assert_eq!(version_said("a test stand-in"), None);
    }

    #[test]
    fn a_named_version_is_checked_before_anything_is_fetched() {
        assert_eq!(checked_version("1.2.3").unwrap(), "1.2.3");
        assert_eq!(checked_version("v2.0.0-beta.1").unwrap(), "2.0.0-beta.1");
        for bad in ["", "-1", "1..2", "1/2", "1 2", "1;rm", "$(x)", "1.0'"] {
            assert!(checked_version(bad).is_err(), "{bad:?}");
        }
        assert!(version_policy("opencode", "1.2.0").is_err());
        assert!(version_policy("opencode", "0.9.0").is_err());
        assert!(version_policy("opencode", "0.0.0-beta-1").is_ok());
        for refused in ["2.0.22", "2.1.0", "2.2.9", "2.3.0"] {
            assert!(version_policy("opencode", refused).unwrap_err().to_string().contains(refused), "{refused}");
        }
        for taken in ["2.3.1", "2.7.0", "2.10.0", "3.0.0", "beta"] {
            assert!(version_policy("opencode", taken).is_ok(), "{taken}");
        }
        // As its shipped settings say: what installs, its runs take.
        let shipped: serde_json::Value = serde_json::from_str(include_str!("../../../harnesses/opencode.json")).unwrap();
        assert_eq!(shipped["setup"]["unsupported"]["versions"], serde_json::json!(OPENCODE_UNSUPPORTED.0));
        assert_eq!(shipped["setup"]["unsupported"]["except"], serde_json::json!(OPENCODE_UNSUPPORTED.1));
        assert!(version_policy("pi", "0.9.0").is_err());
        assert!(version_policy("pi", "1.11.0").is_ok());
        assert!(version_policy("codex", "0.1.0").is_ok());
    }

    #[test]
    fn builds_for_guests_are_of_the_pinned_versions_and_keep_what_is_named() {
        for arch in ["x86_64", "aarch64"] {
            let pins = parse_guest_pins(HARNESS_PINS_JSON, arch).unwrap();
            let programs: Vec<_> = pins.iter().map(|pin| (pin.harness.as_str(), pin.program.as_str())).collect();
            let wanted = [
                ("antigravity", "agy_acp_server"),
                ("antigravity", "antigravity"),
                ("claude-code", "claude"),
                ("codex", "codex"),
                ("codex-security", "codex-security"),
                ("cursor", "cursor-sdk"),
                ("devin", "devin"),
                ("fx", "fx"),
                ("grok", "grok"),
                ("hermes", "hermes"),
                ("muse", "muse"),
                ("opencode", "opencode"),
                ("pi", "pi"),
            ];
            assert_eq!(programs, wanted, "{arch}");
            for pin in &pins {
                if let Some(own) = super::pin(&pin.harness) {
                    assert_eq!(pin.version, own.version, "{arch}");
                }
                assert!(pin.write.contains_key(&format!("bin/{}", pin.program)) || pin.archives.iter().any(|archive| archive.take.values().any(|to| *to == format!("bin/{}", pin.program) || to.is_empty())), "{arch}: {} is put nowhere", pin.program);
            }
            let of = |program: &str| pins.iter().find(|pin| pin.program == program).unwrap();
            let (claude, codex) = (&of("claude").archives[0], &of("codex").archives[0]);
            let claude_version = &of("claude").version;
            assert_eq!(claude.place("package/claude").as_deref(), Some("bin/claude"));
            assert_eq!(claude.place("package/claude2"), None);
            assert_eq!(claude.place("package/package.json"), None);
            let vendor = format!("package/vendor/{arch}-unknown-linux-musl");
            assert_eq!(codex.place(&format!("{vendor}/bin/codex")).as_deref(), Some("bin/codex"));
            assert_eq!(codex.place(&format!("{vendor}/codex-resources/bwrap")).as_deref(), Some("codex-resources/bwrap"));
            assert_eq!(codex.place(&format!("{vendor}/codex-resources/voice/bin/codex-voice-host")), None);
            // What is left out keeps its licences here.
            for kept in ["NOTICE.md", "licenses/LGPL-2.1.txt"] {
                assert_eq!(codex.place(&format!("{vendor}/codex-resources/voice/{kept}")), Some(format!("codex-resources/voice/{kept}")));
            }
            // A harness repinned alone says so.
            let repinned = HARNESS_PINS_JSON.replace(&format!("\"version\": \"{claude_version}\""), "\"version\": \"9.9.9\"");
            assert!(parse_guest_pins(&repinned, arch).unwrap_err().to_string().contains("is not its pinned version"));
            assert!(parse_pins(&repinned).is_ok());
        }
        // Another processor's build is never this one's.
        let of = |arch: &str| parse_guest_pins(HARNESS_PINS_JSON, arch).unwrap();
        for (x86, arm) in of("x86_64").iter().zip(&of("aarch64")) {
            // (Pi is one program for both: it holds nothing built for either.)
            let one_for_both = x86.harness == "pi";
            assert!((x86.archives == arm.archives) == one_for_both && (x86.tree_sha256 == arm.tree_sha256) == one_for_both, "{}", x86.program);
        }
        assert!(of("riscv64").is_empty());
        assert_eq!(guest_pins(), of(std::env::consts::ARCH));
    }

    #[test]
    fn the_harnesses_folder_and_path() {
        let data = Path::new("/data");
        assert_eq!(harnesses_dir_with(data, |_| None), PathBuf::from("/data/engine/harnesses"));
        assert_eq!(harnesses_dir_with(data, |name| (name == HARNESSES_DIR_VAR).then(|| "/h".to_owned())), PathBuf::from("/h"));
        let path = path_with_first(Path::new("/h/bin"), Some(std::ffi::OsStr::new("/usr/bin:/h/bin:/bin")));
        assert_eq!(path, std::ffi::OsString::from("/h/bin:/usr/bin:/bin"));
        assert_eq!(path_with_first(Path::new("/h/bin"), None), std::ffi::OsString::from("/h/bin"));
        assert_eq!(override_var("claude"), Some("CLAUDE_CODE_EXECUTABLE"));
        assert_eq!(override_var("antigravity"), None);
    }

    #[test]
    fn a_wrapper_names_what_it_runs_and_never_changes_path() {
        let pi = pin("pi").unwrap();
        let node = (PathBuf::from("/opt/it's/bin/node"), vec!["--no-warnings".to_owned()]);
        let text = wrapper_text(pi, Path::new("/d/pi/1.10.0/pkg/node_modules/.bin/pi"), "1.10.0", "sha512-abcdefghijklmnopqrstuvwxyz0123", Some(&node));
        assert_eq!(
            text,
            "#!/bin/sh\n# pill-harness: pi 1.10.0 sha512-abcdefghijklmnopq\n# pill-harness-target: /d/pi/1.10.0/pkg/node_modules/.bin/pi\n# pill-harness-node: /opt/it's/bin/node\n# pill-harness-node-arg: --no-warnings\nexec '/opt/it'\\''s/bin/node' '--no-warnings' '/d/pi/1.10.0/pkg/node_modules/.bin/pi' \"$@\"\n"
        );
        let muse = pin("muse").unwrap();
        let text = wrapper_text(muse, Path::new("/d/muse/1/muse"), "1", "sha256:0\n$(id)0", None);
        assert_eq!(text.lines().count(), 4, "a digest never adds a line: {text}");
        assert!(text.contains("# pill-harness: muse 1 sha256:0id0\n") && text.ends_with("exec '/d/muse/1/muse' \"$@\"\n"), "{text}");
        assert!(!text.contains("PATH"), "{text}");
    }

    /// The harness crate reads every managed wrapper this writes back to the
    /// file it runs, under the one variable both name, and its version off the
    /// line it looks for: written otherwise, it would run the harness to ask.
    #[test]
    fn the_harness_crate_reads_every_managed_wrapper_back() {
        assert_eq!(MANAGED_HARNESS_BIN_VAR, "PILL_MANAGED_HARNESS_BIN");
        let node = (PathBuf::from("/opt/node/bin/node"), vec!["--no-warnings".to_owned()]);
        let says_version = |text: &str, pin: &Pin| {
            let version = semver::Version::parse(&pin.version).unwrap_or_else(|err| panic!("{} {}: {err}", pin.harness, pin.version));
            assert_eq!(zeron_harness::managed_version_in(text, Some(&pin.harness)), Some(version), "{text}");
        };
        for pin in pins() {
            let target = Path::new("/d").join(&pin.harness).join(&pin.version).join(pin.entry());
            for node in [None, Some(&node)] {
                let text = wrapper_text(pin, &target, &pin.version, "sha512-abc", node);
                let read = zeron_harness::managed_wrapper_in(&text).unwrap_or_else(|| panic!("{text}"));
                assert_eq!((read.target, read.node.as_ref()), (target.clone(), node), "{text}");
                says_version(&text, pin);
            }
        }
        // The same of a Windows wrapper.
        let codex = pin("codex").unwrap();
        let args = ["--no-warnings".to_owned()];
        let text = windows_wrapper_text(codex, r"C:\d", r"C:\d\codex\1\codex.js", &codex.version, "sha512-abc", Some((r"C:\n\node.exe", &args)));
        says_version(&text, codex);
        let read = zeron_harness::managed_wrapper_in(&text).unwrap_or_else(|| panic!("{text}"));
        assert_eq!((read.target, read.node), (PathBuf::from(r"C:\d\codex\1\codex.js"), Some((PathBuf::from(r"C:\n\node.exe"), args.to_vec()))), "{text}");
    }

    /// A Windows wrapper starts `node.exe` on the package's own file, each
    /// path quoted; one under the harnesses folder is said from the
    /// wrapper's own, so a person's name is never read in the console's
    /// code page.
    #[test]
    fn a_windows_wrapper_runs_the_packages_own_file() {
        let codex = pin("codex").unwrap();
        let dir = r"C:\Users\Zoë 100%\pill\harnesses";
        let target = format!(r"{dir}\codex\1.0.0\pkg\node_modules\@openai\codex\bin\codex.js");
        let managed = format!(r"{dir}\_node\22.24.0\node.exe");
        let text = windows_wrapper_text(codex, dir, &target, "1.0.0", "sha512-abc", Some((&managed, &[])));
        assert_eq!(
            text,
            format!(
                "@echo off\r\nREM pill-harness: codex 1.0.0 sha512-abc\r\nREM pill-harness-target: {target}\r\nREM pill-harness-node: {managed}\r\n\"%~dp0..\\_node\\22.24.0\\node.exe\" \"%~dp0..\\codex\\1.0.0\\pkg\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n"
            )
        );
        // The person's own Node.js, elsewhere: its path as it is, `%`
        // doubled, read as UTF-8 only where it is not ASCII.
        let text = windows_wrapper_text(codex, dir, &target, "1.0.0", "sha512-abc", Some((r"C:\Program Files\nodejs\node.exe", &[])));
        assert!(text.contains("\r\n\"C:\\Program Files\\nodejs\\node.exe\" \"%~dp0..") && !text.contains("chcp"), "{text}");
        let text = windows_wrapper_text(codex, dir, &target, "1.0.0", "sha512-abc", Some((r"C:\Users\Zoë 100%\nvm\node.exe", &[])));
        assert!(text.contains("\r\nchcp 65001 >nul\r\n\"C:\\Users\\Zoë 100%%\\nvm\\node.exe\" "), "{text}");
        // A native binary: run directly.
        let claude = pin("claude-code").unwrap();
        let text = windows_wrapper_text(claude, dir, &format!(r"{dir}\claude-code\2\claude.exe"), "2", "sha512-abc", None);
        assert!(text.ends_with("\r\n\"%~dp0..\\claude-code\\2\\claude.exe\" %*\r\n") && !text.contains("node"), "{text}");
    }

    /// The file a package runs is read from its own `package.json`, one path
    /// or one for each command, and never leaves the package.
    #[test]
    fn a_packages_command_is_its_own_file() {
        let modules = scratch_dir();
        let package = modules.join("@scope").join("cli");
        std::fs::create_dir_all(package.join("bin")).unwrap();
        std::fs::write(package.join("bin").join("cli.js"), "").unwrap();
        std::fs::write(modules.join("outside.js"), "").unwrap();
        let says = |bin: serde_json::Value| std::fs::write(package.join("package.json"), serde_json::json!({ "bin": bin }).to_string()).unwrap();
        let file = package.join("bin").join("cli.js");
        says(serde_json::json!("./bin/cli.js"));
        assert_eq!(package_bin(&modules, "@scope/cli", "cli"), Some(file.clone()));
        says(serde_json::json!({ "other": "bin/other.js", "cli": "bin/cli.js" }));
        assert_eq!(package_bin(&modules, "@scope/cli", "cli"), Some(file));
        assert_eq!(package_bin(&modules, "@scope/cli", "other"), None, "named and not there");
        assert_eq!(package_bin(&modules, "@scope/cli", "third"), None);
        says(serde_json::json!("../../outside.js"));
        assert_eq!(package_bin(&modules, "@scope/cli", "cli"), None, "never out of the package");
        assert_eq!(package_bin(&modules, "@scope/none", "cli"), None);
    }

    #[test]
    fn a_node_script_is_told_by_its_shebang_or_its_name() {
        let dir = scratch_dir();
        let script = |name: &str, body: &str| {
            std::fs::write(dir.join(name), body).unwrap();
            node_script(&dir.join(name))
        };
        assert_eq!(script("codex", "#!/usr/bin/env node\nx"), Some(vec![]));
        assert_eq!(script("cli.mjs", "import x from 'x'\n"), Some(vec![]), "no shebang: JavaScript all the same");
        assert_eq!(script("tool.js", "#!/usr/bin/env bun\n"), None, "another program's");
        assert_eq!(script("claude.exe", "MZ"), None);
        assert_eq!(script("run", "#!/bin/sh\n"), None);
    }

    /// Every npm harness says which Node.js it takes, and the pinned one is
    /// taken by all; a harness whose maker has no build for a system says so
    /// in words, never a platform's code.
    #[test]
    fn every_npm_harness_takes_the_pinned_node() {
        let node = semver::Version::parse(&node_runtime::node_pin().version).unwrap();
        for pin in pins() {
            assert!(pin.node.takes(&node), "{}", pin.harness);
            assert_eq!(pin.is_npm(), pin.node != Wants::default(), "{}", pin.harness);
        }
        let takes = |harness: &str, version: &str| pin(harness).unwrap().node.takes(&semver::Version::parse(version).unwrap());
        assert!(!takes("pi", "20.19.0") && !takes("pi", "22.13.0") && takes("pi", "24.1.0"));
        assert!(!takes("codex-security", "23.0.0") && takes("codex-security", "26.1.0") && takes("codex", "18.0.0"));
        let muse = no_build_here("muse");
        if cfg!(windows) {
            assert!(muse.as_deref().is_some_and(|why| why.contains("Muse has no build for Windows")), "{muse:?}");
        } else {
            assert_eq!(muse, None);
        }
        assert!(no_build_for("muse", Some("win32-x86_64")).is_some_and(|why| why.contains("Muse has no build for")));
        assert!(no_build_for("muse", None).is_some(), "a platform Pill has no name for");
        assert_eq!((no_build_for("muse", Some("darwin-aarch64")), no_build_for("codex", Some("win32-x86_64"))), (None, None));
        assert_eq!(no_build_here("codex"), None);
        assert_eq!(no_build_here("cursor"), None, "not one Pill installs");
    }

    #[test]
    fn a_node_shebang_is_read_with_its_arguments() {
        assert_eq!(node_shebang("#!/usr/bin/env node"), Some(vec![]));
        assert_eq!(node_shebang("#!/usr/bin/env -S node --no-warnings"), Some(vec!["--no-warnings".to_owned()]));
        assert_eq!(node_shebang("#!/opt/node/24/bin/node"), Some(vec![]));
        assert_eq!(node_shebang("#! /usr/bin/env node"), Some(vec![]));
        assert_eq!(node_shebang("#!/bin/sh"), None);
        assert_eq!(node_shebang("#!/usr/bin/env python3"), None);
        assert_eq!(node_shebang("\u{7f}ELF"), None);
    }

    /// A Node script's wrapper runs with a bare `PATH` that has no `node`.
    #[cfg(unix)]
    #[test]
    fn a_node_scripts_wrapper_runs_without_node_on_path() {
        let dir = std::env::temp_dir().join(format!("pill-wrap-{}", uuid::Uuid::new_v4()));
        let pi = pin("pi").unwrap();
        if node_runtime::find_node(&dir, &pi.node).is_none() {
            return;
        }
        let entry = dir.join("pi/9.9.9").join(pi.entry());
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "#!/usr/bin/env node\nconsole.log('pi ' + process.argv.slice(2).join(' '))\n").unwrap();
        set_mode(&entry, 0o755).unwrap();
        let wrapper = write_wrapper(&dir, pi, "9.9.9", "sha512-x").unwrap();
        let text = std::fs::read_to_string(&wrapper).unwrap();
        assert!(!text.contains("PATH"), "{text}");
        let out = spawn_written(Command::new(&wrapper).arg("--version").env_clear().env("PATH", "/usr/bin:/bin").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())).and_then(std::process::Child::wait_with_output).unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "pi --version");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A new install whose `--version` fails is taken out again, and the
    /// command that was there stays.
    #[cfg(unix)]
    #[test]
    fn an_install_that_does_not_run_is_rolled_back() {
        let dir = std::env::temp_dir().join(format!("pill-verify-{}", uuid::Uuid::new_v4()));
        let muse = pin("muse").unwrap();
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("bin/muse"), "#!/bin/sh\necho the old one\n").unwrap();
        let folder = dir.join("muse/2");
        std::fs::create_dir_all(&folder).unwrap();
        crate::test_files::write_executable(&folder.join("muse"), "#!/bin/sh\necho broken >&2\nexit 3\n");
        let err = verify_and_put(&dir, muse, "2", "sha256:00", &folder).unwrap_err();
        assert!(format!("{err:#}").contains("does not run") && format!("{err:#}").contains("broken"), "{err:#}");
        assert!(!folder.exists(), "taken out again");
        assert_eq!(std::fs::read_to_string(dir.join("bin/muse")).unwrap(), "#!/bin/sh\necho the old one\n");
        assert!(std::fs::read_dir(dir.join("bin")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".verify-")));
        // One that answers takes its place.
        std::fs::create_dir_all(&folder).unwrap();
        crate::test_files::write_executable(&folder.join("muse"), "#!/bin/sh\necho muse 2\n");
        let put = verify_and_put(&dir, muse, "2", "sha256:00", &folder).unwrap();
        assert!(std::fs::read_to_string(put).unwrap().contains("# pill-harness: muse 2"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An install of `version` in `dir` as [`install`] leaves it, its harness
    /// the script `body`, unrecorded.
    #[cfg(unix)]
    fn put_install(dir: &Path, pin: &Pin, version: &str, body: &str) -> PathBuf {
        let folder = dir.join(&pin.harness).join(version);
        let target = pin.target_in(&folder);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        crate::test_files::write_executable(&target, body);
        std::fs::write(folder.join(INSTALL_MARKER), "sha512-abc\n").unwrap();
        folder
    }

    /// A harness installed in `dir` and recorded, as [`install`] leaves one:
    /// its command, which fails if anything runs it.
    #[cfg(unix)]
    pub(crate) fn put_recorded(dir: &Path, harness: &str, version: &str) -> PathBuf {
        let pin = pin(harness).unwrap();
        let folder = put_install(dir, pin, version, "#!/bin/sh\nexit 9\n");
        let command = write_wrapper(dir, pin, version, "sha512-abc").unwrap();
        record(dir, pin, version, &folder).unwrap();
        command
    }

    /// What is installed is read off `.versions.json` with nothing run, for
    /// as long as the harness's file and its command are as recorded.
    #[cfg(unix)]
    #[test]
    fn an_installs_version_is_read_off_its_record_until_its_file_changes() {
        let dir = scratch_dir();
        let (opencode, codex) = (pin("opencode").unwrap(), pin("codex").unwrap());
        let body = "#!/bin/sh\necho never run >&2\nexit 9\n";
        for (pin, version) in [(opencode, "9.1.0"), (codex, "9.2.0")] {
            let folder = put_install(&dir, pin, version, body);
            write_wrapper(&dir, pin, version, "sha512-abc").unwrap();
            assert_eq!(recorded_version(&dir, pin), None, "nothing recorded yet");
            record(&dir, pin, version, &folder).unwrap();
        }
        let said: BTreeMap<String, Recorded> = serde_json::from_slice(&std::fs::read(dir.join(VERSIONS_FILE)).unwrap()).unwrap();
        assert_eq!(said.keys().collect::<Vec<_>>(), ["codex", "opencode"], "the first one's entry is kept");
        let target = opencode.target_in(&dir.join("opencode/9.1.0"));
        let (size, mtime_secs) = stat_of(&target).unwrap();
        assert_eq!(said["opencode"], Recorded { version: "9.1.0".into(), path: "opencode/9.1.0/pkg/node_modules/.bin/opencode".into(), size, mtime_secs });
        assert!(std::fs::read_dir(&*dir).unwrap().flatten().all(|entry| !entry.file_name().to_string_lossy().starts_with(".tmp-")), "nothing left aside");

        let command = dir.join("bin/opencode");
        assert_eq!(recorded_command("opencode", &command), Some(("9.1.0".to_owned(), dir.to_path_buf())));
        // A command linked to it from elsewhere leads to it; one of the same
        // name that is no link does not.
        let elsewhere = dir.join("elsewhere/bin");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&command, elsewhere.join("opencode")).unwrap();
        assert_eq!(recorded_command("opencode", &elsewhere.join("opencode")).unwrap().0, "9.1.0");
        crate::test_files::write_executable(&elsewhere.join("codex"), body);
        assert_eq!(recorded_command("codex", &elsewhere.join("codex")), None);

        let touch = |secs: u64| std::fs::File::options().append(true).open(&target).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
        touch(mtime_secs + 7);
        assert_eq!(recorded_version(&dir, opencode), None, "written again since");
        touch(0);
        assert_eq!(recorded_version(&dir, opencode).as_deref(), Some("9.1.0"), "an image's files all have the time 0");
        crate::test_files::write_executable(&target, format!("{body}# longer\n"));
        touch(mtime_secs);
        assert_eq!(recorded_version(&dir, opencode), None, "another size");
        assert_eq!(recorded_version(&dir, codex).as_deref(), Some("9.2.0"), "the other's stands");
        // Its command was pointed at another version, and the record not yet.
        put_install(&dir, codex, "9.3.0", body);
        write_wrapper(&dir, codex, "9.3.0", "sha512-abc").unwrap();
        assert_eq!(recorded_version(&dir, codex), None);
        // A file cut short says nothing, and the next install writes it anew.
        std::fs::write(dir.join(VERSIONS_FILE), "{\"codex\":").unwrap();
        assert_eq!(recorded_version(&dir, codex), None);
        record(&dir, codex, "9.3.0", &dir.join("codex/9.3.0")).unwrap();
        assert_eq!(recorded_version(&dir, codex).as_deref(), Some("9.3.0"));
    }

    /// Harnesses are installed side by side: no entry is lost to another's.
    #[cfg(unix)]
    #[test]
    fn records_written_at_once_are_all_kept() {
        let dir = scratch_dir();
        std::thread::scope(|scope| {
            for harness in MANAGED {
                let dir = &*dir;
                scope.spawn(move || {
                    let pin = pin(harness).unwrap();
                    record(dir, pin, "9.0.0", &put_install(dir, pin, "9.0.0", "#!/bin/sh\n")).unwrap();
                });
            }
        });
        let mut all: Vec<&str> = MANAGED.to_vec();
        all.sort_unstable();
        assert_eq!(read_versions(&dir).keys().collect::<Vec<_>>(), all);
    }

    /// Pi's check has Node.js keep its compiled code in the harnesses
    /// folder, with no module of the installer's own loaded into it; what an
    /// older version left goes, once this one ran: one that does not run
    /// leaves it whole. No other harness's check is told of it.
    #[cfg(unix)]
    #[test]
    fn a_pi_install_keeps_its_compiled_code_and_no_other_does() {
        let dir = scratch_dir();
        let says = "#!/bin/sh\n[ -z \"$NODE_COMPILE_CACHE\" ] || { mkdir -p \"$NODE_COMPILE_CACHE\" && echo \"${NODE_OPTIONS-unset}\" >> \"$NODE_COMPILE_CACHE/ran\"; }\necho 9.0.0\n";
        let cache = dir.join(COMPILE_CACHE_DIR);
        let codex = pin("codex").unwrap();
        let folder = put_install(&dir, codex, "9.0.0", says);
        if std::env::var_os(COMPILE_CACHE_VAR).is_none() {
            verify_and_put(&dir, codex, "9.0.0", "sha512-abc", &folder).unwrap();
            assert!(!cache.exists());
        }
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("an-older-versions"), "").unwrap();
        let pi = pin("pi").unwrap();
        let held = || {
            let mut held: Vec<String> = std::fs::read_dir(&*dir).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.contains(COMPILE_CACHE_DIR)).collect();
            held.sort_unstable();
            held
        };
        let broken = put_install(&dir, pi, "8.0.0", &format!("{says}exit 3\n"));
        verify_and_put(&dir, pi, "8.0.0", "sha512-abc", &broken).unwrap_err();
        assert!(cache.join("an-older-versions").exists() && !cache.join("ran").exists(), "kept for the version still there");
        assert_eq!(held(), [COMPILE_CACHE_DIR], "nothing is left aside");
        let folder = put_install(&dir, pi, "9.0.0", says);
        let command = verify_and_put(&dir, pi, "9.0.0", "sha512-abc", &folder).unwrap();
        assert_eq!(held(), [COMPILE_CACHE_DIR], "nothing is left aside");
        let ran = || std::fs::read_to_string(cache.join("ran")).unwrap_or_default();
        assert_eq!(ran(), "unset\n");
        assert!(!cache.join("an-older-versions").exists());
        // Here already: run once more only where it is not recorded, or its
        // compiled code is gone; what another version left goes then too.
        let older = cache.join("an-older-versions");
        std::fs::write(&older, "").unwrap();
        keep_known(&dir, pi, "9.0.0", &folder, &command);
        assert_eq!((ran().as_str(), recorded_version(&dir, pi).as_deref()), ("unset\n", Some("9.0.0")), "compiled aside, into an empty folder");
        assert!(!older.exists());
        assert_eq!(held(), [COMPILE_CACHE_DIR], "nothing is left aside");
        std::fs::write(&older, "").unwrap();
        keep_known(&dir, pi, "9.0.0", &folder, &command);
        assert!(older.exists(), "recorded, and its code is there: not run");
        std::fs::remove_dir_all(&cache).unwrap();
        keep_known(&dir, pi, "9.0.0", &folder, &command);
        assert_eq!(ran(), "unset\n");
        // One that does not run any more leaves what is there whole.
        std::fs::write(&older, "").unwrap();
        let broken = put_install(&dir, pi, "8.0.0", &format!("{says}exit 3\n"));
        let command = write_wrapper(&dir, pi, "8.0.0", "sha512-abc").unwrap();
        keep_known(&dir, pi, "8.0.0", &broken, &command);
        assert!(older.exists() && ran() == "unset\n");
        assert_eq!(held(), [COMPILE_CACHE_DIR], "nothing is left aside");
    }

    /// What Node.js really keeps, and the record, hold nothing of the
    /// installer's environment.
    #[cfg(unix)]
    #[test]
    fn neither_the_compiled_code_nor_the_record_holds_a_secret() {
        let dir = scratch_dir();
        let pi = pin("pi").unwrap();
        let folder = dir.join("pi/9.0.0");
        let target = pi.target_in(&folder);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        // Node.js keeps the code of modules it loads, not of the first file.
        std::fs::write(target.with_file_name("lib.cjs"), format!("exports.key = () => process.env.PILL_TEST_KEY;\n{}", "exports.pad = a => a + 1;\n".repeat(200))).unwrap();
        crate::test_files::write_executable(&target, "#!/bin/sh\nexport PILL_TEST_KEY=sk-very-secret-0123456789\nexec node -e \"const {key} = require('$(dirname \"$0\")/lib.cjs'); if (!key()) process.exit(4); console.log('9.0.0')\"\n");
        verify_and_put(&dir, pi, "9.0.0", "sha512-abc", &folder).unwrap();
        record(&dir, pi, "9.0.0", &folder).unwrap();
        let mut held = vec![dir.join(VERSIONS_FILE)];
        let mut folders = vec![dir.join(COMPILE_CACHE_DIR)];
        while let Some(at) = folders.pop() {
            for entry in std::fs::read_dir(at).unwrap().flatten() {
                if entry.path().is_dir() { folders.push(entry.path()) } else { held.push(entry.path()) }
            }
        }
        assert!(held.len() > 1, "Node.js kept nothing");
        for file in held {
            let body = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
            assert!(!body.contains("sk-very-secret"), "{}", file.display());
        }
    }

    /// A version check runs in the installer's own home, as a member's or a
    /// sandbox's version-manager shims need (Volta, asdf, mise find theirs
    /// through it; on macOS the Keychain too): a throwaway one only where a
    /// warm base's staging asks for it, and never on macOS.
    #[test]
    fn only_a_warm_base_staging_asks_for_a_throwaway_home() {
        let dir = Path::new("/h");
        let none = |_: &str| None;
        let asked = |name: &str| (name == VERIFY_ISOLATED_HOME_VAR).then(|| "1".to_owned());
        let other = |name: &str| (name == VERIFY_ISOLATED_HOME_VAR).then(|| "0".to_owned());
        assert_eq!(verify_home_in(dir, &none), None);
        assert_eq!(verify_home_in(dir, &other), None);
        let staging = verify_home_in(dir, &asked);
        if cfg!(target_os = "macos") {
            assert_eq!(staging, None, "never on macOS");
        } else {
            assert_eq!(staging.as_deref(), Some(dir));
        }
    }

    /// Unasked, a new install's check sees the installer's `HOME` and XDG
    /// folders as they are: a shim found through them verifies, and a good
    /// install is kept.
    #[cfg(unix)]
    #[test]
    fn a_version_check_keeps_the_installers_home_unasked() {
        if std::env::var_os(VERIFY_ISOLATED_HOME_VAR).is_some() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pill-verify-own-home-{}", uuid::Uuid::new_v4()));
        let muse = pin("muse").unwrap();
        let folder = dir.join("muse/3");
        std::fs::create_dir_all(&folder).unwrap();
        let seen = dir.join("seen");
        // A version-manager shim: it runs only where its home is the one it
        // was installed under.
        let home = std::env::var("HOME").unwrap_or_default();
        crate::test_files::write_executable(
            &folder.join("muse"),
            format!("#!/bin/sh\nprintf '%s\\n' \"$HOME\" \"${{XDG_DATA_HOME:-unset}}\" > '{}'\n[ \"$HOME\" = '{home}' ] || {{ echo 'shim: no home' >&2; exit 1; }}\necho muse 3\n", seen.display()),
        );
        verify_and_put(&dir, muse, "3", "sha256:00", &folder).unwrap();
        assert!(folder.exists(), "a good install is kept");
        let seen = std::fs::read_to_string(&seen).unwrap();
        let lines: Vec<&str> = seen.lines().collect();
        assert_eq!(lines[0], home, "{seen}");
        assert_eq!(lines[1], std::env::var("XDG_DATA_HOME").unwrap_or_else(|_| "unset".into()), "{seen}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Asked (a warm base's staging), `--version` runs in a throwaway home
    /// inside the harnesses folder (a `.tmp-*` a failed staging sweeps),
    /// removed after.
    #[cfg(unix)]
    #[test]
    fn a_staging_version_check_runs_in_a_throwaway_home() {
        let dir = std::env::temp_dir().join(format!("pill-verify-home-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let seen = dir.join("seen");
        let script = dir.join("harness");
        crate::test_files::write_executable(&script, format!("#!/bin/sh\nprintf '%s\\n' \"$HOME\" \"$XDG_CONFIG_HOME\" \"$XDG_CACHE_HOME\" \"$XDG_DATA_HOME\" \"$XDG_STATE_HOME\" > '{}'\ntouch \"$HOME/.first-run.json\" \"$XDG_CONFIG_HOME/settings.json\"\necho harness 1.0.0\n", seen.display()));
        run_version(&script, Some(&dir), None).unwrap();
        let seen = std::fs::read_to_string(&seen).unwrap();
        let lines: Vec<&str> = seen.lines().collect();
        assert_eq!(lines.len(), 5, "{seen}");
        let home = Path::new(lines[0]);
        assert_eq!(home.parent(), Some(dir.as_path()), "{seen}");
        assert!(home.file_name().unwrap().to_string_lossy().starts_with(".tmp-verify-home-"), "{seen}");
        assert_ne!(Some(home.as_os_str()), std::env::var_os("HOME").as_deref(), "never the installer's home");
        for (at, (_, under)) in lines[1..].iter().zip(VERIFY_XDG) {
            assert_eq!(Path::new(at), home.join(under), "{seen}");
        }
        assert!(!home.exists(), "the throwaway home is removed after");
        // A folder it cannot make a home in: the check runs in its own home
        // and is never failed for it.
        let plain = dir.join("plain");
        crate::test_files::write_executable(&plain, "#!/bin/sh\necho harness 1.0.0\n");
        run_version(&plain, Some(&dir.join("missing/deeper")), None).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Output larger than a pipe holds never stalls a `--version`, and only
    /// its tail is kept for the error.
    #[cfg(unix)]
    #[test]
    fn a_chatty_version_check_never_stalls_and_keeps_its_tail() {
        let dir = std::env::temp_dir().join(format!("pill-verify-chatty-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("harness");
        // 256 KiB on each stream: four times what a pipe holds.
        crate::test_files::write_executable(&script, "#!/bin/sh\nhead -c 262144 /dev/zero | tr '\\0' o\nhead -c 262144 /dev/zero | tr '\\0' e >&2\necho the-last-word >&2\nexit ${CODE:-0}\n");
        let started = std::time::Instant::now();
        run_version(&script, None, None).unwrap();
        assert!(started.elapsed() < VERIFY_WAIT, "drained as it ran");
        let failing = dir.join("failing");
        crate::test_files::write_executable(&failing, format!("#!/bin/sh\nCODE=5 exec '{}'\n", script.display()));
        let err = format!("{:#}", run_version(&failing, None, None).unwrap_err());
        assert!(err.contains("the-last-word") && err.contains("exit"), "{}", &err[..err.len().min(200)]);
        assert!(err.len() < 3 * VERIFY_KEEP, "only the tail is kept: {} bytes", err.len());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A `--version` check leaves nothing its command started running,
    /// however it ends: it said its version, it failed, or it was late.
    #[cfg(unix)]
    #[test]
    fn a_version_check_leaves_nothing_its_command_started() {
        let dir = std::env::temp_dir().join(format!("pill-verify-group-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let started = |name: &str| -> i32 {
            let at = dir.join(name);
            let pid = std::fs::read_to_string(&at).unwrap_or_else(|err| panic!("the command wrote no pid to {}: {err}", at.display()));
            pid.trim().parse().unwrap_or_else(|err| panic!("{} holds no pid ({pid:?}): {err}", at.display()))
        };
        for (name, then) in [("said", "echo harness 1.0.0"), ("failed", "echo broken >&2; exit 3"), ("late", "sleep 60")] {
            let script = dir.join(name);
            crate::test_files::write_executable(&script, format!("#!/bin/sh\nsleep 60 &\necho $! > \"$(dirname \"$0\")/{name}.started\"\n{then}\n"));
            let asked_at = std::time::Instant::now();
            // Only the late one is cut short; the others end on their own.
            let wait = if name == "late" { Duration::from_secs(3) } else { VERIFY_WAIT };
            let result = run_version_within(&script, None, None, wait);
            assert!(asked_at.elapsed() < Duration::from_secs(10), "{name}: waited on the child: {:?}", asked_at.elapsed());
            match name {
                "said" => assert!(result.is_ok(), "{result:?}"),
                "failed" => assert!(format!("{:#}", result.unwrap_err()).contains("broken")),
                _ => assert!(format!("{:#}", result.unwrap_err()).contains("did not answer")),
            }
            assert!(ends(started(&format!("{name}.started"))), "{name}: its child is still running");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A shebang longer than a small read is read whole.
    #[test]
    fn a_long_shebang_is_read_to_its_end() {
        let dir = std::env::temp_dir().join(format!("pill-shebang-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let flags: Vec<String> = (0..60).map(|n| format!("--flag-number-{n}")).collect();
        let line = format!("#!/usr/bin/env -S node {}", flags.join(" "));
        assert!(line.len() > 256);
        std::fs::write(dir.join("cli"), format!("{line}\r\nconsole.log(1)\n")).unwrap();
        let read = first_line(&dir.join("cli")).unwrap();
        assert_eq!(read, line);
        assert_eq!(node_shebang(&read), Some(flags));
        std::fs::write(dir.join("one"), "#!/usr/bin/env node").unwrap();
        assert_eq!(first_line(&dir.join("one")).as_deref(), Some("#!/usr/bin/env node"), "no newline at all");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_download_is_kept_only_when_its_sha256_is_the_pinned_one() {
        let dir = scratch_dir();
        let body = b"#!/bin/sh\necho muse 1.5.0-R11039.1\n".to_vec();
        let server = serve_script(vec![Scripted::Body(body.clone())]);
        let to = dir.join("muse");
        let wrong = "0".repeat(64);
        let err = download_verified(&server.url, &wrong, &to, MUSE_USER_AGENT).await.unwrap_err();
        assert!(err.to_string().contains("is not the pinned"), "{err}");
        assert!(!to.exists(), "a mismatch keeps nothing");
        download_verified(&server.url, &sha256_hex(&body), &to, MUSE_USER_AGENT).await.unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), body);
    }

    /// A loopback HTTP server answering its n-th request by `script[n]` (and
    /// every later one by the last), counting the requests it reads. Its
    /// thread ends when it is dropped.
    struct ScriptServer {
        url: String,
        at: std::net::SocketAddr,
        hits: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl ScriptServer {
        fn hits(&self) -> usize {
            self.hits.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl Drop for ScriptServer {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            // Wakes the thread from `accept`, to find `stop` set.
            let _ = std::net::TcpStream::connect(self.at);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn serve_script(script: Vec<Scripted>) -> ScriptServer {
        use std::io::{Read, Write};
        use std::sync::atomic::Ordering;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (counted, stopped) = (hits.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = stream else { continue };
                let mut head = Vec::new();
                let mut buf = [0u8; 4096];
                while !head.windows(4).any(|b| b == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let n = counted.fetch_add(1, Ordering::SeqCst);
                let (status, length, body) = match &script[n.min(script.len() - 1)] {
                    Scripted::Drop => continue,
                    Scripted::Status(code) => (*code, Some(0), Vec::new()),
                    Scripted::Truncated(body) => (200, Some(body.len() as u64), body[..body.len() / 2].to_vec()),
                    Scripted::Body(body) => (200, Some(body.len() as u64), body.clone()),
                    Scripted::Announced(length) => (200, Some(*length), Vec::new()),
                    Scripted::Unannounced(body) => (200, None, body.clone()),
                    #[cfg(unix)]
                    Scripted::Routed(bodies) => {
                        let head = String::from_utf8_lossy(&head);
                        let path = head.split(' ').nth(1).unwrap_or_default();
                        bodies.iter().find(|(end, _)| path.ends_with(end)).map_or((404, Some(0), Vec::new()), |(_, body)| (200, Some(body.len() as u64), body.clone()))
                    }
                };
                let length = length.map(|length| format!("content-length: {length}\r\n")).unwrap_or_default();
                let _ = write!(stream, "HTTP/1.1 {status} Scripted\r\n{length}connection: close\r\n\r\n");
                let _ = stream.write_all(&body);
            }
        });
        ScriptServer { url: format!("http://{at}/muse"), at, hits, stop, thread: Some(thread) }
    }

    enum Scripted {
        Drop,
        Status(u16),
        /// A 200 promising the whole body and sending half.
        Truncated(Vec<u8>),
        Body(Vec<u8>),
        /// A 200 promising this many bytes and sending none.
        Announced(u64),
        /// A 200 sending the body without saying how long it is.
        Unannounced(Vec<u8>),
        /// A 200 sending the first body whose suffix the path asked for has.
        #[cfg(unix)]
        Routed(Vec<(&'static str, Vec<u8>)>),
    }

    const FAST: &[Duration] = &[Duration::from_millis(5), Duration::from_millis(5), Duration::from_millis(5)];

    /// A fresh folder under the temp dir, removed when dropped.
    struct ScratchDir(PathBuf);

    impl std::ops::Deref for ScratchDir {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch_dir() -> ScratchDir {
        let dir = std::env::temp_dir().join(format!("pill-dl-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        ScratchDir(dir)
    }

    fn sha256_hex(body: &[u8]) -> String {
        sha2::Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect()
    }

    #[tokio::test]
    async fn a_download_cut_short_is_fetched_again_into_a_fresh_file() {
        let dir = scratch_dir();
        let body = vec![5u8; 64 * 1024];
        let server = serve_script(vec![Scripted::Truncated(body.clone()), Scripted::Body(body.clone())]);
        let to = dir.join("muse");
        download_verified_with(&server.url, &sha256_hex(&body), &to, MUSE_USER_AGENT, FAST, DOWNLOAD_CAP).await.unwrap();
        assert_eq!(server.hits(), 2, "the second attempt's `create_new` found no partial file");
        assert_eq!(std::fs::read(&to).unwrap(), body);
    }

    #[tokio::test]
    async fn a_download_is_retried_past_server_errors_and_dropped_connections() {
        let dir = scratch_dir();
        let body = b"#!/bin/sh\necho muse\n".to_vec();
        let server = serve_script(vec![Scripted::Status(503), Scripted::Drop, Scripted::Body(body.clone())]);
        let to = dir.join("muse");
        download_verified_with(&server.url, &sha256_hex(&body), &to, MUSE_USER_AGENT, FAST, DOWNLOAD_CAP).await.unwrap();
        assert_eq!(server.hits(), 3);
        assert_eq!(std::fs::read(&to).unwrap(), body);
    }

    #[tokio::test]
    async fn a_missing_download_fails_at_once() {
        let dir = scratch_dir();
        let server = serve_script(vec![Scripted::Status(404)]);
        let to = dir.join("muse");
        let err = download_verified_with(&server.url, &"0".repeat(64), &to, MUSE_USER_AGENT, FAST, DOWNLOAD_CAP).await.unwrap_err();
        assert_eq!(server.hits(), 1, "a 404 is not retried");
        assert!(err.to_string().contains("404") && !err.to_string().contains("attempts"), "{err}");
        assert!(!to.exists());
    }

    #[tokio::test]
    async fn a_download_that_never_gets_through_gives_up_after_four_attempts() {
        let dir = scratch_dir();
        let server = serve_script(vec![Scripted::Truncated(vec![1u8; 8192])]);
        let to = dir.join("muse");
        let err = download_verified_with(&server.url, &"0".repeat(64), &to, MUSE_USER_AGENT, FAST, DOWNLOAD_CAP).await.unwrap_err();
        assert_eq!(server.hits(), 4);
        assert!(err.to_string().ends_with("(after 4 attempts)"), "{err}");
        assert!(!to.exists(), "nothing is left at `to`");
    }

    /// A server that answers over TLS with `answer`, to `localhost`: its
    /// address, and its authority's certificate.
    async fn serve_tls(answer: String) -> (String, reqwest::Certificate) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tokio_rustls::rustls;
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::new(vec!["localhost".to_owned()]).unwrap().self_signed(&key).unwrap();
        let config = rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.der().clone()], rustls::pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()).into())
            .unwrap();
        let tls = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("https://localhost:{}/muse", listener.local_addr().unwrap().port());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let Ok(mut stream) = tls.accept(stream).await else { continue };
                let (mut head, mut buf) = (Vec::new(), [0u8; 4096]);
                while !head.windows(4).any(|end| end == b"\r\n\r\n") {
                    match stream.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = stream.write_all(answer.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        (url, reqwest::Certificate::from_pem(cert.pem().as_bytes()).unwrap())
    }

    #[test]
    fn an_https_address_is_known_however_it_is_written() {
        for https in ["https://nodejs.org/x", "HTTPS://nodejs.org/x", " \t\nhttps://nodejs.org/x"] {
            assert!(is_https(https), "{https:?}");
        }
        for other in ["http://127.0.0.1:1/x", "httpsx://nodejs.org/x", "nodejs.org/x", ""] {
            assert!(!is_https(other), "{other:?}");
        }
    }

    /// A download that begins on `https` follows a redirect to `https` and
    /// none to `http`, which is refused at once with nothing asked there.
    #[tokio::test]
    async fn an_https_download_is_never_redirected_to_http() {
        use zeron_harness::archive_install::DownloadAttempt;
        let dir = scratch_dir();
        let to = dir.join("muse");
        let body = "#!/bin/sh\necho muse\n";
        let sha = sha256_hex(body.as_bytes());
        let moved = |to: &str| format!("HTTP/1.1 302 Found\r\nlocation: {to}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        let get = async |url: &str, roots: &[&reqwest::Certificate]| {
            let client = roots.iter().fold(download_client(url, MUSE_USER_AGENT).no_proxy(), |client, root| client.add_root_certificate((*root).clone())).build().unwrap();
            download_inner(&client, url, &sha, &to, DOWNLOAD_CAP).await
        };

        let plain = serve_script(vec![Scripted::Body(body.into())]);
        let (url, root) = serve_tls(moved(&plain.url)).await;
        match get(&url, &[&root]).await {
            Err(DownloadAttempt::Fail(err)) => assert!(err.downcast_ref::<reqwest::Error>().is_some_and(reqwest::Error::is_redirect), "{err:#}"),
            Err(DownloadAttempt::Retry(err)) => panic!("tried again: {err:#}"),
            Ok(()) => panic!("followed to http"),
        }
        assert_eq!(plain.hits(), 0, "nothing was asked of it");
        assert!(!to.exists());

        let (there, there_root) = serve_tls(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await;
        let (url, root) = serve_tls(moved(&there)).await;
        assert!(get(&url, &[&root, &there_root]).await.is_ok(), "from https to https");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), body);
    }

    /// The largest pinned build (Muse Code 1.5.4 for macOS on x86_64) is let
    /// through by its length; one byte over the cap is not.
    #[tokio::test]
    async fn the_download_cap_lets_the_largest_pinned_build_through() {
        const { assert!(DOWNLOAD_CAP >= 1024 * 1024 * 1024) };
        let dir = scratch_dir();
        let to = dir.join("muse");
        for (length, refused) in [(601_292_608, false), (DOWNLOAD_CAP, false), (DOWNLOAD_CAP + 1, true)] {
            let server = serve_script(vec![Scripted::Announced(length)]);
            // No body follows, so each fails: only the last for its length.
            let err = download_verified_with(&server.url, &"0".repeat(64), &to, MUSE_USER_AGENT, &[], DOWNLOAD_CAP).await.unwrap_err();
            assert_eq!(err.to_string().contains("allowed"), refused, "{length}: {err}");
            assert!(!to.exists(), "{length}: nothing is left at `to`");
        }
    }

    /// The cap holds for the length a server announces and for the bytes it
    /// sends without announcing any, and is never retried.
    #[tokio::test]
    async fn a_download_over_the_cap_is_refused_at_once() {
        const CAP: u64 = 1024;
        let dir = scratch_dir();
        let to = dir.join("muse");
        let (fits, over) = (vec![7u8; 1024], vec![7u8; 1025]);
        for (answer, said) in [(Scripted::Body(over.clone()), "1025 bytes is more than the 1024 allowed"), (Scripted::Unannounced(over.clone()), "more than the 1024 bytes allowed")] {
            let server = serve_script(vec![answer]);
            let err = download_verified_with(&server.url, &sha256_hex(&over), &to, MUSE_USER_AGENT, FAST, CAP).await.unwrap_err();
            assert!(err.to_string().ends_with(said), "{err}");
            assert_eq!(server.hits(), 1, "not retried: {err}");
            assert!(!to.exists(), "nothing is left at `to`");
        }
        for answer in [Scripted::Body(fits.clone()), Scripted::Unannounced(fits.clone())] {
            let server = serve_script(vec![answer]);
            download_verified_with(&server.url, &sha256_hex(&fits), &to, MUSE_USER_AGENT, FAST, CAP).await.unwrap();
            assert_eq!(std::fs::read(&to).unwrap(), fits, "exactly the cap is let through");
            std::fs::remove_file(&to).unwrap();
        }
    }

    /// The spellings of npm's release cutoffs a person's shell may export.
    const CUTOFFS: [(&str, &str); 6] = [
        ("NPM_CONFIG_MIN_RELEASE_AGE", "7"),
        ("NPM_CONFIG_MIN-RELEASE-AGE", "7"),
        ("Npm_Config_Min_Release-Age", "7"),
        ("npm_config_min-release-age", "7"),
        ("NPM_CONFIG_BEFORE", "2025-01-01"),
        ("npm_config_Before", "2025-01-01"),
    ];

    #[test]
    fn npm_runs_without_the_persons_release_cutoffs() {
        // Windows has one variable for all the cases of a name, listed as first
        // spelled: there, the one removed before it was set.
        fn same(a: &str, b: &str) -> bool {
            if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b }
        }
        /// `Some(None)` for a variable removed, `None` for one left alone.
        fn set<'a>(command: &'a Command, name: &str) -> Option<Option<&'a str>> {
            command.get_envs().find(|(set, _)| same(set.to_str().unwrap(), name)).map(|(_, value)| value.map(|value| value.to_str().unwrap()))
        }
        let kept = ["NPM_CONFIG_REGISTRY", "npm_config_https_proxy", "NPM_CONFIG_USERCONFIG", "npm_config_min_release_age_exclude", "MIN_RELEASE_AGE", "BEFORE"];
        let ours = ["npm_config_min_release_age", "npm_config_before"];
        for (cutoff, name, value) in [(CutoffOverride::Before, "npm_config_before", "null"), (CutoffOverride::MinReleaseAge, "npm_config_min_release_age", "0")] {
            let inherited = CUTOFFS.iter().map(|(name, _)| *name).chain(kept).chain(ours);
            let command = npm_command_from(Command::new("npm"), Path::new("cache"), cutoff, inherited.map(Into::into));
            assert_eq!(set(&command, name), Some(Some(value)));
            for other in CUTOFFS.iter().map(|(name, _)| *name).chain(ours).filter(|other| !same(other, name)) {
                assert_eq!(set(&command, other), Some(None), "{other} is removed beside {name}");
            }
            for name in kept {
                assert_eq!(set(&command, name), None, "{name} is the person's");
            }
            let real = npm_command(&Runtime { node: None, npm: "npm".into(), managed: false }, Path::new("cache"), cutoff);
            assert_eq!(set(&real, name), Some(Some(value)));
            for other in ours.into_iter().filter(|other| *other != name) {
                assert!(set(&real, other).flatten().is_none(), "never both");
            }
        }
    }

    /// An npm that refuses `before` beside the person's `min-release-age` is
    /// given the other override, for all of an install, in whatever case it
    /// says so. No other failure is taken for that one, nor is no answer.
    #[cfg(unix)]
    #[test]
    fn an_npm_that_refuses_one_cutoff_override_is_given_the_other() {
        const REFUSES: &str = "if [ -n \"${npm_config_before-}\" ]; then echo 'npm error --min-release-age cannot be provided when using --before' >&2; exit 1; fi";
        const SHOUTS: &str = "if [ -n \"${npm_config_before-}\" ]; then echo 'npm ERR! --before Cannot Be Provided When Using --min-release-age'; exit 1; fi";
        const FAILS: &str = "if [ \"$1\" = config ]; then echo 'npm error code EUSAGE' >&2; exit 1; fi";
        const NPM: &str = r#"
case "$1" in
    config) echo https://registry.npmjs.org/ ;;
    pack) printf tarball > probe-1.0.0.tgz; echo '[{"name":"probe","filename":"probe-1.0.0.tgz"}]' ;;
    install)
        mkdir -p pkg/node_modules/probe pkg/node_modules/.bin
        echo '{"version":"1.0.0"}' > pkg/node_modules/probe/package.json
        echo '#!/bin/sh' > pkg/node_modules/.bin/probe
        chmod 755 pkg/node_modules/.bin/probe ;;
esac
"#;
        for (first, override_) in [(REFUSES, "unset 0"), (SHOUTS, "unset 0"), (FAILS, "null unset"), ("", "null unset")] {
            let dir = scratch_dir();
            std::fs::write(dir.join("tarball"), "tarball").unwrap();
            let digest = sha512_integrity(&dir.join("tarball")).unwrap();
            // Read by `sh`, not run itself: a file just written may be busy.
            let npm = dir.join("npm.js");
            std::fs::write(&npm, format!("echo \"$1 ${{npm_config_before-unset}} ${{npm_config_min_release_age-unset}}\" >> \"$0.log\"\n{first}\n{NPM}")).unwrap();
            let runtime = Runtime { node: Some("/bin/sh".into()), npm, managed: false };
            let package = Package { name: "probe", version: "1.0.0", bin: "probe", pinned: Some(&digest), ignore_scripts: true };
            assert_eq!(npm_install(&dir.join("staging"), &runtime, &package).unwrap(), digest);
            let log = std::fs::read_to_string(dir.join("npm.js.log")).unwrap();
            assert_eq!(log.lines().collect::<Vec<_>>(), ["config null unset".to_owned(), format!("pack {override_}"), format!("install {override_}")], "{first}");
        }
        assert_eq!(CutoffOverride::taken_by(Command::new("/nonexistent/npm"), node_runtime::PROBE_WAIT), CutoffOverride::Before, "one that does not start");
        // One that hangs is not waited for, though it says the words.
        let mut hangs = Command::new("/bin/sh");
        hangs.args(["-c", "echo 'cannot be provided when using' >&2; sleep 300; exit 1"]);
        let asked = std::time::Instant::now();
        assert_eq!(CutoffOverride::taken_by(hangs, Duration::from_millis(200)), CutoffOverride::Before, "one that does not answer");
        assert!(asked.elapsed() < Duration::from_secs(60), "waited {:?}", asked.elapsed());
    }

    /// What npm itself makes of it: a package released after the cutoffs in the
    /// person's and the project's `.npmrc`, and in the environment, is packed
    /// from the registry that `.npmrc` names. Skipped without an npm, or with
    /// one before 7, whose `pack` heeds no cutoff.
    #[cfg(unix)]
    #[test]
    fn npm_packs_past_any_release_cutoff_from_the_persons_registry() {
        let Some(npm) = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).filter(|dir| dir.is_absolute()).map(|dir| dir.join("npm")).find(|npm| crate::setup::runnable(npm)) else {
            eprintln!("skipped: no npm on PATH");
            return;
        };
        let runtime = Runtime { node: None, npm, managed: false };
        if !runtime.npm_starts() {
            eprintln!("skipped: {} does not start", runtime.npm.display());
            return;
        }
        let version = output_locked(runtime.npm_command().arg("--version")).unwrap();
        let version = String::from_utf8_lossy(&version.stdout).trim().to_owned();
        if semver::Version::parse(&version).unwrap().major < 7 {
            eprintln!("skipped: npm {version} packs past a cutoff by itself");
            return;
        }
        let manifest = br#"{"name":"pill-probe","version":"1.0.0"}"#;
        let mut tarball = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
        let mut header = tar::Header::new_gnu();
        header.set_size(manifest.len() as u64);
        header.set_mode(0o644);
        tarball.append_data(&mut header, "package/package.json", &manifest[..]).unwrap();
        let tarball = tarball.into_inner().unwrap().finish().unwrap();
        // npm asks its own registry for a tarball said to be on npm's.
        let packument = serde_json::json!({
            "name": "pill-probe",
            "dist-tags": { "latest": "1.0.0" },
            "versions": { "1.0.0": { "name": "pill-probe", "version": "1.0.0", "dist": { "tarball": "https://registry.npmjs.org/pill-probe/-/pill-probe-1.0.0.tgz" } } },
            "time": { "1.0.0": "2026-01-01T00:00:00.000Z" },
        });
        let server = serve_script(vec![Scripted::Routed(vec![("/pill-probe", packument.to_string().into_bytes()), (".tgz", tarball)])]);
        let registry = format!("http://{}/", server.at);
        // A hundred years, for a release whose date is fixed.
        for cutoff in ["", "min-release-age=36500\n", "before=2025-01-01\n"] {
            let dir = scratch_dir();
            let project = dir.join("project");
            std::fs::create_dir_all(&project).unwrap();
            std::fs::write(project.join("package.json"), "{\"private\":true}\n").unwrap();
            std::fs::write(project.join(".npmrc"), cutoff).unwrap();
            std::fs::write(dir.join(".npmrc"), format!("{cutoff}registry={registry}\n")).unwrap();
            let person = || {
                let mut person = runtime.npm_command();
                // Not the settings of an npm that runs these tests, nor a proxy.
                for (name, _) in std::env::vars_os() {
                    let lower = name.to_string_lossy().to_ascii_lowercase();
                    if lower.starts_with("npm_config_") || lower.ends_with("proxy") {
                        person.env_remove(name);
                    }
                }
                person.current_dir(&project).env("HOME", &*dir);
                person
            };
            let ours = |cutoff| {
                let mut person = person();
                person.envs(CUTOFFS);
                npm_command_from(person, &dir.join("cache"), cutoff, CUTOFFS.iter().map(|(name, _)| name.into()))
            };
            let pack = |mut command: Command| {
                let output = output_locked(command.args(["pack", "--json", "--ignore-scripts", "pill-probe@1.0.0"])).unwrap();
                (output.status.success(), String::from_utf8_lossy(&output.stderr).into_owned())
            };
            if cutoff.starts_with("before") {
                let mut without = person();
                without.env("npm_config_cache", dir.join("cache"));
                let (packed, said) = pack(without);
                assert!(!packed && said.contains("ETARGET"), "the cutoff holds without the override: {said}");
            }
            let taken = CutoffOverride::taken_by(ours(CutoffOverride::Before), node_runtime::PROBE_WAIT);
            eprintln!("{cutoff:?} is overridden by {taken:?}");
            if !cutoff.starts_with("min-release-age") {
                assert_eq!(taken, CutoffOverride::Before, "{cutoff:?}");
            }
            assert_eq!(pack(ours(taken)), (true, String::new()), "{cutoff:?} by {taken:?}");
            assert!(project.join("pill-probe-1.0.0.tgz").is_file(), "{cutoff:?}");
            let output = output_locked(ours(taken).args(["config", "get", "registry"])).unwrap();
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), registry);
        }
    }

    #[test]
    fn a_staging_folder_is_removed_unless_disarmed() {
        let dir = std::env::temp_dir().join(format!("pill-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        set_mode(&dir.join("a/b"), 0o500).unwrap();
        drop(TmpGuard::new(dir.clone()));
        assert!(!dir.exists(), "read-only folders inside too");
        std::fs::create_dir_all(&dir).unwrap();
        let mut kept = TmpGuard::new(dir.clone());
        kept.disarm();
        drop(kept);
        assert!(dir.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
