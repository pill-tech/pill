//! Shell updates. The signed manifest of the shell's channel (kept in
//! `shell-update/channel`, `stable` unless said; `PILL_RELEASE_CHANNEL` pins
//! another) is looked at when Pill starts and every hour after, and checked
//! as every install checks it ([`pill_release::TrustState`], kept in the app's
//! data folder: signature by that channel's own root, channel, expiry,
//! sequence, no downgrade). A newer desktop build for this system is offered
//! ([`Phase::Available`]); taken, it is downloaded, its size and SHA-256
//! checked, and staged under `shell-update/<version>/`, folders and files this
//! user's alone, with the signed manifest it came by. A `stable` build is held
//! to its provenance before it is downloaded: that this repository's release
//! workflow built it ([`pill_release::slsa`], no network but the release
//! server's); what proves it is kept beside the build. Before it is used the
//! manifest's signature is checked again, the build against it and its
//! provenance, so what is applied is what was signed, whatever became of the
//! folder meanwhile. It
//! replaces the app after the next quit, or at once with "Restart to update"
//! ([`UpdaterService::ready_to_restart`]), which opens Pill again after:
//!
//! [`UpdaterService`] holds where that stands ([`UpdaterState`]) and tells the
//! main window each move of it ([`STATE_EVENT`]). What goes wrong is said to
//! the page as a fixed code ([`Fault`]) alone; its own words go to the log.
//!
//! - macOS: a small helper waits for the app to exit, then swaps `Pill.app`
//!   for the staged one (renames on one volume), once `codesign` says it is
//!   whole and signed by the same team as the app it replaces.
//! - Linux AppImage: the same helper swaps the file `$APPIMAGE` names, when
//!   this program runs from its mount ([`own_appimage`]), and runs with nothing
//!   of that mount, which is gone by then ([`leave_mount`]).
//!   Added to Applications ([`crate::appimage`]), Pill is another file from
//!   its next start on, and that is the one swapped
//!   ([`UpdaterService::set_target`]). While it is being added nothing is
//!   downloaded or restarted for ([`UpdaterService::hold`]), nor the other way
//!   round.
//! - Windows, installed by its installer for this user: the build is that
//!   installer, which a copy of this program runs once Pill has ended
//!   (`win_swap`), the files it put there before moved aside first and moved
//!   back when it fails (`swap_dir`).
//! - Linux .deb and .rpm, and an app where it cannot be written (a disk
//!   image): nothing is downloaded; the page says how it is updated.
//!
//! The old app is kept beside the new one (`.<name>.pill-old`) until the new
//! one's first launch has its hub up and through the watchdog's probation
//! (a new hub runs on probation after a snapshot of its databases). If it
//! does not come up, the old app is put back and started again; the
//! watchdog has put the databases back already.
//!
//! The hub, its node and the web app update apart from this (Settings, the
//! hub's own updates): the shell only changes when its WebView side does.

use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use pill_release::manifest::{this_arch, this_os};
use pill_release::slsa::{self, Verdict};
use pill_release::trust::{verify_file, write_atomic};
use pill_release::{Artifact, Check, Manifest, TrustState, Version};
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime, Url, WebviewWindow};

use crate::notify::MAIN;

/// Where each channel's manifest is published (`channels/<channel>.json`).
/// `PILL_DESKTOP_RELEASES_BASE`, as this is compiled, names another, for a
/// test of the updater alone (`pill/scripts/build-windows-desktop.sh`):
/// nothing at run time does, and what is there is held to the same keys.
/// `build.rs` refuses it but in a build said to be one for a test.
pub const RELEASES_BASE: &str = match option_env!("PILL_DESKTOP_RELEASES_BASE") {
    Some(base) if !base.is_empty() => base,
    _ => "https://releases.pill.dev",
};
/// The channel the shell follows until told another.
pub const DEFAULT_CHANNEL: &str = pill_release::keys::STABLE_CHANNEL;
/// How long after a look that went through the next one is due, in seconds.
pub const EVERY: u64 = 3_600;
/// How long after a look in the background that failed the next one is due.
const RETRY_ON_ERROR_SECS: u64 = 300;
/// How often the background loop asks whether a look is due: by the clock on
/// the wall, so a Mac that slept through the hour looks soon after it wakes.
const POLL: Duration = Duration::from_secs(30);
/// How much of a build is read at a time; a cancel is seen between two.
const CHUNK: usize = 64 * 1024;
/// The least time between two words of a download's progress.
const TELL_EVERY: Duration = Duration::from_millis(150);
/// The largest manifest read: it is a page of text.
const MANIFEST_MAX: u64 = 1 << 20;

/// The shell's own version.
pub fn current() -> &'static str {
    option_env!("PILL_DESKTOP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// The release channel a setting names, `stable` when it names none. A
/// channel this build has no root for is an error, never a fallback to
/// another channel.
pub fn channel_from(given: Option<&str>) -> Result<String, String> {
    let channel = given.map(str::trim).filter(|c| !c.is_empty()).unwrap_or(DEFAULT_CHANNEL);
    if !pill_release::keys::CHANNELS.contains(&channel) {
        return Err(format!("the release channel `{channel}` is not one of {}", pill_release::keys::CHANNELS.join(", ")));
    }
    Ok(channel.to_owned())
}

/// The manifest of `channel`'s newest release.
pub fn channel_url(channel: &str) -> String {
    format!("{RELEASES_BASE}/channels/{channel}.json")
}

/// Whether a check is due: none yet, [`EVERY`] since the last that went
/// through, or a clock that went back.
pub fn due(last: Option<u64>, now: u64) -> bool {
    match last {
        None => true,
        Some(last) => now < last || now - last >= EVERY,
    }
}

/// The desktop build for a system: its own arch, else macOS's universal one.
pub fn pick<'a>(manifest: &'a Manifest, os: &str, arch: &str) -> Option<&'a Artifact> {
    manifest.artifact(os, arch, "desktop").or_else(|| (os == "macos").then(|| manifest.artifact("macos", "universal", "desktop")).flatten())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    UpToDate,
    Stage(Artifact),
    /// Newer, with no desktop build for this system (a release of the
    /// command-line programs alone).
    NoArtifact { version: String },
}

/// The check, without the network: the manifest's bytes and signature
/// against the kept state, for `channel` alone (its own root, its own
/// sequence floor).
#[allow(clippy::too_many_arguments)]
pub fn decide(state: &TrustState, channel: &str, bytes: &[u8], sig: &str, now: u64, current: &str, os: &str, arch: &str) -> Result<(Manifest, Decision), pill_release::Error> {
    let manifest = state.verify(bytes, &[sig.to_owned()], &Check { channel, now, current: Some(current), allow_downgrade: false })?;
    if Version::parse(&manifest.version)? <= Version::parse(current)? {
        return Ok((manifest, Decision::UpToDate));
    }
    let decision = match pick(&manifest, os, arch) {
        Some(artifact) => Decision::Stage(artifact.clone()),
        None => Decision::NoArtifact { version: manifest.version.clone() },
    };
    Ok((manifest, decision))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The `User-Agent` of a shell that is no release: one built from source
/// without `PILL_DESKTOP_VERSION`. `0.1.0` is the version `releases.pill.dev`
/// leaves out of its counts, as it does `pill-hub`'s (`DEV_USER_AGENT` in
/// `crates/hub/src/release.rs`).
const DEV_USER_AGENT: &str = "pill-desktop/0.1.0";

/// The `User-Agent` the shell sends where releases are published (the
/// channel manifests and the desktop builds): the release it was built as,
/// or [`DEV_USER_AGENT`] when it is no release. [`current`], which updates
/// are compared with, is the crate's version then.
fn outbound_user_agent() -> String {
    outbound_user_agent_for(option_env!("PILL_DESKTOP_VERSION"))
}

/// [`outbound_user_agent`] of a build `PILL_DESKTOP_VERSION` stamped, or did
/// not (unset or empty).
fn outbound_user_agent_for(stamped: Option<&str>) -> String {
    match stamped {
        Some(version) if !version.is_empty() => release_user_agent(version),
        _ => DEV_USER_AGENT.to_owned(),
    }
}

/// The `User-Agent` of a release: `pill-desktop/<version>`, the release
/// alone, as `pill-hub` names its own (`release_user_agent` in
/// `crates/hub/src/release.rs`, the same rules). A leading `v` or `V` goes,
/// build metadata (`+…`) is dropped, and so is a commit in the pre-release
/// (12 or more hex digits, either case, `git describe`'s `g` before them or
/// not) with everything after it, a `.dirty` behind it too. A pre-release
/// that names no such commit (`-dirty`, `-abc1234`) is kept as it is. A
/// version that is no release's sends `pill-desktop` alone.
pub fn release_user_agent(version: &str) -> String {
    let version = version.trim().trim_start_matches(['v', 'V']).trim();
    let release = version.split_once('+').map_or(version, |(release, _)| release).trim();
    // A commit left in a pre-release (`0.2.0-1a2b3c4d5e6f.dirty`,
    // `0.2.0-rc.1-1a2b3c4d5e6f`): it and all after it go.
    let release = match release.split_once('-') {
        Some((core, pre)) => match without_commit(pre) {
            "" => core.to_owned(),
            pre => format!("{core}-{pre}"),
        },
        None => release.to_owned(),
    };
    let token = !release.is_empty() && release.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    if token && Version::parse(&release).is_ok() {
        format!("pill-desktop/{release}")
    } else {
        "pill-desktop".to_owned()
    }
}

/// A pre-release up to the first commit it names, and the `.` or `-`
/// before it: `rc.1-1a2b3c4d5e6f.dirty` is `rc.1`.
fn without_commit(pre: &str) -> &str {
    let mut start: usize = 0;
    for part in pre.split(['.', '-']) {
        if looks_like_commit(part) {
            return &pre[..start.saturating_sub(1)];
        }
        start += part.len() + 1;
    }
    pre
}

/// A commit as a build names one (`--short=12`) or longer: 12 or more hex
/// digits, either case, `git describe`'s `g` before them or not.
fn looks_like_commit(part: &str) -> bool {
    let hex = part.strip_prefix('g').unwrap_or(part);
    hex.len() >= 12 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Why a look or a download did not go, as the page is told it: a code of its
/// own, never the words of the system, the network or an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No answer from the release server: no network, most likely.
    Offline,
    /// It answered, and the file did not come whole.
    FetchFailed,
    /// The build's size or SHA-256 is not the manifest's, or its provenance
    /// is not the release workflow's.
    VerifyFailed,
    NoSpace,
    /// The newest release has no desktop build for this system.
    NoDesktopBuild,
    /// The app cannot be replaced where it is (a disk image, another's).
    ReadOnly,
    /// This install is updated by its package manager.
    PackageManager,
    /// The manifest is not one this app's channel is signed for.
    SignatureInvalid,
    Expired,
    /// The channel's newest is older than this app.
    Downgrade,
    Cancelled,
    /// The new app could not be put in the old one's place.
    SwapFailed,
}

impl Fault {
    /// Every one, for the tests: the page's words are held to these codes.
    #[cfg(test)]
    pub const ALL: &'static [Fault] = &[
        Fault::Offline,
        Fault::FetchFailed,
        Fault::VerifyFailed,
        Fault::NoSpace,
        Fault::NoDesktopBuild,
        Fault::ReadOnly,
        Fault::PackageManager,
        Fault::SignatureInvalid,
        Fault::Expired,
        Fault::Downgrade,
        Fault::Cancelled,
        Fault::SwapFailed,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Fault::Offline => "offline",
            Fault::FetchFailed => "fetch_failed",
            Fault::VerifyFailed => "verify_failed",
            Fault::NoSpace => "no_space",
            Fault::NoDesktopBuild => "no_desktop_build",
            Fault::ReadOnly => "read_only",
            Fault::PackageManager => "package_manager",
            Fault::SignatureInvalid => "signature_invalid",
            Fault::Expired => "expired",
            Fault::Downgrade => "downgrade",
            Fault::Cancelled => "cancelled",
            Fault::SwapFailed => "swap_failed",
        }
    }
}

/// A [`Fault`], and what it was in its own words, for the log alone.
#[derive(Clone, Debug)]
struct Failure {
    fault: Fault,
    said: String,
}

impl Failure {
    fn new(fault: Fault, said: impl Into<String>) -> Failure {
        Failure { fault, said: said.into() }
    }

    /// A file of the app's own that could not be read or written.
    fn disk(at: &Path, err: &std::io::Error) -> Failure {
        let full = err.kind() == std::io::ErrorKind::StorageFull;
        Failure::new(if full { Fault::NoSpace } else { Fault::FetchFailed }, format!("{}: {err}", at.display()))
    }

    /// The release server did not give `url`.
    fn net(url: &str, err: &ureq::Error) -> Failure {
        let away = matches!(err.kind(), ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed);
        Failure::new(if away { Fault::Offline } else { Fault::FetchFailed }, format!("{url}: {err}"))
    }

    /// What a manifest, a signature or a file was refused for.
    fn refused(err: &pill_release::Error) -> Failure {
        use pill_release::Error;
        let fault = match err {
            Error::Expired { .. } => Fault::Expired,
            Error::Downgrade { .. } => Fault::Downgrade,
            Error::HashMismatch { .. } | Error::SizeMismatch { .. } | Error::BadProvenance { .. } => Fault::VerifyFailed,
            Error::Io(said) if disk_full(said) => Fault::NoSpace,
            // An older copy of the manifest than one taken already, as a cache may still give: signed all the same.
            Error::Io(_) | Error::StaleSeq { .. } | Error::NoProvenance { .. } => Fault::FetchFailed,
            _ => Fault::SignatureInvalid,
        };
        Failure::new(fault, format!("refused: {err} [{}]", err.code()))
    }
}

/// Whether an [`pill_release::Error::Io`], which keeps the system's words
/// alone, was a full disk: `std` ends them with the system's own number.
fn disk_full(said: &str) -> bool {
    #[cfg(unix)]
    let full = [libc::ENOSPC];
    // ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL.
    #[cfg(not(unix))]
    let full = [39, 112];
    full.iter().any(|code| said.ends_with(&format!("(os error {code})")))
}

/// Whether `base` is plain http to a port of this machine's own, by its host
/// as a request reads it: never one that only starts like it.
fn on_this_machine(base: &str) -> bool {
    Url::parse(base).is_ok_and(|url| url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "localhost")) && url.port().is_some() && url.username().is_empty() && url.password().is_none())
}

/// Where releases are had from: the pinned roots over https alone. A test
/// serves its own on loopback, signed with the test keys.
#[derive(Clone, Default)]
struct Source {
    #[cfg(test)]
    test: Option<tests::Mirror>,
}

impl Source {
    fn https_only(&self) -> bool {
        #[cfg(test)]
        let only = self.test.is_none();
        #[cfg(not(test))]
        let only = true;
        // A test build's releases, on this machine.
        only && !on_this_machine(RELEASES_BASE)
    }

    fn channel_url(&self, channel: &str) -> String {
        #[cfg(test)]
        if let Some(mirror) = &self.test {
            return format!("{}/channels/{channel}.json", mirror.base);
        }
        channel_url(channel)
    }

    /// The folder of `version`'s release.
    fn release_folder(&self, version: &str) -> String {
        #[cfg(test)]
        if let Some(mirror) = &self.test {
            return format!("{}/v{version}", mirror.base);
        }
        format!("{RELEASES_BASE}/v{version}")
    }

    /// What a build whose provenance does not check comes to; a test says.
    fn mode(&self) -> slsa::Mode {
        #[cfg(test)]
        if let Some(mirror) = &self.test {
            return mirror.mode;
        }
        slsa::mode()
    }

    fn trust(&self, path: &Path, channel: &str) -> Result<TrustState, pill_release::Error> {
        // The channel's own root, reconciled with its own pin.
        let pinned = pill_release::keys::pinned_root_for(channel)?;
        #[cfg(test)]
        let pinned = self.test.as_ref().map_or(pinned, |mirror| mirror.root.clone());
        TrustState::load_channel_with(path, channel, &pinned)
    }

    /// [`requirement_for`] the app at `target`; a test names its own.
    fn requirement(&self, target: &Path) -> Result<String, String> {
        #[cfg(test)]
        if let Some(mirror) = &self.test {
            return mirror.requirement.clone();
        }
        requirement_for(target)
    }

    /// Every request to the release mirror (manifests, signatures, builds)
    /// carries [`outbound_user_agent`].
    fn agent(&self) -> ureq::Agent {
        ureq::AgentBuilder::new()
            .user_agent(&outbound_user_agent())
            .timeout_connect(Duration::from_secs(20))
            .timeout_read(Duration::from_secs(60))
            .redirects(5)
            .https_only(self.https_only())
            .build()
    }

    fn open(&self, url: &str) -> Result<ureq::Response, Failure> {
        if self.https_only() && !url.starts_with("https://") {
            return Err(Failure::new(Fault::FetchFailed, format!("{url} is not https")));
        }
        self.agent().get(url).call().map_err(|err| Failure::net(url, &err))
    }

    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, Failure> {
        let mut out = Vec::new();
        self.open(url)?.into_reader().take(max + 1).read_to_end(&mut out).map_err(|err| Failure::new(Fault::FetchFailed, format!("{url}: {err}")))?;
        if out.len() as u64 > max {
            return Err(Failure::new(Fault::FetchFailed, format!("{url} is larger than {max} bytes")));
        }
        Ok(out)
    }

    /// `url` written to `to`, a chunk at a time: never more than `size`
    /// bytes, stopped between two chunks once `cancel` is set, `told` how far
    /// it has come after each.
    fn download(&self, url: &str, to: &Path, size: u64, cancel: &AtomicBool, told: &mut dyn FnMut(u64)) -> Result<(), Failure> {
        let mut from = self.open(url)?.into_reader();
        let mut file = create_private(to).map_err(|err| Failure::disk(to, &err))?;
        let mut buf = vec![0u8; CHUNK];
        let mut done: u64 = 0;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(Failure::new(Fault::Cancelled, "cancelled"));
            }
            let n = from.read(&mut buf).map_err(|err| Failure::new(Fault::FetchFailed, format!("{url}: {err}")))?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if done > size {
                return Err(Failure::new(Fault::VerifyFailed, format!("{url} is larger than the {size} bytes it is signed as")));
            }
            file.write_all(&buf[..n]).map_err(|err| Failure::disk(to, &err))?;
            told(done);
        }
        if done < size {
            return Err(Failure::new(Fault::FetchFailed, format!("{url} ended after {done} of {size} bytes")));
        }
        file.sync_all().map_err(|err| Failure::disk(to, &err))
    }
}

/// A new file of this user's alone (`0600`; on Windows its folder's own access list is the user's alone). One left there
/// by a download cut off is taken away first: never written into, nor through a link.
pub(crate) fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Keeps `bytes` at `path`, whole or not at all, for this user alone.
pub(crate) fn keep_private(path: &Path, bytes: &[u8]) -> Result<(), pill_release::Error> {
    write_atomic(path, bytes)?;
    #[cfg(unix)]
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).map_err(|err| pill_release::Error::Io(format!("{}: {err}", path.display())))?;
    Ok(())
}

pub fn folder(data: &Path) -> PathBuf {
    data.join("shell-update")
}

/// [`folder`], made when it is not there, and this user's alone: refused when it is a link, another's, or no folder.
fn private_folder(data: &Path) -> Result<PathBuf, Failure> {
    std::fs::create_dir_all(data).map_err(|err| Failure::disk(data, &err))?;
    let dir = folder(data);
    private(&dir)?;
    Ok(dir)
}

fn private(dir: &Path) -> Result<(), Failure> {
    crate::files_native::ensure_private_dir(dir).map_err(|err| Failure::new(Fault::FetchFailed, format!("{}: {err}", dir.display())))
}

/// The env that turns the hub's own release checks off (`0`), which turns
/// the shell's off too: one variable quiets both during a benchmark or an
/// offline run.
pub const RELEASE_CHECK_MS_ENV: &str = "PILL_HUB_RELEASE_CHECK_MS";

/// Whether [`RELEASE_CHECK_MS_ENV`]'s value turns background checks off:
/// a number that is 0, read as `pill-hub` reads it (trimmed, a `u64`), so
/// `0`, ` 0 ` and `00` do and nothing else (unset, empty, another number,
/// a word) does.
pub fn background_checks_disabled(given: Option<&str>) -> bool {
    given.and_then(|value| value.trim().parse::<u64>().ok()) == Some(0)
}

/// How this install takes an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallMode {
    /// The app replaces itself.
    SelfUpdate,
    /// It would, but cannot write where it is.
    ReadOnly,
    /// A `.deb`, an `.rpm` or a build run by hand.
    PackageManager,
}

/// How `target` ([`swap_target`]) can be replaced: the app and the folder
/// that holds it, both the person's to write. Asked, never tried.
pub fn install_mode(target: Option<&Path>) -> InstallMode {
    match target {
        None => InstallMode::PackageManager,
        Some(target) if writable(target) && target.parent().is_some_and(writable) => InstallMode::SelfUpdate,
        Some(_) => InstallMode::ReadOnly,
    }
}

#[cfg(unix)]
pub(crate) fn writable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    // SAFETY: `path` is a NUL-terminated string that outlives the call.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(windows)]
pub(crate) fn writable(path: &Path) -> bool {
    crate::win_os::may_change(path)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Nothing newer is known.
    #[default]
    Idle,
    Checking,
    /// A newer build waits to be downloaded.
    Available,
    Downloading,
    Verifying,
    /// Staged: it goes in at the next quit.
    Ready,
    /// Pill quits to put it in, and opens again.
    Restarting,
    Error,
}

/// Where the shell's update stands, as the page is told it. `published_at`
/// and `checked_at` are Unix seconds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdaterState {
    pub current_version: String,
    pub channel: String,
    /// `PILL_RELEASE_CHANNEL` names it: the page cannot change it.
    pub channel_pinned: bool,
    pub install_mode: InstallMode,
    pub phase: Phase,
    /// The newer version `phase` is about.
    pub version: Option<String>,
    pub published_at: Option<u64>,
    pub notes: Option<String>,
    pub bytes_done: Option<u64>,
    pub bytes_total: Option<u64>,
    /// When a look last went through on this channel.
    pub checked_at: Option<u64>,
    /// Why `phase` is `error`; beside another phase, why the last look asked
    /// for found nothing new to say ([`Fault::code`]).
    pub error_code: Option<&'static str>,
    /// When Pill restarts into it by itself, in Unix milliseconds, unless that
    /// is called off first ([`UpdaterService::cancel_restart`]).
    pub restart_at: Option<u64>,
    /// Auto-update asked for that restart, not a person: the hub may take it
    /// back. Never without `restart_at`.
    pub restart_auto: bool,
}

/// The newer build a look found.
#[derive(Clone, Debug)]
struct Offer {
    version: String,
    published_at: u64,
    notes: String,
    artifact: Artifact,
    signed: Signed,
}

/// A manifest as it was fetched, and its signature.
#[derive(Clone, Debug)]
struct Signed {
    manifest: Vec<u8>,
    signature: String,
}

/// A restart into the staged update that comes by itself.
#[derive(Clone, Debug)]
struct Countdown {
    /// Tells it from one before it, whose thread may still wait.
    id: u64,
    version: String,
    /// When, as every screen is told it: Unix milliseconds.
    at: u64,
    began: Instant,
    lasts: Duration,
    /// Auto-update's, not one a person asked for: the hub may take it back.
    auto: bool,
}

impl Countdown {
    /// What is left of it by the first of the two clocks to be there: the
    /// machine's own stands still while it sleeps, and the day's may be set back.
    fn left(&self) -> Duration {
        self.lasts.saturating_sub(self.began.elapsed()).min(Duration::from_millis(self.at.saturating_sub(now_ms())))
    }
}

#[derive(Default)]
struct Inner {
    channel: String,
    pinned: bool,
    phase: Phase,
    /// The version `phase` is about, when no `offer` holds it (a build staged
    /// before this launch).
    version: Option<String>,
    offer: Option<Offer>,
    done: Option<u64>,
    checked_at: Option<u64>,
    fault: Option<Fault>,
    /// When a look in the background last failed: tried again sooner.
    failed_at: Option<u64>,
    /// Counts what makes work under way stale (a cancel, another channel): a
    /// look or a download that began under an older one changes nothing.
    turn: u64,
    /// Stops the download under way.
    cancel: Arc<AtomicBool>,
    /// The person asked for this update: once it is ready, Pill restarts into it.
    wants_restart: bool,
    countdown: Option<Countdown>,
    /// The version whose download or restart the person called off: nothing
    /// takes it again by itself, until they ask for it.
    put_off: Option<String>,
}

impl Inner {
    /// A download or a restart that nothing else may move.
    fn busy(&self) -> bool {
        matches!(self.phase, Phase::Downloading | Phase::Verifying | Phase::Restarting)
    }

    /// The newer version known, if any.
    fn known(&self) -> Option<String> {
        self.offer.as_ref().map(|offer| offer.version.clone()).or_else(|| self.version.clone())
    }

    /// A look went through at `now`: what the last one found is let go.
    fn looked(&mut self, now: u64) {
        self.checked_at = Some(now);
        self.failed_at = None;
        self.offer = None;
        self.version = None;
    }

    /// The restart to come, while what it was begun for is still what is ready.
    fn counting(&self) -> Option<&Countdown> {
        self.countdown.as_ref().filter(|c| self.phase == Phase::Ready && self.known().as_ref() == Some(&c.version))
    }

    /// Whether the person called off the version known now.
    fn is_put_off(&self) -> bool {
        self.put_off.is_some() && self.put_off == self.known()
    }

    fn at(&mut self, phase: Phase, fault: Option<Fault>) {
        self.phase = phase;
        self.fault = fault;
        // Of nothing that is ready now: another phase, or another version.
        if self.counting().is_none() {
            self.countdown = None;
        }
        if !matches!(phase, Phase::Downloading | Phase::Verifying | Phase::Ready) {
            self.wants_restart = false;
        }
        if !matches!(phase, Phase::Downloading | Phase::Verifying) {
            self.done = None;
        }
    }
}

type Tell = Box<dyn Fn(&UpdaterState) + Send + Sync>;

/// The shell's updater: one for the app, whatever window asks.
pub struct UpdaterService {
    data: PathBuf,
    current: String,
    /// What the swap replaces. Never waits on `inner` while this is held.
    target: Mutex<Option<PathBuf>>,
    source: Source,
    inner: Mutex<Inner>,
    /// Pill is being put somewhere else ([`UpdaterService::hold`]): set and asked with `inner` held.
    held: AtomicBool,
    /// Told each move, in order.
    tell: OnceLock<Tell>,
    /// One look at a time: each reads and writes what is trusted.
    looking: Mutex<()>,
    /// One restart asked at a time: its build is read whole first.
    restarting: Mutex<()>,
    /// Restarts a person asked for that are being decided ([`Asked`]): none of
    /// them is called off any more.
    asked: AtomicUsize,
    looping: AtomicBool,
    relaunch: AtomicBool,
    /// Nothing goes in as Pill ends ([`UpdaterService::stand_down`]).
    stood_down: AtomicBool,
    /// Pill could not start, and has not since ([`UpdaterService::boot_failed`]).
    boot_failed: AtomicBool,
    /// Counts the restarts that were to come by themselves.
    countdowns: AtomicU64,
    /// Quits Pill once one of them is decided ([`UpdaterService::on_due`]).
    due: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

/// While there is one, the updater neither downloads a build nor restarts Pill for one ([`UpdaterService::hold`]).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub struct Held(Arc<UpdaterService>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.held.store(false, Ordering::SeqCst);
    }
}

/// A restart a person asked for, from the press until it is decided.
struct Asked<'a>(&'a AtomicUsize);

impl<'a> Asked<'a> {
    fn new(asked: &'a AtomicUsize) -> Asked<'a> {
        asked.fetch_add(1, Ordering::SeqCst);
        Asked(asked)
    }
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl UpdaterService {
    pub fn new(data: &Path) -> Arc<UpdaterService> {
        Arc::new(UpdaterService::of(data, current(), swap_target(), Source::default(), std::env::var("PILL_RELEASE_CHANNEL").ok().as_deref()))
    }

    /// One that asks no server, for the tests of what shares its file (`appimage`).
    #[cfg(all(test, target_os = "linux"))]
    pub fn for_tests(data: &Path, current: &str, target: &Path) -> Arc<UpdaterService> {
        Arc::new(UpdaterService::of(data, current, Some(target.to_path_buf()), Source::default(), None))
    }

    fn of(data: &Path, current: &str, target: Option<PathBuf>, source: Source, env: Option<&str>) -> UpdaterService {
        // Before any page can ask for a download: never beside one.
        tidy(data, current);
        let (channel, pinned) = channel_of(data, env);
        let checked_at = last_check(data, &channel);
        UpdaterService {
            data: data.to_path_buf(),
            current: current.to_owned(),
            target: Mutex::new(target),
            source,
            held: AtomicBool::new(false),
            inner: Mutex::new(Inner { channel, pinned, checked_at, ..Inner::default() }),
            tell: OnceLock::new(),
            looking: Mutex::default(),
            restarting: Mutex::default(),
            asked: AtomicUsize::new(0),
            looping: AtomicBool::new(false),
            relaunch: AtomicBool::new(false),
            stood_down: AtomicBool::new(false),
            boot_failed: AtomicBool::new(false),
            countdowns: AtomicU64::new(0),
            due: OnceLock::new(),
        }
    }

    /// Who is told each move. Once: a second is dropped.
    pub fn on_state(&self, tell: impl Fn(&UpdaterState) + Send + Sync + 'static) {
        let _ = self.tell.set(Box::new(tell));
    }

    /// What quits Pill once a restart that comes by itself is decided. Once: a
    /// second is dropped.
    pub fn on_due(&self, leave: impl Fn() + Send + Sync + 'static) {
        let _ = self.due.set(Box::new(leave));
    }

    pub fn state(&self) -> UpdaterState {
        self.said(&lock(&self.inner))
    }

    /// Where it stands, as the hub is told it (`control`), for a `state` told
    /// ([`UpdaterService::on_state`]) or seen ([`UpdaterService::see`]).
    pub fn standing(&self, state: &UpdaterState) -> crate::control::Snapshot {
        crate::control::Snapshot::of(state, self.unproven(), self.held.load(Ordering::SeqCst), now_ms())
    }

    /// `look` at the state now, in turn with the moves told: what it does with
    /// it never lands after that of a newer one.
    pub fn see(&self, look: impl FnOnce(&UpdaterState)) {
        let inner = lock(&self.inner);
        look(&self.said(&inner));
    }

    fn target(&self) -> Option<PathBuf> {
        lock(&self.target).clone()
    }

    /// [`UpdaterService::quitting`] as the process `pid` ends, for the same tests.
    #[cfg(all(test, target_os = "linux"))]
    pub fn quitting_after(&self, pid: u32, reopen: bool) -> Option<std::process::Child> {
        self.quitting_as(pid, reopen)
    }

    /// Whether [`UpdaterService::hold`] is taken, for the same tests: asked
    /// from within [`UpdaterService::on_state`] too, where `hold` would wait for good.
    #[cfg(all(test, target_os = "linux"))]
    pub fn is_held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }

    /// What it swaps now, for the tests of what shares its file (`appimage`).
    #[cfg(all(test, target_os = "linux"))]
    pub fn swaps(&self) -> Option<PathBuf> {
        self.target()
    }

    /// Swaps `target` from now on: the file Pill opens from next, once it is
    /// added to Applications. What was staged for the one before goes in there.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn set_target(&self, target: PathBuf) {
        let inner = lock(&self.inner);
        if self.target().as_ref() == Some(&target) {
            return;
        }
        *lock(&self.target) = Some(target);
        self.told(&inner);
    }

    /// Keeps the updater from starting a download or a restart until what this
    /// answers is dropped. None while it has one under way, or is held already:
    /// of the two that move Pill's own file, one runs at a time.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn hold(self: &Arc<Self>) -> Option<Held> {
        let mut inner = lock(&self.inner);
        if inner.busy() || self.held.swap(true, Ordering::SeqCst) {
            return None;
        }
        // A restart to come waits for this too: a person's comes again once it is over ([`UpdaterService::ripen`]).
        if let Some(countdown) = inner.countdown.take() {
            inner.wants_restart = !countdown.auto;
            self.told(&inner);
        }
        Some(Held(self.clone()))
    }

    fn said(&self, inner: &Inner) -> UpdaterState {
        let offer = inner.offer.as_ref();
        let moving = matches!(inner.phase, Phase::Downloading | Phase::Verifying);
        UpdaterState {
            current_version: self.current.clone(),
            channel: inner.channel.clone(),
            channel_pinned: inner.pinned,
            install_mode: install_mode(self.target().as_deref()),
            phase: inner.phase,
            version: inner.known(),
            published_at: offer.map(|o| o.published_at).filter(|at| *at > 0),
            notes: offer.map(|o| o.notes.clone()).filter(|notes| !notes.is_empty()),
            bytes_done: inner.done.filter(|_| moving),
            bytes_total: offer.map(|o| o.artifact.size),
            checked_at: inner.checked_at,
            error_code: inner.fault.map(Fault::code),
            restart_at: inner.counting().map(|c| c.at),
            restart_auto: inner.counting().is_some_and(|c| c.auto),
        }
    }

    /// Tells the page, with `inner` still held: two moves are heard in the
    /// order they were made.
    fn told(&self, inner: &Inner) -> UpdaterState {
        let state = self.said(inner);
        if let Some(tell) = self.tell.get() {
            tell(&state);
        }
        state
    }

    fn log(&self, line: &str) {
        crate::hub::say(&self.data, &format!("shell update: {line}"));
    }

    /// Once Pill has come up: what is staged already is offered at once, then
    /// the release server is looked at, and again as [`EVERY`] says. Called
    /// again, nothing. With `PILL_HUB_RELEASE_CHECK_MS=0` nothing is fetched
    /// unless the person asks.
    pub fn start(self: &Arc<Self>) {
        self.start_with(background_checks_disabled(std::env::var(RELEASE_CHECK_MS_ENV).ok().as_deref()));
    }

    fn start_with(self: &Arc<Self>, checks_off: bool) {
        self.boot_failed.store(false, Ordering::SeqCst);
        if self.looping.swap(true, Ordering::SeqCst) {
            return;
        }
        let service = self.clone();
        std::thread::spawn(move || {
            service.take_staged();
            if checks_off {
                return;
            }
            service.look(false);
            loop {
                std::thread::sleep(POLL);
                let (last, failed) = {
                    let inner = lock(&service.inner);
                    (inner.checked_at, inner.failed_at)
                };
                if look_due(last, failed, now_secs()) {
                    service.look(false);
                }
            }
        });
    }

    /// The newest build staged for `channel` that `takes` says yes to, where
    /// this install can put it in. Its manifest is held to the channel's root
    /// as it is trusted now: with that unreadable, nothing staged is used.
    fn held(&self, channel: &str, takes: impl Fn(&Version) -> bool) -> Option<Staged> {
        if install_mode(self.target().as_deref()) != InstallMode::SelfUpdate {
            return None;
        }
        match self.source.trust(&folder(&self.data).join("trust.json"), channel) {
            Ok(state) => staged(&self.data, channel, &self.current, &state, self.source.mode(), this_os(), this_arch(), takes),
            Err(err) => {
                self.log(&format!("no staged build is used: {err}"));
                None
            }
        }
    }

    /// The build of exactly `version` staged for `channel`: what the page
    /// named, never another that lies beside it.
    fn held_as(&self, channel: &str, version: &str) -> Option<Staged> {
        let named = Version::parse(version).ok()?;
        self.held(channel, |v| *v == named)
    }

    /// Whether this is a new version that has not proved itself yet: the one
    /// before it is still kept, and nothing may take its place.
    fn unproven(&self) -> bool {
        self.target().is_some_and(|target| on_probation(&target).is_some())
    }

    /// A build staged before (by an earlier launch, or before a change of
    /// channel and back): ready at once, checked again. One the swap could not
    /// put in place says so, once, and so does one the swap itself refused and
    /// dropped. The note either left goes only once that is said: where the
    /// page has moved on by itself meanwhile, the next launch says it.
    fn take_staged(&self) {
        let (channel, turn) = {
            let inner = lock(&self.inner);
            (inner.channel.clone(), inner.turn)
        };
        let refused = folder(&self.data).join(SWAP_REFUSED);
        let (version, failed) = match self.held(&channel, |_| true) {
            Some(build) => {
                let failed = build.file.with_file_name(SWAP_FAILED);
                (build.version, failed.exists().then_some(failed))
            }
            None => {
                let dropped = std::fs::read_to_string(&refused).ok().map(|said| said.trim().to_owned());
                let newer = |said: &String| matches!((Version::parse(said), Version::parse(&self.current)), (Ok(v), Ok(own)) if v > own);
                let Some(version) = dropped.filter(newer) else {
                    // Of a version this one is at or past: nothing to say any more.
                    let _ = std::fs::remove_file(&refused);
                    return;
                };
                (version, Some(refused.clone()))
            }
        };
        let mut inner = lock(&self.inner);
        if inner.turn != turn || !matches!(inner.phase, Phase::Idle | Phase::Checking) {
            return;
        }
        inner.version = Some(version);
        if failed.is_some() {
            inner.at(Phase::Error, Some(Fault::SwapFailed));
        } else {
            inner.at(Phase::Ready, None);
        }
        self.told(&inner);
        // Said now; and a build in hand leaves nothing to say of one dropped before it.
        for note in failed.iter().chain([&refused]) {
            let _ = std::fs::remove_file(note);
        }
    }

    /// The person asked to look now, on `channel` when they named one.
    pub fn check(&self, channel: Option<&str>) -> Result<UpdaterState, String> {
        if let Some(channel) = channel {
            self.set_channel(channel)?;
        }
        Ok(self.look(true))
    }

    /// Looks at the channel's manifest. Asked for, the page hears that it looks
    /// and why it could not; in the background, only what it found. Never while a
    /// build downloads or Pill restarts.
    fn look(&self, asked: bool) -> UpdaterState {
        let _one = lock(&self.looking);
        let (channel, turn, was, was_fault, knew) = {
            let mut inner = lock(&self.inner);
            if inner.busy() {
                return self.said(&inner);
            }
            let (was, was_fault, knew) = (inner.phase, inner.fault, inner.known());
            // With an update known, its section stays as it is while the page says it looks.
            if asked && knew.is_none() {
                inner.at(Phase::Checking, None);
                self.told(&inner);
            }
            (inner.channel.clone(), inner.turn, was, was_fault, knew)
        };
        let now = now_secs();
        let looked = self.fetch_manifest(&channel, now);
        // What is staged that the channel still stands by: the release it names, or, where that has no build for this
        // system, the newest before it. Read whole with nothing held, and not again while it is known to be ready: a
        // build is hundreds of megabytes, and its digest is read once more before it goes in.
        let held = match &looked {
            Ok((manifest, decision, _)) => {
                let newest = Version::parse(&manifest.version).ok();
                let exact = matches!(decision, Decision::Stage(_));
                let stands = |v: &Version| newest.as_ref().is_some_and(|newest| if exact { v == newest } else { v <= newest });
                match &knew {
                    Some(knew) if was == Phase::Ready && Version::parse(knew).is_ok_and(|v| stands(&v)) => Some(knew.clone()),
                    _ => self.held(&channel, stands).map(|build| build.version),
                }
            }
            Err(_) => None,
        };
        let mut inner = lock(&self.inner);
        if inner.turn != turn || inner.busy() {
            return self.said(&inner);
        }
        match looked {
            Ok((manifest, decision, signed)) => {
                inner.looked(now);
                // A release taken back: what is staged past the one the channel names now is let go, never put in.
                self.unstage(&channel, |v| Version::parse(&manifest.version).is_ok_and(|newest| *v > newest));
                match decision {
                    Decision::Stage(artifact) => {
                        // What will go wrong again by itself stays said until the person tries it; a download the network cut
                        // short is offered again. Tried while this looked (Retry), it stands as that left it.
                        let stuck = matches!(was_fault, Some(Fault::VerifyFailed | Fault::NoSpace | Fault::SwapFailed));
                        let still = was == Phase::Error && inner.phase == Phase::Error;
                        let fault = was_fault.filter(|_| stuck && !asked && still && knew.as_deref() == Some(manifest.version.as_str()));
                        let ready = held.as_deref() == Some(manifest.version.as_str());
                        inner.offer = Some(Offer { version: manifest.version, published_at: manifest.published_at, notes: manifest.notes, artifact, signed });
                        inner.at(if fault.is_some() { Phase::Error } else if ready { Phase::Ready } else { Phase::Available }, fault);
                    }
                    // The newest has no build for this system: the one staged before it still goes in at the next quit.
                    Decision::NoArtifact { .. } if held.is_some() => {
                        inner.version = held;
                        inner.at(Phase::Ready, None);
                    }
                    Decision::NoArtifact { version } => {
                        inner.version = Some(version);
                        inner.at(Phase::Idle, Some(Fault::NoDesktopBuild));
                    }
                    Decision::UpToDate => inner.at(Phase::Idle, None),
                }
            }
            // The channel's newest is older than this app (back on Stable from Redpill): nothing to take, nothing wrong.
            Err(failure) if failure.fault == Fault::Downgrade => {
                let _ = keep_private(&folder(&self.data).join(last_check_file(&channel)), format!("{now}\n").as_bytes());
                inner.looked(now);
                // Signed, and older than this app: whatever is staged past this app was taken back with it.
                self.unstage(&channel, |_| true);
                inner.at(Phase::Idle, Some(Fault::Downgrade));
            }
            Err(failure) => {
                self.log(&failure.said);
                inner.failed_at = Some(now);
                if asked {
                    // What was known still holds. With nothing known, the failure is all there is to say.
                    let (phase, fault) = match was {
                        _ if inner.phase == Phase::Ready => (Phase::Ready, failure.fault),
                        Phase::Available | Phase::Ready => (was, failure.fault),
                        Phase::Error if knew.is_some() => (was, was_fault.unwrap_or(failure.fault)),
                        // Known, and nothing for this system in it.
                        Phase::Idle if knew.is_some() => (was, failure.fault),
                        _ => (Phase::Error, failure.fault),
                    };
                    inner.at(phase, Some(fault));
                }
            }
        }
        self.told(&inner)
    }

    /// The manifest, checked against what is trusted, which it then moves on.
    /// `last-check` is written only once all of that went through: a look
    /// that failed is no look.
    fn fetch_manifest(&self, channel: &str, now: u64) -> Result<(Manifest, Decision, Signed), Failure> {
        let dir = private_folder(&self.data)?;
        let state_path = dir.join("trust.json");
        let mut state = self.source.trust(&state_path, channel).map_err(|err| Failure::refused(&err))?;
        let url = self.source.channel_url(channel);
        let bytes = self.source.get(&url, MANIFEST_MAX)?;
        let signature = String::from_utf8(self.source.get(&format!("{url}.sig"), MANIFEST_MAX)?).map_err(|_| Failure::new(Fault::SignatureInvalid, "the signature is not text"))?;
        let (manifest, decision) = decide(&state, channel, &bytes, &signature, now, &self.current, this_os(), this_arch()).map_err(|err| Failure::refused(&err))?;
        state.accept(&manifest, &bytes);
        state.save(&state_path).map_err(|err| Failure::refused(&err))?;
        keep_private(&dir.join(last_check_file(channel)), format!("{now}\n").as_bytes()).map_err(|err| Failure::refused(&err))?;
        Ok((manifest, decision, Signed { manifest: bytes, signature }))
    }

    /// The code an update is refused with, where this install cannot take one.
    fn takes_updates(&self) -> Result<(), String> {
        match install_mode(self.target().as_deref()) {
            InstallMode::SelfUpdate => Ok(()),
            InstallMode::ReadOnly => Err(Fault::ReadOnly.code().into()),
            InstallMode::PackageManager => Err(Fault::PackageManager.code().into()),
        }
    }

    /// Begins the download of the build found, in the background: asked again
    /// while it goes on, it goes on. The code it is refused with, where this
    /// install cannot take it.
    ///
    /// `auto_restart`: a person asked for the update, here or on another
    /// screen, so Pill restarts into it by itself [`AUTO_RESTART_DELAY_MS`]
    /// after it is ready. Without, it is had ahead of time and waits there:
    /// refused ([`PUT_OFF`]) for a version the person called off.
    pub fn download(self: &Arc<Self>, auto_restart: bool) -> Result<UpdaterState, String> {
        self.takes_updates()?;
        {
            let mut inner = lock(&self.inner);
            if auto_restart {
                inner.put_off = None;
            } else if matches!(inner.phase, Phase::Available | Phase::Error) && inner.is_put_off() {
                return Err(PUT_OFF.into());
            }
        }
        if let Some(state) = self.again_from_disk(auto_restart) {
            return Ok(state);
        }
        let mut inner = lock(&self.inner);
        if inner.busy() || inner.phase == Phase::Ready {
            if auto_restart && inner.phase != Phase::Restarting {
                match inner.countdown.as_mut() {
                    // It is the person's from now on, and the hub is told so.
                    Some(countdown) => {
                        if std::mem::take(&mut countdown.auto) {
                            return Ok(self.told(&inner));
                        }
                    }
                    None => {
                        inner.wants_restart = true;
                        if self.count_if_wanted(&mut inner) {
                            return Ok(self.told(&inner));
                        }
                    }
                }
            }
            return Ok(self.said(&inner));
        }
        if self.held.load(Ordering::SeqCst) {
            return Err(BUSY.into());
        }
        // Nothing to download (up to date, no build for this system, a look that failed): as it is said. Answered from
        // `inner` itself, still held here: `state` would wait on it for good.
        let Some(offer) = inner.offer.clone() else { return Ok(self.said(&inner)) };
        inner.turn += 1;
        inner.cancel = Arc::default();
        inner.at(Phase::Downloading, None);
        inner.done = Some(0);
        inner.wants_restart = auto_restart;
        let (channel, turn, cancel) = (inner.channel.clone(), inner.turn, inner.cancel.clone());
        let state = self.told(&inner);
        drop(inner);
        let service = self.clone();
        std::thread::spawn(move || service.fetch_build(&channel, &offer, turn, &cancel));
        Ok(state)
    }

    /// Tried again, a build known from the disk alone (its swap failed, or it
    /// was not what had been checked, and no look has gone through since): it
    /// is ready again where it is whole. Where it is not, the channel is
    /// looked at for one to download in its place; with none found, why stays
    /// said. None: there is an offer to download, or nothing to try again.
    fn again_from_disk(self: &Arc<Self>, auto_restart: bool) -> Option<UpdaterState> {
        let (channel, turn, version) = {
            let inner = lock(&self.inner);
            let version = inner.version.clone().filter(|_| inner.phase == Phase::Error && inner.offer.is_none())?;
            (inner.channel.clone(), inner.turn, version)
        };
        let whole = self.held_as(&channel, &version).is_some();
        if !whole {
            self.look(true);
        }
        let mut inner = lock(&self.inner);
        if inner.turn != turn || inner.phase != Phase::Error || inner.offer.is_some() {
            return None;
        }
        if whole {
            inner.at(Phase::Ready, None);
            inner.wants_restart = auto_restart;
            self.count_if_wanted(&mut inner);
        } else {
            inner.at(Phase::Error, Some(Fault::VerifyFailed));
        }
        Some(self.told(&inner))
    }

    fn fetch_build(self: &Arc<Self>, channel: &str, offer: &Offer, turn: u64, cancel: &AtomicBool) {
        let at = folder(&self.data).join(&offer.version);
        // A part of its own: one cancelled a moment ago may still hold its.
        let part = at.join(format!("{}.{turn}.part", offer.artifact.name));
        let fetched = self.fetch_part(&at, &part, channel, offer, turn, cancel);
        // Kept, it was renamed: only a part no one will use is still here.
        let _ = std::fs::remove_file(&part);
        let mut inner = lock(&self.inner);
        if inner.turn != turn {
            return;
        }
        match fetched {
            Ok(()) => {
                inner.at(Phase::Ready, None);
                self.count_if_wanted(&mut inner);
                self.told(&inner);
                drop(inner);
                self.drop_older(channel, &offer.version);
            }
            Err(failure) => {
                self.log(&failure.said);
                inner.at(Phase::Error, Some(failure.fault));
                self.told(&inner);
            }
        }
    }

    /// Holds the build to its provenance ([`slsa::attest`]), had from beside
    /// it: the bundle that proves it, to be kept with it. A newer Sigstore
    /// root it came with is trusted from now on. None: there is none to have,
    /// or it goes on without ([`slsa::Mode::Warn`]), and the log says why.
    fn provenance(&self, channel: &str, offer: &Offer) -> Result<Option<Vec<u8>>, Failure> {
        let refused = |err| Failure::refused(&err);
        let path = folder(&self.data).join("trust.json");
        let trust = self.source.trust(&path, channel).map_err(refused)?;
        let manifest = Manifest::parse(&offer.signed.manifest).map_err(refused)?;
        let folders = slsa::folders([self.source.release_folder(&offer.version)], &offer.artifact);
        let fetch = |url: &str| self.source.get(url, slsa::MOST).map_err(|failure| failure.said);
        match slsa::attest_blocking(&trust, &manifest, &offer.artifact, &folders, self.source.mode(), fetch).map_err(refused)? {
            Verdict::Exempt => Ok(None),
            Verdict::Unproven(err) => {
                self.log(&format!("{} is taken on its signature alone: {err} [{}]", offer.version, err.code()));
                Ok(None)
            }
            Verdict::Attested(evidence) => {
                // Read again with no look under way, which moves it on too.
                let _one = lock(&self.looking);
                let mut trust = self.source.trust(&path, channel).map_err(refused)?;
                if evidence.adopt(&mut trust).map_err(refused)? {
                    trust.save(&path).map_err(refused)?;
                }
                Ok(Some(evidence.bundle))
            }
        }
    }

    /// The build, had from where the manifest says (its mirrors after),
    /// checked, and staged. Nothing is staged once its turn has passed.
    fn fetch_part(&self, at: &Path, part: &Path, channel: &str, offer: &Offer, turn: u64, cancel: &AtomicBool) -> Result<(), Failure> {
        let artifact = &offer.artifact;
        private_folder(&self.data)?;
        private(at)?;
        let bundle = self.provenance(channel, offer)?;
        let file = at.join(&artifact.name);
        if file.exists() {
            self.progress(turn, Phase::Verifying, artifact.size);
        }
        if verify_file(&file, artifact).is_err() {
            let mut last = Failure::new(Fault::FetchFailed, "no place to download it from");
            let mut got = false;
            for url in std::iter::once(&artifact.url).chain(artifact.mirrors.iter()) {
                match self.fetch_checked(url, part, artifact, turn, cancel) {
                    Ok(()) => {
                        got = true;
                        break;
                    }
                    // Another place gives neither room nor a change of mind.
                    Err(failure) if matches!(failure.fault, Fault::Cancelled | Fault::NoSpace) => return Err(failure),
                    // Bytes that came and were wrong are said before a mirror that was away.
                    Err(failure) if last.fault != Fault::VerifyFailed => last = failure,
                    Err(_) => {}
                }
            }
            if !got {
                return Err(last);
            }
        }
        // Held, so a cancel is before all of this or after it.
        let inner = lock(&self.inner);
        if inner.turn != turn || cancel.load(Ordering::SeqCst) {
            return Err(Failure::new(Fault::Cancelled, "cancelled"));
        }
        if part.exists() {
            std::fs::rename(part, &file).map_err(|err| Failure::disk(&file, &err))?;
        }
        say_staged(at, channel, artifact, &offer.version, &offer.signed, bundle.as_deref()).map_err(|err| Failure::refused(&err))
    }

    fn fetch_checked(&self, url: &str, part: &Path, artifact: &Artifact, turn: u64, cancel: &AtomicBool) -> Result<(), Failure> {
        let mut last: Option<Instant> = None;
        let mut told = |done: u64| {
            let whole = done == artifact.size;
            if whole || last.is_none_or(|at| at.elapsed() >= TELL_EVERY) {
                last = Some(Instant::now());
                self.progress(turn, Phase::Downloading, done);
            }
        };
        told(0);
        self.source.download(url, part, artifact.size, cancel, &mut told)?;
        self.progress(turn, Phase::Verifying, artifact.size);
        verify_file(part, artifact).map_err(|err| Failure::refused(&err))
    }

    fn progress(&self, turn: u64, phase: Phase, done: u64) {
        let mut inner = lock(&self.inner);
        if inner.turn == turn && inner.busy() {
            inner.phase = phase;
            inner.done = Some(done);
            self.told(&inner);
        }
    }

    /// Stops the download, at once for the page: what it had written goes as
    /// the download sees it.
    pub fn cancel(&self) -> UpdaterState {
        let mut inner = lock(&self.inner);
        if !matches!(inner.phase, Phase::Downloading | Phase::Verifying) {
            return self.said(&inner);
        }
        inner.cancel.store(true, Ordering::SeqCst);
        inner.turn += 1;
        inner.put_off = inner.known();
        inner.at(Phase::Available, None);
        self.told(&inner)
    }

    /// Follows `channel` from now on, across launches. A name this build has
    /// no root for is refused; one the environment pins stays.
    pub fn set_channel(&self, channel: &str) -> Result<UpdaterState, String> {
        if !pill_release::keys::CHANNELS.contains(&channel) {
            return Err("unknown_channel".into());
        }
        let channel = channel.to_owned();
        {
            let mut inner = lock(&self.inner);
            if inner.pinned || inner.channel == channel || inner.phase == Phase::Restarting {
                return Ok(self.said(&inner));
            }
            let kept = private_folder(&self.data).and_then(|dir| keep_private(&dir.join(CHANNEL_FILE), format!("{channel}\n").as_bytes()).map_err(|err| Failure::refused(&err)));
            kept.map_err(|failure| {
                self.log(&format!("the channel was not kept: {}", failure.said));
                "not kept".to_owned()
            })?;
            inner.cancel.store(true, Ordering::SeqCst);
            *inner = Inner { checked_at: last_check(&self.data, &channel), channel, turn: inner.turn + 1, put_off: inner.put_off.take(), ..Inner::default() };
            self.told(&inner);
        }
        self.take_staged();
        Ok(self.state())
    }

    /// Before Pill quits to put the staged build in: its manifest's signature
    /// and its digest checked again now. `true` when Pill is to quit; else why not is in the state, or the
    /// code this install refuses it with. Refused ([`UNPROVEN`]) while this
    /// version is itself on probation: the swap would drop the one it goes
    /// back to. One that was to come by itself waits no longer.
    pub fn ready_to_restart(&self) -> Result<(UpdaterState, bool), String> {
        self.restart_into(None)
    }

    /// [`UpdaterService::ready_to_restart`]; `due`: only while the countdown
    /// of that id still stands, asked again once the build has been read, so
    /// one called off meanwhile stays off.
    fn restart_into(&self, due: Option<u64>) -> Result<(UpdaterState, bool), String> {
        let stands = |inner: &Inner| due.is_none_or(|id| inner.counting().is_some_and(|c| c.id == id));
        // From the press on: a Cancel that lands while the build is read is told that it is too late, never that it went.
        let _asked = due.is_none().then(|| Asked::new(&self.asked));
        let _one = lock(&self.restarting);
        self.takes_updates()?;
        if self.unproven() {
            return Err(UNPROVEN.into());
        }
        let (channel, turn, version) = {
            let inner = lock(&self.inner);
            let Some(version) = inner.known().filter(|_| inner.phase == Phase::Ready && stands(&inner)) else {
                return Ok((self.said(&inner), false));
            };
            (inner.channel.clone(), inner.turn, version)
        };
        let whole = self.held_as(&channel, &version).is_some();
        let mut inner = lock(&self.inner);
        if inner.turn != turn || inner.phase != Phase::Ready || !stands(&inner) {
            return Ok((self.said(&inner), false));
        }
        if self.held.load(Ordering::SeqCst) {
            return Err(BUSY.into());
        }
        if !whole {
            self.log("the staged build is gone, or is not the one that was checked");
            inner.at(Phase::Error, Some(Fault::VerifyFailed));
            return Ok((self.told(&inner), false));
        }
        inner.at(Phase::Restarting, None);
        self.relaunch.store(true, Ordering::SeqCst);
        Ok((self.told(&inner), true))
    }

    /// Begins the countdown of an update that was asked for, once it is ready
    /// and a restart would put it in: whether it did. Not yet, it is begun
    /// when that holds ([`UpdaterService::ripen`]).
    fn count_if_wanted(self: &Arc<Self>, inner: &mut Inner) -> bool {
        let now = inner.wants_restart && inner.phase == Phase::Ready && !self.held.load(Ordering::SeqCst) && self.takes_updates().is_ok() && !self.unproven();
        if now {
            self.count_down(inner, Duration::from_millis(AUTO_RESTART_DELAY_MS), false);
        }
        now
    }

    /// Looks again at an update asked for that could not go in as it came:
    /// this version has proved itself since, or Pill is where it was moved to.
    pub fn ripen(self: &Arc<Self>) {
        let mut inner = lock(&self.inner);
        if self.count_if_wanted(&mut inner) {
            self.told(&inner);
        }
    }

    fn count_down(self: &Arc<Self>, inner: &mut Inner, lasts: Duration, auto: bool) {
        let Some(version) = inner.known() else { return };
        let id = self.countdowns.fetch_add(1, Ordering::SeqCst) + 1;
        let at = now_ms() + lasts.as_millis() as u64;
        self.log(&format!("Pill restarts into {version} in {} s", lasts.as_secs()));
        inner.wants_restart = false;
        inner.countdown = Some(Countdown { id, version, at, began: Instant::now(), lasts, auto });
        // Its own thread, never a page's timer: no window need be open.
        let service = Arc::downgrade(self);
        std::thread::spawn(move || loop {
            let Some(service) = service.upgrade() else { return };
            let left = lock(&service.inner).counting().filter(|c| c.id == id).map(Countdown::left);
            match left {
                None => return,
                Some(left) if left.is_zero() => return service.restart_due(id),
                Some(left) => {
                    drop(service);
                    std::thread::sleep(left.min(COUNT_EVERY));
                }
            }
        });
    }

    /// The countdown `id` has run out: Pill restarts, checked first as a press
    /// of Restart is. Where it cannot, the update waits as one not counted.
    fn restart_due(&self, id: u64) {
        if let Ok((_, true)) = self.restart_into(Some(id)) {
            if let Some(leave) = self.due.get() {
                leave();
            }
            return;
        }
        let mut inner = lock(&self.inner);
        if inner.countdown.as_ref().is_some_and(|c| c.id == id) {
            inner.countdown = None;
            self.log("Pill did not restart by itself");
            self.told(&inner);
        }
    }

    /// Pill restarts into the staged update by itself in `delay_ms`; one that
    /// is to come already comes when it was to. `auto`: auto-update asks, not
    /// a person: refused ([`PUT_OFF`]) for a version the person called off.
    /// Answers as [`UpdaterService::ready_to_restart`] does.
    pub fn schedule_restart(self: &Arc<Self>, delay_ms: u64, auto: bool) -> Result<(UpdaterState, bool), String> {
        self.takes_updates()?;
        if self.unproven() {
            return Err(UNPROVEN.into());
        }
        let mut inner = lock(&self.inner);
        if inner.phase != Phase::Ready {
            return Ok((self.said(&inner), false));
        }
        if self.held.load(Ordering::SeqCst) {
            return Err(BUSY.into());
        }
        if auto && inner.is_put_off() {
            return Err(PUT_OFF.into());
        }
        if !auto {
            inner.put_off = None;
        }
        if inner.counting().is_some() {
            // A person's from now on, and the hub is told so.
            if !auto && inner.countdown.as_mut().is_some_and(|c| std::mem::take(&mut c.auto)) {
                return Ok((self.told(&inner), true));
            }
            return Ok((self.said(&inner), true));
        }
        self.count_down(&mut inner, Duration::from_millis(delay_ms.min(DELAY_MOST_MS)), auto);
        Ok((self.told(&inner), true))
    }

    /// Calls off the restart that was to come by itself, for this version for
    /// good: the update stays ready, and goes in at a quit or a press of
    /// Restart. `auto`: auto-update takes back its own alone (a thread began
    /// to run, or it was turned off), and may ask again. `false` once Pill is
    /// restarting, or a person's Restart is being decided: too late.
    pub fn cancel_restart(&self, auto: bool) -> (UpdaterState, bool) {
        let mut inner = lock(&self.inner);
        if inner.phase == Phase::Restarting || self.asked.load(Ordering::SeqCst) > 0 {
            return (self.said(&inner), false);
        }
        if auto && !inner.countdown.as_ref().is_some_and(|c| c.auto) {
            return (self.said(&inner), true);
        }
        if !auto {
            // Only one in hand is put off: a newer one found meanwhile was never this one.
            if matches!(inner.phase, Phase::Downloading | Phase::Verifying | Phase::Ready) {
                inner.put_off = inner.known();
            }
            inner.wants_restart = false;
        }
        if inner.countdown.take().is_none() {
            return (self.said(&inner), true);
        }
        self.log(if auto { "auto-update took its restart back" } else { "the restart was called off" });
        (self.told(&inner), true)
    }

    /// The version before is put back and opened as this one ends
    /// (`main.rs`, `put_back`): nothing is swapped in under it.
    pub fn stand_down(&self) {
        self.stood_down.store(true, Ordering::SeqCst);
    }

    /// Pill could not start, and says so in a window with no word of updates:
    /// the build an earlier launch staged goes in as it quits, for it may be
    /// what mends it. So does one whose swap failed before, which only the page
    /// that is not there could try again. Until Pill has started
    /// ([`UpdaterService::start`]); nothing, once it had.
    pub fn boot_failed(&self) {
        if !self.looping.load(Ordering::SeqCst) {
            self.boot_failed.store(true, Ordering::SeqCst);
        }
    }

    /// Whether Pill opens again after this quit, for the update.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn reopens(&self) -> bool {
        self.relaunch.load(Ordering::SeqCst) && !self.stood_down.load(Ordering::SeqCst)
    }

    /// As Pill ends: the staged build goes in, and Pill opens again when that
    /// is what the quit was for, unless `reopen` is false: another helper opens
    /// it, once the one this answers has ended.
    pub fn quitting(&self, reopen: bool) -> Option<std::process::Child> {
        self.quitting_as(std::process::id(), reopen)
    }

    /// [`UpdaterService::quitting`], for the process `pid` to end. Exactly the
    /// version said to be ready goes in: never one a newer look has passed by
    /// or taken back, whatever else is on the disk. Where Pill never started,
    /// nothing was said and nothing looked: the newest staged does
    /// ([`UpdaterService::boot_failed`]).
    fn quitting_as(&self, pid: u32, reopen: bool) -> Option<std::process::Child> {
        if self.stood_down.load(Ordering::SeqCst) {
            return None;
        }
        let (channel, version) = {
            let inner = lock(&self.inner);
            (inner.channel.clone(), inner.known().filter(|_| matches!(inner.phase, Phase::Ready | Phase::Restarting)))
        };
        let relaunch = reopen && self.relaunch.load(Ordering::SeqCst);
        let build = match version {
            _ if self.unproven() => None,
            Some(version) => self.held_as(&channel, &version),
            None if self.boot_failed.load(Ordering::SeqCst) => self.held(&channel, |_| true),
            None => None,
        };
        apply_on_quit(&self.data, &self.current, build, self.target().as_deref(), |target| self.source.requirement(target), relaunch, pid)
    }

    /// Lets go of what an update before this one staged on `channel`: only
    /// the newest goes in.
    fn drop_older(&self, channel: &str, version: &str) {
        if let Ok(newest) = Version::parse(version) {
            self.unstage(channel, |v| *v < newest);
        }
    }

    /// Lets go of the builds staged for `channel` that `gone` says yes to.
    fn unstage(&self, channel: &str, gone: impl Fn(&Version) -> bool) {
        for entry in std::fs::read_dir(folder(&self.data)).into_iter().flatten().flatten() {
            let of_channel = staged_for(&entry.path()).as_deref() == Some(channel);
            let version = entry.file_name().to_str().and_then(|name| Version::parse(name).ok());
            if of_channel && version.is_some_and(|v| gone(&v)) {
                // No longer staged first, whatever becomes of the rest.
                let _ = std::fs::remove_file(entry.path().join(READY_FILE));
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// Why a restart is refused while this version has not proved itself. No
/// [`Fault`]: nothing is wrong with the update, which is as ready as before.
pub const UNPROVEN: &str = "settling";

/// Why a download or a restart is refused while Pill is added to Applications,
/// and that while one of these goes on. No [`Fault`] either.
pub const BUSY: &str = "busy";

/// Why nothing takes a version by itself: the person stopped its download, or
/// called its restart off. No [`Fault`] either.
pub const PUT_OFF: &str = "put_off";

/// How long an update that was asked for waits, once it is ready, before Pill
/// restarts into it: time to call it off.
pub const AUTO_RESTART_DELAY_MS: u64 = 30_000;
/// The longest a restart may be set ahead.
const DELAY_MOST_MS: u64 = 10 * 60_000;
/// How often a countdown looks at the clock.
const COUNT_EVERY: Duration = Duration::from_millis(250);

/// What earlier updates left behind: builds this version is at or past, and
/// downloads cut short.
fn tidy(data: &Path, current: &str) {
    let Ok(entries) = std::fs::read_dir(folder(data)) else { return };
    let Ok(own) = Version::parse(current) else { return };
    // A folder itself, never a link to one: as `staged`.
    for entry in entries.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())) {
        let past = entry.file_name().to_str().and_then(|name| Version::parse(name).ok()).is_some_and(|v| v <= own);
        if past {
            let _ = std::fs::remove_dir_all(entry.path());
            continue;
        }
        for file in std::fs::read_dir(entry.path()).into_iter().flatten().flatten() {
            if file.path().extension().is_some_and(|e| e == "part") {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

/// Whether the background loop looks now: as [`due`], or, after a look that
/// failed since, [`RETRY_ON_ERROR_SECS`] later.
fn look_due(last: Option<u64>, failed: Option<u64>, now: u64) -> bool {
    match failed {
        Some(failed) => now < failed || now - failed >= RETRY_ON_ERROR_SECS,
        None => due(last, now),
    }
}

/// Where the channel the person picked is kept, under [`folder`].
const CHANNEL_FILE: &str = "channel";

/// The channel followed, and whether the environment pins it: `env`
/// (`PILL_RELEASE_CHANNEL`) as it is, though this build has no root for it
/// (then every look is refused, never another channel's taken); else the one
/// kept, else [`DEFAULT_CHANNEL`].
fn channel_of(data: &Path, env: Option<&str>) -> (String, bool) {
    if let Some(named) = env.map(str::trim).filter(|c| !c.is_empty()) {
        if let Err(err) = channel_from(Some(named)) {
            crate::hub::say(data, &format!("shell update: {err}"));
        }
        return (named.to_owned(), true);
    }
    let kept = std::fs::read_to_string(folder(data).join(CHANNEL_FILE)).ok();
    (channel_from(kept.as_deref()).unwrap_or_else(|_| DEFAULT_CHANNEL.to_owned()), false)
}

/// When a look last went through on `channel`: `last-check` for `stable` (as
/// it always was), `last-check-<channel>` for another.
fn last_check_file(channel: &str) -> String {
    if channel == pill_release::keys::STABLE_CHANNEL {
        "last-check".into()
    } else {
        format!("last-check-{channel}")
    }
}

fn last_check(data: &Path, channel: &str) -> Option<u64> {
    std::fs::read_to_string(folder(data).join(last_check_file(channel))).ok()?.trim().parse().ok()
}

/// Beside a staged build, once it is whole: which channel it was staged for.
const READY_FILE: &str = "ready.json";
/// The signed manifest a staged build came by, kept beside it.
const MANIFEST_FILE: &str = "manifest.json";
const SIGNATURE_FILE: &str = "manifest.json.sig";

/// The channel the build in `at` is staged for, when one is: what is staged
/// before channels were named is `stable`'s.
fn staged_for(at: &Path) -> Option<String> {
    let ready: serde_json::Value = serde_json::from_slice(&std::fs::read(at.join(READY_FILE)).ok()?).ok()?;
    Some(ready["channel"].as_str().unwrap_or(pill_release::keys::STABLE_CHANNEL).to_owned())
}

/// Says of the build in `at` that it is staged for `channel`, and keeps the
/// signed manifest it came by, and its provenance: [`READY_FILE`] last, once the rest is there. A
/// build an earlier shell staged with no manifest gets its own here.
fn say_staged(at: &Path, channel: &str, artifact: &Artifact, version: &str, signed: &Signed, bundle: Option<&[u8]>) -> Result<(), pill_release::Error> {
    if let Some(bundle) = bundle {
        keep_private(&at.join(slsa::BUNDLE), bundle)?;
    }
    keep_private(&at.join(MANIFEST_FILE), &signed.manifest)?;
    keep_private(&at.join(SIGNATURE_FILE), signed.signature.as_bytes())?;
    let ready = serde_json::json!({ "version": version, "channel": channel, "name": artifact.name, "sha256": artifact.sha256, "size": artifact.size });
    keep_private(&at.join(READY_FILE), ready.to_string().as_bytes())
}

/// A staged build, checked and ready to be swapped in.
#[derive(Debug, PartialEq, Eq)]
struct Staged {
    version: String,
    file: PathBuf,
    sha256: String,
}

/// The newest staged build of `channel` past `current`, for this system, that
/// `takes` says yes to, checked again before it is used: the manifest kept
/// beside it is signed by the channel's root as `state` holds it now, and the
/// build is the one that manifest names, byte for byte, and built by the release
/// workflow, as what is kept beside it proves (to warn, `mode`, one kept with
/// nothing to prove it is used all the same: that was said when it was staged).
/// What `ready.json` says
/// only finds them. A build staged for another channel (before a switch of
/// tracks) is never swapped in, nor is one with no manifest (a shell before
/// this one staged it; downloaded again, it is found whole and gets one).
#[allow(clippy::too_many_arguments)]
fn staged(data: &Path, channel: &str, current: &str, state: &TrustState, mode: slsa::Mode, os: &str, arch: &str, takes: impl Fn(&Version) -> bool) -> Option<Staged> {
    let own = Version::parse(current).ok();
    let mut found: Vec<(Version, Staged, Artifact)> = std::fs::read_dir(folder(data))
        .ok()?
        .flatten()
        // A folder itself, never a link to one.
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let at = entry.path();
            staged_for(&at).filter(|of| of == channel)?;
            let signature = String::from_utf8(std::fs::read(at.join(SIGNATURE_FILE)).ok()?).ok()?;
            let manifest = state.verify_pinned(channel, &std::fs::read(at.join(MANIFEST_FILE)).ok()?, &[signature]).ok()?;
            let version = Version::parse(&manifest.version).ok().filter(|v| own.as_ref().is_none_or(|own| v > own) && takes(v))?;
            if entry.file_name().to_str() != Some(&manifest.version) {
                return None;
            }
            let artifact = pick(&manifest, os, arch).filter(|artifact| !artifact.name.contains(['/', '\\']))?.clone();
            if mode == slsa::Mode::Enforce && state.needs_provenance(channel) {
                state.verify_provenance(&manifest, &artifact, &std::fs::read(at.join(slsa::BUNDLE)).ok()?).ok()?;
            }
            Some((version, Staged { version: manifest.version, file: at.join(&artifact.name), sha256: artifact.sha256.clone() }, artifact))
        })
        .collect();
    // Newest first: a build is read whole to be checked, so no more than need be.
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().find(|(_, build, artifact)| verify_file(&build.file, artifact).is_ok()).map(|(_, build, _)| build)
}

/// What the swap replaces on this system, if the shell can replace itself: on
/// Windows the folder Pill's installer put it in.
#[cfg(windows)]
pub fn swap_target() -> Option<PathBuf> {
    crate::win_swap::installed_folder(&std::env::current_exe().ok()?)
}

/// What the swap replaces on this system, if the shell can replace itself.
#[cfg(not(windows))]
pub fn swap_target() -> Option<PathBuf> {
    match this_os() {
        "macos" => {
            // …/Pill.app/Contents/MacOS/pill-desktop
            let exe = std::env::current_exe().ok()?;
            let app = exe.parent()?.parent()?.parent()?.to_path_buf();
            app.extension().is_some_and(|e| e == "app").then_some(app)
        }
        "linux" => own_appimage(std::env::var_os("APPIMAGE").as_deref(), std::env::var_os("APPDIR").as_deref(), std::env::current_exe().ok().as_deref()),
        _ => None,
    }
}

/// The AppImage this program (`exe`) runs from: the file `$APPIMAGE` names, or
/// the one it leads to when it names a link (so the swap replaces that file
/// and the link still opens it), when `exe` lies in the folder that AppImage is
/// mounted at (`$APPDIR`). A Pill installed from a package and opened by
/// another program's AppImage has that one's two variables, and is not in it:
/// what they name is never Pill's to replace.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn own_appimage(appimage: Option<&OsStr>, appdir: Option<&OsStr>, exe: Option<&Path>) -> Option<PathBuf> {
    let mount = mount_of(appdir)?.canonicalize().ok().filter(|mount| mount.parent().is_some())?;
    if !exe?.canonicalize().ok()?.starts_with(mount) {
        return None;
    }
    let app = Path::new(appimage?);
    if !app.is_absolute() {
        return None;
    }
    app.canonicalize().ok().filter(|app| app.is_file())
}

/// `$APPDIR`, when it names a folder an AppImage can be mounted at.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn mount_of(appdir: Option<&OsStr>) -> Option<&Path> {
    appdir.map(Path::new).filter(|mount| mount.is_absolute() && mount.parent().is_some())
}

/// What an AppImage's own start says of itself, which is not so of a program
/// it starts. `APPIMAGE_EXTRACT_AND_RUN` stays: it is the person's, on a
/// system that cannot mount one, and the new app needs it as much.
#[cfg_attr(windows, allow(dead_code))]
const APPIMAGE_VARS: [&str; 5] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "APPIMAGE_COMMAND"];

/// This process, for what it starts: its variables, and the program it runs.
/// The two are only had together, from [`ThisProcess::now`]: without the
/// program, [`outside_mount`] would leave the mount's variables in.
pub(crate) struct ThisProcess {
    vars: Vec<(OsString, OsString)>,
    exe: Option<PathBuf>,
}

impl ThisProcess {
    pub(crate) fn now() -> ThisProcess {
        ThisProcess { vars: std::env::vars_os().collect(), exe: std::env::current_exe().ok() }
    }

    /// One a test makes up.
    #[cfg(all(unix, test))]
    pub(crate) fn of(vars: impl IntoIterator<Item = (OsString, OsString)>, exe: Option<&Path>) -> ThisProcess {
        ThisProcess { vars: vars.into_iter().collect(), exe: exe.map(Path::to_path_buf) }
    }
}

/// How the variables of `this` differ for a program that outlives its mount: each
/// variable to set anew, or to drop. [`APPIMAGE_VARS`] go, and so does every
/// entry of a list (`PATH`, `LD_LIBRARY_PATH`, `GTK_PATH`…, whichever the
/// AppImage's start put its folders in) that lies in the mount, with the empty
/// ones its joining left. Any other variable is as it was.
///
/// Only while this program runs from that mount: an `$APPDIR` it does
/// not lie in is the person's own, or another program's AppImage's, and none
/// of it is Pill's to change.
fn outside_mount(this: &ThisProcess) -> Vec<(OsString, Option<OsString>)> {
    let ThisProcess { vars, exe } = this;
    let appdir = vars.iter().find(|(name, _)| name == "APPDIR").map(|(_, value)| value.as_os_str());
    let mount = mount_of(appdir).map(Path::to_path_buf);
    let real = mount.as_ref().and_then(|mount| mount.canonicalize().ok()).filter(|real| real.parent().is_some());
    let inside = |entry: &Path| [&mount, &real].into_iter().flatten().any(|mount| entry.starts_with(mount));
    if !exe.as_deref().is_some_and(|exe| inside(exe) || exe.canonicalize().is_ok_and(|exe| inside(&exe))) {
        return Vec::new();
    }
    let mut changed: Vec<(OsString, Option<OsString>)> = APPIMAGE_VARS.iter().map(|name| (OsString::from(name), None)).collect();
    for (name, value) in vars {
        if APPIMAGE_VARS.iter().any(|own| name == *own) || !std::env::split_paths(value).any(|entry| inside(&entry)) {
            continue;
        }
        let kept: Vec<PathBuf> = std::env::split_paths(value).filter(|entry| !entry.as_os_str().is_empty() && !inside(entry)).collect();
        changed.push((name.clone(), std::env::join_paths(kept).ok().filter(|kept| !kept.is_empty())));
    }
    changed
}

/// All the variables of `this` as a program of the desktop's own has them,
/// started while this app runs from its AppImage: as [`outside_mount`] says.
/// In no AppImage, as they are.
#[cfg(unix)]
pub(crate) fn host_env(this: &ThisProcess) -> std::collections::HashMap<OsString, OsString> {
    let mut env: std::collections::HashMap<OsString, OsString> = this.vars.iter().cloned().collect();
    for (name, value) in outside_mount(this) {
        match value {
            Some(value) => env.insert(name, value),
            None => env.remove(&name),
        };
    }
    env
}

/// On Linux, has `command` run as it would outside this app's AppImage: with
/// none of its variables or folders, and from `/`. The mount is gone once Pill
/// has ended, and what still reads its libraries, or stands in it, fails then.
///
/// It stands in `/`, never beside the AppImage, which often lies where anything
/// is downloaded to: a person's own `LD_LIBRARY_PATH` may name the folder a
/// program stands in, and `/bin/sh` itself would load a `libc.so.6` from there.
/// So every path `command` is given is a whole one.
///
/// The helpers are scripts that start `tar`, `dirname` and others by their bare
/// names. So the `PATH` is [`crate::files_native::host_env_of`]'s, on macOS too:
/// none of its entries is taken from the folder a program stands in.
#[cfg(unix)]
pub(crate) fn leave_mount(command: &mut std::process::Command, this: &ThisProcess) {
    drop_mount(command, this);
    command.env("PATH", &crate::files_native::host_env_of(this)[OsStr::new("PATH")]);
    if this_os() == "linux" {
        command.current_dir("/");
    }
}

/// On Linux, has `command` run with none of the variables or folders the
/// AppImage this app runs from put in those of `this`: as [`outside_mount`]
/// says. What the command is given after this is as it is given.
pub(crate) fn drop_mount(command: &mut std::process::Command, this: &ThisProcess) {
    if this_os() != "linux" {
        return;
    }
    for (name, value) in outside_mount(this) {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

/// Beside a staged build the swap could not put in place, until Pill has said
/// so ([`UpdaterService::take_staged`]).
pub(crate) const SWAP_FAILED: &str = "swap-failed";

/// In [`folder`], the version of a build the swap refused and dropped, until
/// Pill has said so ([`UpdaterService::take_staged`]).
pub(crate) const SWAP_REFUSED: &str = "swap-refused";

/// The helper that swaps after this process exits: `sh -c <script> pill-swap <pid> <tarball> <target> <stage dir> <sha-256> <requirement> <relaunch>`.
/// The old app is kept as `.<name>.pill-old` beside the new one, for
/// [`settle`] to drop once the new one has come up, or to put back.
///
/// The tarball is checked again as it is unpacked (the wait for the exit may
/// be long), and the new app, in the place it is renamed from, against the
/// code requirement when there is one ([`requirement_for`]). A build that
/// fails either is dropped, the app left as it is; the next check offers it
/// anew. The requirement is an argument of its own: it starts with the `=`
/// that says it is one and not a file, and `-R=` would add another, which
/// `codesign` cannot read, so no signed app would ever be swapped in.
///
/// It waits a minute at most for the app to exit, and touches nothing of one
/// that still runs. Whatever fails, an app is left at `target`: the old one
/// until the new one is whole beside it, and again if the last rename fails.
/// With `relaunch` `1` the app there is opened in every case, so a person who
/// pressed "Restart to update" is never left with none.
#[cfg(not(windows))]
pub const SWAP_SCRIPT: &str = r#"set -eu
pid="$1" tarball="$2" target="$3" stage="$4" sum="$5" requirement="$6" relaunch="${7:-0}"
dir="$(dirname "$target")"
old="$dir/.$(basename "$target").pill-old"
swap="$dir/.pill-swap.$$"
gone=0
finish() {
  code=$?
  trap - EXIT
  set +e
  if [ "$code" -ne 0 ]; then
    rm -rf "$swap" "$stage/unpacked"
    [ -d "$stage" ] && : >"$stage/swap-failed"
  fi
  if [ "$relaunch" = "1" ] && [ "$gone" = "1" ] && [ -e "$target" ]; then
    case "$target" in
      *.app)
        if [ -n "${PILL_DESKTOP_DATA_DIR:-}" ]; then
          open -n --env "PILL_DESKTOP_DATA_DIR=$PILL_DESKTOP_DATA_DIR" "$target" >/dev/null 2>&1
        else
          open -n "$target" >/dev/null 2>&1
        fi ;;
      *) [ -x "$target" ] && { "$target" </dev/null >/dev/null 2>&1 & } ;;
    esac
  fi
  exit "$code"
}
trap finish EXIT
refuse() {
  rm -rf "$stage"
  basename "$stage" >"$(dirname "$stage")/swap-refused" || :
  exit 1
}
tries=0
while kill -0 "$pid" 2>/dev/null; do
  tries=$((tries + 1))
  [ "$tries" -le 300 ] || exit 1
  sleep 0.2
done
gone=1
got="$({ shasum -a 256 "$tarball" 2>/dev/null || sha256sum "$tarball"; } | cut -d ' ' -f 1)"
[ -n "$sum" ] && [ "$got" = "$sum" ] || refuse
rm -rf "$stage/unpacked"
mkdir -p "$stage/unpacked"
tar -xzf "$tarball" -C "$stage/unpacked"
new="$stage/unpacked/$(basename "$target")"
[ -e "$new" ] || new="$(find "$stage/unpacked" -maxdepth 2 \( -name '*.app' -o -name '*.AppImage' \) | head -n 1)"
[ -n "$new" ] && [ -e "$new" ] || exit 1
rm -rf "$swap"
if ! { [ "$(uname -s)" = "Darwin" ] && [ -x /usr/bin/ditto ] && /usr/bin/ditto "$new" "$swap"; }; then
  rm -rf "$swap"
  cp -pPR "$new" "$swap"
fi
if [ -n "$requirement" ] && ! /usr/bin/codesign --verify --deep --strict -R "$requirement" "$swap" 2>/dev/null; then
  refuse
fi
case "$target" in
  *.app) ;;
  *) chmod 755 "$swap" ;;
esac
rm -rf "$old"
mv "$target" "$old"
if ! mv "$swap" "$target"; then
  mv "$old" "$target"
  exit 1
fi
# In place: what is left of the staging is no failure of the swap.
rm -rf "$stage" || :
"#;

/// [`SWAP_SCRIPT`], to put `build` in once the process `pid` has ended.
#[cfg(not(windows))]
fn swap_command(pid: u32, build: &Staged, target: &Path, stage: &Path, requirement: &str, relaunch: bool) -> std::process::Command {
    let mut command = std::process::Command::new("/bin/sh");
    command.arg("-c").arg(SWAP_SCRIPT).arg("pill-swap").arg(pid.to_string()).arg(&build.file).arg(target).arg(stage).arg(&build.sha256).arg(requirement).arg(if relaunch { "1" } else { "0" });
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    leave_mount(&mut command, &ThisProcess::now());
    command
}

/// The bundle's identifier (`tauri.conf.json`), as its signature names it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const IDENTIFIER: &str = "dev.pill.app";

/// The code requirement a new app must meet to replace one `codesign -dvv`
/// describes as `said`: this app, signed by the same Apple team. None for one
/// signed by no team (a build made here, ad hoc or not signed): its signature
/// names nobody to hold the next one to.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn requirement_from(said: &str) -> Option<String> {
    let team = said.lines().find_map(|line| line.strip_prefix("TeamIdentifier="))?.trim();
    let real = team.len() == 10 && team.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    real.then(|| format!("=identifier \"{IDENTIFIER}\" and anchor apple generic and certificate leaf[subject.OU] = \"{team}\""))
}

/// [`requirement_from`] of the app at `target`, empty when it has none. An
/// error when its signature cannot be read: nothing is swapped in then.
#[cfg(target_os = "macos")]
fn requirement_for(target: &Path) -> Result<String, String> {
    let out = std::process::Command::new("/usr/bin/codesign").arg("-dvv").arg(target).output().map_err(|e| format!("codesign: {e}"))?;
    // `codesign -d` says it all on stderr.
    let said = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() && !said.contains("not signed at all") {
        return Err("this app's own signature could not be read".to_owned());
    }
    Ok(requirement_from(&said).unwrap_or_default())
}

#[cfg(not(target_os = "macos"))]
fn requirement_for(_target: &Path) -> Result<String, String> {
    Ok(String::new())
}

/// Where the old app waits while the new one is on probation.
pub fn old_of(target: &Path) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    target.with_file_name(format!(".{name}.pill-old"))
}

/// The old app, when this is the first launch of a new one.
#[cfg(not(windows))]
pub fn on_probation(target: &Path) -> Option<PathBuf> {
    let old = old_of(target);
    (old.exists() || old.is_symlink()).then_some(old)
}

/// The old app, when this is the first launch of a new one: its journal says
/// so, as files of it that still run may outlast it.
#[cfg(windows)]
pub fn on_probation(target: &Path) -> Option<PathBuf> {
    Some(old_of(target)).filter(|old| crate::swap_dir::on_probation(old))
}

/// Ends the probation: the old app is dropped when the new one came up, else
/// asked back. It is put back by [`reopen`]'s helper, once this one, which
/// runs from the same folder, has ended.
#[cfg(windows)]
pub fn settle(target: &Path, came_up: bool) -> Result<(), String> {
    let Some(old) = on_probation(target) else { return Ok(()) };
    if came_up {
        crate::swap_dir::keep(target, &old)
    } else {
        crate::swap_dir::ask_put_back(&old)
    }
}

/// Ends the probation: the old app is dropped when the new one came up,
/// else put back in its place (the new one kept nowhere).
#[cfg(not(windows))]
pub fn settle(target: &Path, came_up: bool) -> Result<(), String> {
    let Some(old) = on_probation(target) else { return Ok(()) };
    let remove = |path: &Path| {
        if path.is_dir() && !path.is_symlink() {
            std::fs::remove_dir_all(path)
        } else if path.exists() || path.is_symlink() {
            std::fs::remove_file(path)
        } else {
            Ok(())
        }
    };
    if came_up {
        return remove(&old).map_err(|e| format!("{}: {e}", old.display()));
    }
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let failed = target.with_file_name(format!(".{name}.pill-failed"));
    remove(&failed).map_err(|e| e.to_string())?;
    std::fs::rename(target, &failed).map_err(|e| format!("{}: {e}", target.display()))?;
    if let Err(err) = std::fs::rename(&old, target) {
        let _ = std::fs::rename(&failed, target);
        return Err(format!("{}: {err}", old.display()));
    }
    let _ = remove(&failed);
    Ok(())
}

/// Opens the version [`settle`] put back at `target`, in place of this one:
/// on Windows a helper puts it back first, once this process has ended.
/// `instance`, this copy's hold on being the one, goes to that helper, else
/// is let go before the other opens.
pub fn reopen(data: &Path, target: &Path, instance: Option<crate::single_instance::Guard>) -> Result<(), String> {
    #[cfg(windows)]
    if crate::swap_dir::put_back_asked(&old_of(target)) {
        return crate::win_swap::put_back_after(data, target, instance).map_err(|e| format!("{}: {e}", target.display()));
    }
    let _ = data;
    drop(instance);
    relaunch(target)
}

/// Starts the app at `target` again, apart from this process.
#[cfg(windows)]
pub fn relaunch(target: &Path) -> Result<(), String> {
    crate::win_swap::open(target).map(|_| ()).map_err(|e| format!("{}: {e}", target.display()))
}

/// Starts the app at `target` again, apart from this process.
#[cfg(not(windows))]
pub fn relaunch(target: &Path) -> Result<(), String> {
    relaunch_command(target).spawn().map(|_| ()).map_err(|e| format!("{}: {e}", target.display()))
}

/// What `open` is told of the data folder this Pill was given
/// (`data_dir`), as [`SWAP_SCRIPT`] tells it: it is not sure to hand on its
/// own variables, and the app would open on the person's own folder.
#[cfg(not(windows))]
fn data_dir_for_open(given: Option<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    let Some(given) = given.filter(|given| !given.is_empty()) else { return Vec::new() };
    let mut named = std::ffi::OsString::from(crate::data_dir::OVERRIDE);
    named.push("=");
    named.push(given);
    vec!["--env".into(), named]
}

#[cfg(not(windows))]
fn relaunch_command(target: &Path) -> std::process::Command {
    let mut command = if this_os() == "macos" {
        let mut c = std::process::Command::new("/usr/bin/open");
        c.arg("-n").args(data_dir_for_open(std::env::var_os(crate::data_dir::OVERRIDE))).arg(target);
        c
    } else {
        std::process::Command::new(target)
    };
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    leave_mount(&mut command, &ThisProcess::now());
    command
}

/// On quit: hands the staged `build` to the swap helper, which waits for the
/// process `pid`, with what the new app's signature is held to. Not known,
/// nothing is swapped in, and the next launch says so. With `relaunch` the app
/// opens again after; with nothing to hand over, it is opened as it is. The
/// helper, once it has begun.
fn apply_on_quit(data: &Path, current: &str, build: Option<Staged>, target: Option<&Path>, requirement: impl Fn(&Path) -> Result<String, String>, relaunch: bool, pid: u32) -> Option<std::process::Child> {
    let say = |line: String| crate::hub::say(data, &format!("shell update: {line}"));
    let target = target?;
    #[cfg(not(windows))]
    let _ = current;
    let swapping = build.and_then(|build| {
        let stage = build.file.parent()?;
        #[cfg(not(windows))]
        let begin = |requirement: String| swap_command(pid, &build, target, stage, &requirement, relaunch).spawn();
        // Its installer names no team to be held to: its digest, in the signed manifest, is what it is held to.
        #[cfg(windows)]
        let begin = |_: String| crate::win_swap::install_after(pid, data, target, current, &build.version, &build.file, &build.sha256, relaunch);
        let begun = requirement(target).and_then(|requirement| begin(requirement).map_err(|err| format!("could not start the swap: {err}")));
        begun
            .map_err(|err| {
                say(format!("{} is not applied: {err}", build.version));
                let _ = keep_private(&stage.join(SWAP_FAILED), b"");
            })
            .ok()
    });
    if relaunch && swapping.is_none() {
        if let Err(err) = self::relaunch(target) {
            say(format!("Pill did not open again: {err}"));
        }
    }
    swapping
}

/// Where the updater stands, told the main window as it moves.
pub const STATE_EVENT: &str = "pill://updater-state";

/// The page's commands: the main window's alone, on the hub's own origin.
pub const COMMANDS: &[&str] = &["pill_updater_get_state", "pill_updater_check", "pill_updater_download", "pill_updater_cancel", "pill_updater_restart", "pill_updater_cancel_restart", "pill_updater_set_channel"];

/// The updater, for the app's page in the main window and no other.
fn for_caller(window: &WebviewWindow, app: &AppHandle) -> Result<Arc<UpdaterService>, String> {
    let shell = app.state::<crate::Shell>();
    let port = shell.workspace.port()?;
    let url: Url = window.url().map_err(|_| "no page".to_owned())?;
    if !crate::host_proof::is_allowed_caller(window.label(), &url, port) {
        return Err("not allowed".into());
    }
    Ok(shell.updater.clone())
}

/// `work` off the main thread: it reads a build whole, or waits on the network.
async fn apart<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|_| "not done".to_owned())?
}

#[tauri::command]
pub async fn pill_updater_get_state(window: WebviewWindow, app: AppHandle) -> Result<UpdaterState, String> {
    Ok(for_caller(&window, &app)?.state())
}

/// `channel`: one of [`pill_release::keys::CHANNELS`], never an address.
#[tauri::command]
pub async fn pill_updater_check(window: WebviewWindow, app: AppHandle, channel: Option<String>) -> Result<UpdaterState, String> {
    let updater = for_caller(&window, &app)?;
    apart(move || updater.check(channel.as_deref())).await
}

/// `auto_restart`: the person pressed Update, so Pill restarts into it once it
/// is ready; left out, it is had ahead of time and waits.
#[tauri::command]
pub async fn pill_updater_download(window: WebviewWindow, app: AppHandle, auto_restart: Option<bool>) -> Result<UpdaterState, String> {
    let updater = for_caller(&window, &app)?;
    apart(move || updater.download(auto_restart.unwrap_or(false))).await
}

#[tauri::command]
pub async fn pill_updater_cancel(window: WebviewWindow, app: AppHandle) -> Result<UpdaterState, String> {
    Ok(for_caller(&window, &app)?.cancel())
}

/// Quits as the Menu Bar's Quit does, a moment later ([`leave`]), so the hub
/// drains and the lock is let go first (`main.rs`, `RunEvent::Exit`); the
/// helper opens Pill again.
#[tauri::command]
pub async fn pill_updater_restart(window: WebviewWindow, app: AppHandle) -> Result<UpdaterState, String> {
    let updater = for_caller(&window, &app)?;
    let (state, quit) = apart(move || updater.ready_to_restart()).await?;
    if quit {
        leave(&app);
    }
    Ok(state)
}

/// Pill restarts into the staged update, checked again first: what the Menu
/// Bar's item and the hub's ask (`control`) do. `Ok` once it is decided, with
/// the version: whoever asked then calls [`leave`]. Never on the main thread
/// or an async one: a build is read whole.
pub fn restart_desktop<R: Runtime>(app: &AppHandle<R>) -> Result<String, crate::control::Refusal> {
    crate::control::outcome(app.state::<crate::Shell>().updater.ready_to_restart())
}

/// The quit of a restart that goes ahead, in a moment ([`crate::control::GRACE`]):
/// by then the hub, which hears of the restart as it is decided, has told every
/// screen that Pill is updating.
pub fn leave<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(crate::control::GRACE).await;
        crate::tray::quitting(&app);
        app.exit(0);
    });
}

/// The person's Cancel, while Pill counts down to a restart: refused
/// ([`BUSY`]) once Pill is restarting, or about to on a press of Restart.
#[tauri::command]
pub async fn pill_updater_cancel_restart(window: WebviewWindow, app: AppHandle) -> Result<UpdaterState, String> {
    let (state, off) = for_caller(&window, &app)?.cancel_restart(false);
    off.then_some(state).ok_or_else(|| BUSY.into())
}

#[tauri::command]
pub async fn pill_updater_set_channel(window: WebviewWindow, app: AppHandle, channel: String) -> Result<UpdaterState, String> {
    let updater = for_caller(&window, &app)?;
    apart(move || updater.set_channel(&channel)).await
}

/// The IPC the page in the main window gets for this, and nothing else: the
/// commands above and hearing [`STATE_EVENT`], for exactly
/// `http://127.0.0.1:<port>`.
pub fn capability(port: u16) -> String {
    let mut permissions: Vec<String> = COMMANDS.iter().map(|c| format!("allow-{}", c.replace('_', "-"))).collect();
    permissions.push("core:event:allow-listen".into());
    permissions.push("core:event:allow-unlisten".into());
    serde_json::json!({
        "identifier": format!("updater-{port}"),
        "description": "The app's page in the main window may look for, download and install the desktop app's own update.",
        "local": false,
        "remote": { "urls": [crate::script::origin(port)] },
        "windows": [MAIN],
        "permissions": permissions,
    })
    .to_string()
}

/// Gives the page these commands, once per port.
pub fn allow_ipc<R: Runtime>(app: &AppHandle<R>, port: u16) -> Result<(), String> {
    static ALLOWED: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    let mut allowed = lock(&ALLOWED);
    if allowed.contains(&port) {
        return Ok(());
    }
    app.add_capability(capability(port)).map_err(|e| format!("the updater capability: {e}"))?;
    allowed.push(port);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use pill_release::keys::test;
    use pill_release::manifest::ProtocolRange;
    use pill_release::sshsig::sign_ed25519;

    /// The shell names its release and nothing else to the mirror: no
    /// build metadata, no commit, no `.dirty`.
    #[test]
    fn user_agent_names_the_release_alone() {
        for (version, agent) in [
            ("1.0.0", "pill-desktop/1.0.0"),
            ("v1.0.0", "pill-desktop/1.0.0"),
            ("V1.0.0", "pill-desktop/1.0.0"),
            (" 1.0.0\n", "pill-desktop/1.0.0"),
            ("0.1.0", "pill-desktop/0.1.0"),
            ("1.0.1-redpill.2", "pill-desktop/1.0.1-redpill.2"),
            ("0.3.0-rc.1", "pill-desktop/0.3.0-rc.1"),
            ("1.0.0+abc.123", "pill-desktop/1.0.0"),
            ("1.0.1-redpill.2+1a2b3c4d5e6f", "pill-desktop/1.0.1-redpill.2"),
            ("1.0.0-rc.1-1a2b3c4d5e6f.dirty", "pill-desktop/1.0.0-rc.1"),
            ("1.0.0-g1a2b3c4d5e6f", "pill-desktop/1.0.0"),
            ("1.0.0-1a2b3c4d5e6f", "pill-desktop/1.0.0"),
            ("1.0.0-1A2B3C4D5E6F", "pill-desktop/1.0.0"),
            ("1.0.0-1a2b3c4d5e6f.dirty", "pill-desktop/1.0.0"),
            ("1.0.0-redpill.2.g1a2b3c4d5e6f0", "pill-desktop/1.0.0-redpill.2"),
            ("1.0.0-dirty", "pill-desktop/1.0.0-dirty"),
            ("1.0.0-abc1234", "pill-desktop/1.0.0-abc1234"),
            ("", "pill-desktop"),
            ("   ", "pill-desktop"),
            ("v", "pill-desktop"),
            ("not-a-version", "pill-desktop"),
            ("1.0", "pill-desktop"),
            ("1.0.0/bad", "pill-desktop"),
            ("1.0.0 bad", "pill-desktop"),
            ("1.0.0-rc.1\r\nX-Evil: 1", "pill-desktop"),
        ] {
            assert_eq!(release_user_agent(version), agent, "{version:?}");
        }
    }

    /// A shell built from source is no release, whatever the crate's
    /// version says.
    #[test]
    fn only_a_stamped_shell_names_its_release() {
        for (stamped, agent) in [
            (None, "pill-desktop/0.1.0"),
            (Some(""), "pill-desktop/0.1.0"),
            (Some("1.0.1"), "pill-desktop/1.0.1"),
            (Some("1.0.2-redpill.3"), "pill-desktop/1.0.2-redpill.3"),
            (Some("1.0.2-redpill.3+84ecce2ba9ab"), "pill-desktop/1.0.2-redpill.3"),
        ] {
            assert_eq!(outbound_user_agent_for(stamped), agent, "{stamped:?}");
        }
    }

    /// This build sends its release when stamped, [`DEV_USER_AGENT`] when
    /// not, and the agent the mirror is reached with builds with it. The
    /// version updates are compared with stays the crate's own unstamped.
    #[test]
    fn this_build_sends_its_release_or_that_it_is_none() {
        let expected = match option_env!("PILL_DESKTOP_VERSION") {
            Some(version) if !version.is_empty() => {
                assert_eq!(current(), version);
                release_user_agent(version)
            }
            Some(_) => DEV_USER_AGENT.to_owned(),
            None => {
                assert_eq!(current(), env!("CARGO_PKG_VERSION"));
                DEV_USER_AGENT.to_owned()
            }
        };
        assert_eq!(outbound_user_agent(), expected);
        let _ = Source::default().agent();
    }

    /// Only a value `pill-hub` reads as 0 turns the shell's checks off.
    #[test]
    fn background_checks_are_off_only_when_the_hub_reads_zero() {
        assert_eq!(RELEASE_CHECK_MS_ENV, "PILL_HUB_RELEASE_CHECK_MS");
        for (given, off) in [
            (None, false),
            (Some(""), false),
            (Some("   "), false),
            (Some("60000"), false),
            (Some("1"), false),
            (Some("-0"), false),
            (Some("off"), false),
            (Some("0"), true),
            (Some(" 0 "), true),
            (Some("00"), true),
            (Some("0\n"), true),
        ] {
            assert_eq!(background_checks_disabled(given), off, "{given:?}");
        }
    }

    fn artifact(name: &str, os: &str, arch: &str, kind: &str) -> Artifact {
        Artifact { name: name.into(), os: os.into(), arch: arch.into(), kind: kind.into(), sha256: "0".repeat(64), size: 3, url: format!("https://releases.pill.dev/v0.3.0/{name}"), mirrors: vec![] }
    }

    fn manifest(version: &str, seq: u64, artifacts: Vec<Artifact>) -> Manifest {
        Manifest {
            schema: 1,
            channel: "stable".into(),
            version: version.into(),
            manifest_seq: seq,
            published_at: 1_800_000_000,
            expires_at: 1_800_000_000 + 30 * 86_400,
            root_version: 1,
            commit: "0".repeat(40),
            protocol_range: ProtocolRange { min: 1, max: 1 },
            min_node_version: "0.1.0".into(),
            min_native_version: None,
            interrupts_threads: None,
            node_version: String::new(),
            schema_version: 0,
            notes: String::new(),
            installers: Default::default(),
            artifacts,
        }
    }

    fn all() -> Vec<Artifact> {
        vec![
            artifact("pill-v0.3.0-macos-universal.tar.gz", "macos", "universal", "cli"),
            artifact("pill-desktop-v0.3.0-macos-universal.tar.gz", "macos", "universal", "desktop"),
            artifact("pill-desktop-v0.3.0-linux-x86_64.tar.gz", "linux", "x86_64", "desktop"),
            artifact("Pill-v0.3.0-linux-x86_64.AppImage", "linux", "x86_64", "installer"),
        ]
    }

    fn signed(m: &Manifest, key: &str) -> (Vec<u8>, String) {
        let bytes = m.render().into_bytes();
        let sig = sign_ed25519(&test::by_name(key).unwrap(), &bytes, "pill-release");
        (bytes, sig)
    }

    #[test]
    fn the_desktop_build_for_this_system_is_picked() {
        let m = manifest("0.3.0", 1, all());
        assert_eq!(pick(&m, "macos", "aarch64").unwrap().name, "pill-desktop-v0.3.0-macos-universal.tar.gz");
        assert_eq!(pick(&m, "linux", "x86_64").unwrap().name, "pill-desktop-v0.3.0-linux-x86_64.tar.gz");
        assert!(pick(&m, "linux", "aarch64").is_none());
        assert!(pick(&m, "windows", "x86_64").is_none());
    }

    #[test]
    fn a_check_is_due_every_hour_and_five_minutes_after_one_that_failed() {
        assert!(due(None, 100));
        assert!(!due(Some(100), 100 + EVERY - 1));
        assert!(due(Some(100), 100 + EVERY));
        assert!(due(Some(500), 100), "a clock that went back");
        assert_eq!((EVERY, RETRY_ON_ERROR_SECS), (3_600, 300));
        // One that failed since is tried again sooner, whenever the last good one was.
        assert!(!look_due(Some(100), Some(200), 200 + RETRY_ON_ERROR_SECS - 1));
        assert!(look_due(Some(100), Some(200), 200 + RETRY_ON_ERROR_SECS));
        assert!(look_due(None, Some(200), 100), "a clock that went back");
        assert!(look_due(None, None, 100) && !look_due(Some(100), None, 101));
    }

    #[test]
    fn a_newer_signed_release_is_staged_and_an_older_or_equal_one_is_not() {
        let state = TrustState::with_root(test::root());
        let now = 1_800_000_100;
        let (bytes, sig) = signed(&manifest("0.3.0", 2, all()), "primary");
        let (_, d) = decide(&state, "stable", &bytes, &sig, now, "0.2.0", "linux", "x86_64").unwrap();
        assert_eq!(d, Decision::Stage(all()[2].clone()));
        let (_, d) = decide(&state, "stable", &bytes, &sig, now, "0.3.0", "linux", "x86_64").unwrap();
        assert_eq!(d, Decision::UpToDate);
        // Older than the shell: refused as a downgrade, never staged.
        let err = decide(&state, "stable", &bytes, &sig, now, "0.4.0", "linux", "x86_64").unwrap_err();
        assert_eq!(err.code(), "downgrade");
        // Newer, but no build for this system: known, and no failure.
        let (_, d) = decide(&state, "stable", &bytes, &sig, now, "0.2.0", "linux", "aarch64").unwrap();
        assert_eq!(d, Decision::NoArtifact { version: "0.3.0".into() });
    }

    #[test]
    fn every_install_check_holds_for_the_shell_too() {
        let mut state = TrustState::with_root(test::root());
        let now = 1_800_000_100;
        let m = manifest("0.3.0", 5, all());
        let (bytes, _) = signed(&m, "primary");
        let (_, stranger) = signed(&m, "stranger");
        assert_eq!(decide(&state, "stable", &bytes, &stranger, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "unknown_key");
        let (_, good) = signed(&m, "primary");
        let mut edited = bytes.clone();
        let at = edited.len() - 5;
        edited[at] ^= 1;
        assert!(decide(&state, "stable", &edited, &good, now, "0.2.0", "linux", "x86_64").is_err());
        assert_eq!(decide(&state, "stable", &bytes, &good, m.expires_at, "0.2.0", "linux", "x86_64").unwrap_err().code(), "expired");
        state.accept(&m, &bytes);
        let (older, older_sig) = signed(&manifest("0.3.1", 4, all()), "primary");
        assert_eq!(decide(&state, "stable", &older, &older_sig, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "stale_seq");
        let mut beta = manifest("0.3.0", 6, all());
        beta.channel = "beta".into();
        let (b, bs) = signed(&beta, "primary");
        assert_eq!(decide(&state, "stable", &b, &bs, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "wrong_channel");
    }

    #[test]
    fn the_channel_is_the_shells_own_setting_and_never_an_unknown_one() {
        assert_eq!(channel_from(None).unwrap(), "stable");
        assert_eq!(channel_from(Some("  ")).unwrap(), "stable");
        assert_eq!(channel_from(Some(" redpill ")).unwrap(), "redpill");
        for bad in ["beta", "Stable", "red pill"] {
            assert!(channel_from(Some(bad)).unwrap_err().contains("not one of"), "{bad}");
        }
        assert_eq!(channel_url("stable"), "https://releases.pill.dev/channels/stable.json");
        assert_eq!(channel_url("redpill"), "https://releases.pill.dev/channels/redpill.json");
    }

    #[test]
    fn a_shell_on_one_channel_never_takes_the_others_release() {
        // Stable on its test keys, Redpill on its own stand-ins: never one
        // of the other's.
        let mut state = TrustState::with_root(test::root());
        let mut redpill_root = test::root();
        redpill_root.keys = vec![pill_release::RootKey { id: "test-redpill-primary".into(), key: test::openssh(&test::redpill_primary()), require_uv: false, device: None }];
        state.set_channel_root("redpill", redpill_root).unwrap();
        let now = 1_800_000_100;
        let mut red = manifest("0.3.0-redpill.1", 3, all());
        red.channel = "redpill".into();
        let stable = manifest("0.3.0", 3, all());
        // Each by its own channel's key: taken on its own channel.
        let (rb, rs) = signed(&red, "redpill-primary");
        let (_, d) = decide(&state, "redpill", &rb, &rs, now, "0.2.0", "linux", "x86_64").unwrap();
        assert_eq!(d, Decision::Stage(all()[2].clone()));
        let (sb, ss) = signed(&stable, "primary");
        assert!(matches!(decide(&state, "stable", &sb, &ss, now, "0.2.0", "linux", "x86_64").unwrap().1, Decision::Stage(_)));
        // A Redpill release on a stable shell: not stable's key, nor its channel.
        assert_eq!(decide(&state, "stable", &rb, &rs, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "unknown_key");
        let (rb2, rs2) = signed(&red, "primary");
        assert_eq!(decide(&state, "stable", &rb2, &rs2, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "wrong_channel");
        // A stable release on a Redpill shell: likewise.
        assert_eq!(decide(&state, "redpill", &sb, &ss, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "unknown_key");
        let (sb2, ss2) = signed(&stable, "redpill-primary");
        assert_eq!(decide(&state, "redpill", &sb2, &ss2, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "wrong_channel");
        // A channel with no root: refused, never given another's.
        assert_eq!(decide(&state, "beta", &sb, &ss, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "unknown_channel");
    }

    // Windows': `swap_dir`'s own tests.
    #[cfg(not(windows))]
    #[test]
    fn the_old_app_is_kept_until_the_new_one_comes_up() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-settle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("Pill.app");
        let lay = |old: &str, new: &str| {
            std::fs::create_dir_all(&target).unwrap();
            std::fs::write(target.join("v"), new).unwrap();
            std::fs::create_dir_all(old_of(&target)).unwrap();
            std::fs::write(old_of(&target).join("v"), old).unwrap();
        };
        assert_eq!(old_of(&target), dir.join(".Pill.app.pill-old"));
        assert!(on_probation(&target).is_none());
        lay("0.1.0", "0.2.0");
        assert!(on_probation(&target).is_some());
        settle(&target, true).unwrap();
        assert_eq!(std::fs::read_to_string(target.join("v")).unwrap(), "0.2.0");
        assert!(on_probation(&target).is_none());
        // It did not come up: the old one is back in its place.
        lay("0.1.0", "0.2.0");
        settle(&target, false).unwrap();
        assert_eq!(std::fs::read_to_string(target.join("v")).unwrap(), "0.1.0");
        assert!(on_probation(&target).is_none());
        assert!(!dir.join(".Pill.app.pill-failed").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_swap_helper_keeps_the_old_app_beside_the_new() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (apps, stage, pack) = (dir.join("Applications"), dir.join("stage"), dir.join("pack"));
        for d in [&apps, &stage, &pack] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::create_dir_all(apps.join("Pill.app")).unwrap();
        std::fs::write(apps.join("Pill.app/v"), "0.1.0").unwrap();
        std::fs::create_dir_all(pack.join("Pill.app")).unwrap();
        std::fs::write(pack.join("Pill.app/v"), "0.2.0").unwrap();
        let tarball = stage.join("pill-desktop.tar.gz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&tarball).arg("-C").arg(&pack).arg("Pill.app").status().unwrap().success());
        // A pid that is gone: the helper does not wait.
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        let pid = gone.id();
        gone.wait().unwrap();
        let swap = |sum: &str| std::process::Command::new("/bin/sh").arg("-c").arg(SWAP_SCRIPT).arg("pill-swap").arg(pid.to_string()).arg(&tarball).arg(apps.join("Pill.app")).arg(&stage).arg(sum).arg("").status().unwrap();
        // Not the build that was checked: the app is left as it is, and the staged one dropped.
        let (whole, sum) = (std::fs::read(&tarball).unwrap(), pill_release::trust::sha256_file(&tarball).unwrap());
        for wrong in ["", &"0".repeat(64)] {
            assert!(!swap(wrong).success());
            assert_eq!(std::fs::read_to_string(apps.join("Pill.app/v")).unwrap(), "0.1.0");
            assert!(!stage.exists() && !apps.join(".Pill.app.pill-old").exists());
            std::fs::create_dir_all(&stage).unwrap();
            std::fs::write(&tarball, &whole).unwrap();
        }
        assert!(swap(&sum).success());
        assert_eq!(std::fs::read_to_string(apps.join("Pill.app/v")).unwrap(), "0.2.0");
        assert_eq!(std::fs::read_to_string(apps.join(".Pill.app.pill-old/v")).unwrap(), "0.1.0");
        assert!(!stage.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What [`swap_held_to`] left: whether the helper took the build, and the app now in place.
    #[cfg(unix)]
    struct Swapped {
        took: bool,
        now: PathBuf,
        dir: PathBuf,
    }

    /// Runs `script` as [`apply_on_quit`] does, with the app at `from` packed as the staged build and an app of an
    /// `old` file in place, the new one held to `requirement`.
    #[cfg(unix)]
    fn swap_held_to(script: &str, tag: &str, from: &Path, requirement: &str) -> Swapped {
        let dir = std::env::temp_dir().join(format!("pill-desktop-held-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (now, stage) = (dir.join("Applications/Pill.app"), dir.join("stage"));
        std::fs::create_dir_all(&now).unwrap();
        std::fs::create_dir_all(&stage).unwrap();
        std::fs::write(now.join("old"), "0.1.0").unwrap();
        let tarball = stage.join("pill-desktop.tar.gz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&tarball).arg("-C").arg(from.parent().unwrap()).arg(from.file_name().unwrap()).status().unwrap().success());
        let sum = pill_release::trust::sha256_file(&tarball).unwrap();
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        let pid = gone.id();
        gone.wait().unwrap();
        let took = std::process::Command::new("/bin/sh").arg("-c").arg(script).arg("pill-swap").arg(pid.to_string()).arg(&tarball).arg(&now).arg(&stage).arg(sum).arg(requirement).status().unwrap().success();
        // Taken or not, nothing half done is left: no stage, and no copy beside the app.
        assert!(!stage.exists());
        assert!(!std::fs::read_dir(now.parent().unwrap()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".pill-swap.")));
        assert_eq!(now.join("old").exists(), !took);
        assert_eq!(old_of(&now).exists(), took);
        Swapped { took, now, dir }
    }

    /// `codesign` reads `-R <requirement>`, the requirement starting with `=`. `-R=<requirement>` it reads as
    /// `==…`, an error for every app there is.
    #[cfg(unix)]
    #[test]
    fn the_swap_helper_hands_codesign_the_requirement_as_an_argument_of_its_own() {
        use std::os::unix::fs::PermissionsExt;
        assert!(SWAP_SCRIPT.contains(r#"/usr/bin/codesign --verify --deep --strict -R "$requirement" "$swap""#) && !SWAP_SCRIPT.contains("-R="));
        let dir = std::env::temp_dir().join(format!("pill-desktop-codesign-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let new = dir.join("pack/Pill.app");
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("new"), "0.2.0").unwrap();
        let requirement = requirement_from("TeamIdentifier=AB12CD34EF\n").unwrap();
        assert!(requirement.starts_with("=identifier "));
        // In codesign's place: writes down each argument it is given, and answers as told.
        let (stand_in, given) = (dir.join("codesign"), dir.join("given"));
        for (tag, status) in [("yes", 0), ("no", 3)] {
            std::fs::write(&stand_in, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nexit {status}\n", given.display())).unwrap();
            std::fs::set_permissions(&stand_in, std::fs::Permissions::from_mode(0o700)).unwrap();
            let script = SWAP_SCRIPT.replace("/usr/bin/codesign", &format!("'{}'", stand_in.display()));
            let swapped = swap_held_to(&script, tag, &new, &requirement);
            assert_eq!((swapped.took, swapped.now.join("new").exists()), (status == 0, status == 0), "{tag}");
            let said = std::fs::read_to_string(&given).unwrap();
            let args: Vec<&str> = said.lines().collect();
            assert_eq!(args[..5], ["--verify", "--deep", "--strict", "-R", requirement.as_str()], "{tag}");
            assert!(args.len() == 6 && args[5].contains("/Applications/.pill-swap."), "{args:?}");
            std::fs::remove_dir_all(&swapped.dir).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The real `codesign`, over an app signed here (ad hoc, so by no team): one that meets the requirement is swapped
    /// in; another app, or one no such team signed, is not. A system app would not do: a copy of one is no longer valid.
    #[cfg(target_os = "macos")]
    #[test]
    fn codesign_itself_holds_the_new_app_to_its_requirement() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-signed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = dir.join("Pill.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::copy("/usr/bin/true", app.join("Contents/MacOS/pill-desktop")).unwrap();
        let plist = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{IDENTIFIER}</string><key>CFBundleExecutable</key><string>pill-desktop</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>");
        std::fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        assert!(std::process::Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&app).status().unwrap().success());
        for (tag, requirement, takes) in [
            ("meets", format!("=identifier \"{IDENTIFIER}\""), true),
            ("another-app", "=identifier \"com.example.other\"".to_owned(), false),
            ("no-such-team", requirement_from("TeamIdentifier=AB12CD34EF").unwrap(), false),
        ] {
            let swapped = swap_held_to(SWAP_SCRIPT, tag, &app, &requirement);
            assert_eq!((swapped.took, swapped.now.join("Contents/Info.plist").exists()), (takes, takes), "{tag}");
            std::fs::remove_dir_all(&swapped.dir).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A build staged as [`UpdaterService::fetch_part`] leaves it: `body` under a manifest of `channel` signed by `key`.
    fn put(data: &Path, version: &str, channel: &str, key: &str, body: &[u8]) -> PathBuf {
        let at = folder(data).join(version);
        std::fs::create_dir_all(folder(data)).unwrap();
        crate::files_native::ensure_private_dir(&at).unwrap();
        let name = format!("pill-desktop-v{version}-linux-x86_64.tar.gz");
        std::fs::write(at.join(&name), body).unwrap();
        let mut build = artifact(&name, "linux", "x86_64", "desktop");
        build.sha256 = pill_release::trust::sha256_file(&at.join(&name)).unwrap();
        build.size = body.len() as u64;
        let mut m = manifest(version, 1, vec![build.clone()]);
        m.channel = channel.into();
        let (bytes, sig) = signed(&m, key);
        say_staged(&at, channel, &build, version, &Signed { manifest: bytes, signature: sig }, None).unwrap();
        at.join(name)
    }

    #[test]
    fn only_a_newer_build_its_signed_manifest_names_is_used() {
        let data = std::env::temp_dir().join(format!("pill-desktop-staged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let mut state = TrustState::with_root(test::root());
        let mut redpill_root = test::root();
        redpill_root.keys = vec![pill_release::RootKey { id: "test-redpill-primary".into(), key: test::openssh(&test::redpill_primary()), require_uv: false, device: None }];
        state.set_channel_root("redpill", redpill_root).unwrap();
        let on = |channel: &str| staged(&data, channel, current(), &state, slsa::Mode::Enforce, "linux", "x86_64", |_| true);
        assert_eq!(on("stable"), None, "nothing staged");

        let good = put(&data, "99.0.0", "stable", "primary", b"good");
        put(&data, "0.0.1", "stable", "primary", b"old");
        // Swapped after staging, and the note beside it made to match: the manifest still says otherwise.
        let swapped = put(&data, "99.1.0", "stable", "primary", b"signed");
        std::fs::write(&swapped, b"swapped").unwrap();
        let sum = pill_release::trust::sha256_file(&swapped).unwrap();
        std::fs::write(swapped.with_file_name("ready.json"), serde_json::json!({ "version": "99.1.0", "channel": "stable", "name": swapped.file_name().unwrap().to_str(), "sha256": sum, "size": 7 }).to_string()).unwrap();
        // The manifest made to match too, which only its signer could: a stranger's, or edited under the good signature.
        put(&data, "99.2.0", "stable", "stranger", b"stranger's");
        let edited = put(&data, "99.3.0", "stable", "primary", b"edited").with_file_name(MANIFEST_FILE);
        let text = std::fs::read_to_string(&edited).unwrap();
        std::fs::write(&edited, text.replace("99.3.0", "99.3.1")).unwrap();
        // No manifest (a shell before this one), or a good release's under another version's name.
        std::fs::remove_file(put(&data, "99.4.0", "stable", "primary", b"none").with_file_name(MANIFEST_FILE)).unwrap();
        std::fs::remove_file(put(&data, "99.5.0", "stable", "primary", b"no sig").with_file_name(SIGNATURE_FILE)).unwrap();
        put(&data, "99.6.0", "stable", "primary", b"moved");
        std::fs::rename(folder(&data).join("99.6.0"), folder(&data).join("99.7.0")).unwrap();

        let best = on("stable").unwrap();
        assert_eq!((best.version.as_str(), &best.file), ("99.0.0", &good));
        assert_eq!(best.sha256, pill_release::trust::sha256_file(&good).unwrap());
        assert_eq!(staged(&data, "stable", current(), &state, slsa::Mode::Enforce, "linux", "aarch64", |_| true), None, "another system's");
        #[cfg(unix)]
        {
            // A link in a version's place is not looked through.
            let elsewhere = data.join("elsewhere");
            std::fs::rename(folder(&data).join("99.0.0"), &elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, folder(&data).join("99.0.0")).unwrap();
            assert_eq!(on("stable"), None);
            std::fs::remove_file(folder(&data).join("99.0.0")).unwrap();
            std::fs::rename(&elsewhere, folder(&data).join("99.0.0")).unwrap();
        }

        // A Redpill build staged before a switch back to stable is left alone, and stable's before a switch to it.
        assert!(on("redpill").is_none());
        put(&data, "99.8.0-redpill.1", "redpill", "redpill-primary", b"red");
        assert_eq!(on("stable").unwrap().version, "99.0.0");
        assert_eq!(on("redpill").unwrap().version, "99.8.0-redpill.1");
        // Said to be stable's by its note alone: its manifest is not.
        let note = folder(&data).join("99.8.0-redpill.1/ready.json");
        let text = std::fs::read_to_string(&note).unwrap();
        std::fs::write(&note, text.replace("\"channel\":\"redpill\"", "\"channel\":\"stable\"")).unwrap();
        assert_eq!(on("stable").unwrap().version, "99.0.0");
        assert_eq!((last_check_file("stable").as_str(), last_check_file("redpill").as_str()), ("last-check", "last-check-redpill"));
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn what_is_staged_is_this_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let data = std::env::temp_dir().join(format!("pill-desktop-stage-modes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        // The folder an earlier shell made, open to others.
        std::fs::create_dir_all(folder(&data).join("99.0.0")).unwrap();
        for dir in [folder(&data), folder(&data).join("99.0.0")] {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        }
        crate::files_native::ensure_private_dir(&folder(&data)).unwrap();
        let build = put(&data, "99.0.0", "stable", "primary", b"good");
        for dir in [folder(&data), folder(&data).join("99.0.0")] {
            assert_eq!(mode(&dir), 0o700, "{}", dir.display());
        }
        for name in ["ready.json", MANIFEST_FILE, SIGNATURE_FILE] {
            assert_eq!(mode(&build.with_file_name(name)), 0o600, "{name}");
        }
        // The download's own file, over one left there and never through a link.
        let part = build.with_extension("part");
        let elsewhere = data.join("elsewhere");
        std::fs::write(&elsewhere, b"mine").unwrap();
        std::os::unix::fs::symlink(&elsewhere, &part).unwrap();
        std::io::Write::write_all(&mut create_private(&part).unwrap(), b"new").unwrap();
        assert_eq!((mode(&part), std::fs::read(&part).unwrap(), std::fs::read(&elsewhere).unwrap()), (0o600, b"new".to_vec(), b"mine".to_vec()));
        // A link in the folder's place is refused.
        std::os::unix::fs::symlink(&data, folder(&data).join("99.1.0")).unwrap();
        assert!(crate::files_native::ensure_private_dir(&folder(&data).join("99.1.0")).is_err());
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_new_app_is_held_to_the_team_that_signed_this_one() {
        let said = "Executable=/Applications/Pill.app/Contents/MacOS/pill-desktop\nIdentifier=dev.pill.app\nAuthority=Developer ID Application: Example (AB12CD34EF)\nTeamIdentifier=AB12CD34EF\n";
        assert_eq!(requirement_from(said).unwrap(), "=identifier \"dev.pill.app\" and anchor apple generic and certificate leaf[subject.OU] = \"AB12CD34EF\"");
        for none in ["Signature=adhoc\nTeamIdentifier=not set\n", "/Applications/Pill.app: code object is not signed at all\n", "TeamIdentifier=\n", "TeamIdentifier=AB12CD34E\"\n", ""] {
            assert_eq!(requirement_from(none), None, "{none:?}");
        }
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], IDENTIFIER);
    }

    /// Where a test's releases are had from: its own server on loopback,
    /// signed with the test keys.
    #[derive(Clone)]
    pub struct Mirror {
        pub base: String,
        pub root: pill_release::Root,
        /// What the new app's signature is held to: nothing, unless a test says.
        pub requirement: Result<String, String>,
        pub mode: slsa::Mode,
    }

    fn mirror(base: String) -> Mirror {
        Mirror { base, root: test::root(), requirement: Ok(String::new()), mode: slsa::Mode::Enforce }
    }

    /// What the server answers a path with.
    #[derive(Clone)]
    enum Answer {
        Whole(Vec<u8>),
        /// In pieces, a moment between them.
        Slowly(Vec<u8>),
        /// Its length said, and the line cut half way.
        Cut(Vec<u8>),
        /// Whole, once the test says so.
        Held(Vec<u8>, Arc<AtomicBool>),
    }

    #[derive(Clone, Default)]
    struct Server {
        paths: Arc<Mutex<std::collections::HashMap<String, Answer>>>,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        /// Served until the test's process ends.
        fn start() -> (Server, Source) {
            let server = Server::default();
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let serving = server.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let server = serving.clone();
                    std::thread::spawn(move || server.answer(stream));
                }
            });
            (server, Source { test: Some(mirror(base)) })
        }

        fn answer(&self, mut stream: std::net::TcpStream) {
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") {
                match stream.read(&mut byte) {
                    Ok(1) => head.push(byte[0]),
                    _ => return,
                }
            }
            let path = String::from_utf8_lossy(&head).split(' ').nth(1).unwrap_or_default().to_owned();
            lock(&self.asked).push(path.clone());
            let Some(answer) = lock(&self.paths).get(&path).cloned() else {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                return;
            };
            if let Answer::Held(_, go) = &answer {
                until("the test lets it answer", || go.load(Ordering::SeqCst));
            }
            let (Answer::Whole(body) | Answer::Slowly(body) | Answer::Cut(body) | Answer::Held(body, _)) = &answer;
            let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).as_bytes());
            match &answer {
                Answer::Whole(body) | Answer::Held(body, _) => drop(stream.write_all(body)),
                Answer::Cut(body) => drop(stream.write_all(&body[..body.len() / 2])),
                Answer::Slowly(body) => {
                    for piece in body.chunks(CHUNK) {
                        if stream.write_all(piece).is_err() {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(15));
                    }
                }
            }
        }

        fn put(&self, path: &str, answer: Answer) {
            lock(&self.paths).insert(path.to_owned(), answer);
        }

        /// What `path` is answered with waits for what this gives to be set.
        fn hold(&self, path: &str) -> Arc<AtomicBool> {
            let go = Arc::new(AtomicBool::new(false));
            let mut paths = lock(&self.paths);
            let Some(Answer::Whole(body)) = paths.get(path).cloned() else { panic!("{path}: nothing whole to hold") };
            paths.insert(path.to_owned(), Answer::Held(body, go.clone()));
            go
        }

        /// How many times `path` was asked for.
        fn asked(&self, path: &str) -> usize {
            lock(&self.asked).iter().filter(|p| *p == path).count()
        }

        /// `version` as `channel`'s newest, signed: its desktop build for
        /// this system when there is one, at `/build.tar.gz`.
        fn publish(&self, source: &Source, channel: &str, version: &str, seq: u64, build: Option<&[u8]>) {
            self.publish_until(source, channel, version, seq, build, now_secs() + 86_400);
        }

        fn publish_until(&self, source: &Source, channel: &str, version: &str, seq: u64, build: Option<&[u8]>, expires_at: u64) {
            let base = &source.test.as_ref().unwrap().base;
            let artifacts = build
                .map(|build| {
                    // A name of its own: tests run side by side.
                    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                    let at = std::env::temp_dir().join(format!("pill-desktop-sha-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
                    std::fs::write(&at, build).unwrap();
                    let sha256 = pill_release::trust::sha256_file(&at).unwrap();
                    std::fs::remove_file(&at).unwrap();
                    let name = format!("pill-desktop-v{version}-{}-{}.tar.gz", this_os(), this_arch());
                    Artifact { name, os: this_os().into(), arch: this_arch().into(), kind: "desktop".into(), sha256, size: build.len() as u64, url: format!("{base}/build.tar.gz"), mirrors: vec![] }
                })
                .into_iter()
                .collect();
            let mut m = manifest(version, seq, artifacts);
            (m.channel, m.published_at, m.expires_at, m.notes) = (channel.into(), now_secs() - 60, expires_at, "## Calmer updates".into());
            let (bytes, sig) = signed(&m, "primary");
            self.put(&format!("/channels/{channel}.json"), Answer::Whole(bytes));
            self.put(&format!("/channels/{channel}.json.sig"), Answer::Whole(sig.into_bytes()));
        }
    }

    /// A folder of the test's own, gone with it.
    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-updater-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("data")).unwrap();
            std::fs::create_dir_all(dir.join("Applications")).unwrap();
            Scratch(dir)
        }
        fn data(&self) -> PathBuf {
            self.0.join("data")
        }
        /// `0.1.0`, installed.
        fn app(&self) -> PathBuf {
            let app = self.0.join("Applications/Pill.app");
            if !app.exists() {
                self.program(&app, "0.1.0");
            }
            app
        }
        /// A `Pill.app` whose program says, when it runs, which version ran.
        fn program(&self, app: &Path, version: &str) {
            let bin = app.join("Contents/MacOS");
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(app.join("Contents/version"), version).unwrap();
            let ran = self.0.join("ran");
            std::fs::write(bin.join("pill-desktop"), format!("#!/bin/sh\necho {version} >>'{}'\n", ran.display())).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(bin.join("pill-desktop"), std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        /// The signed build of `version`: a `Pill.app` with a few megabytes
        /// that do not compress in it.
        fn build(&self, version: &str) -> Vec<u8> {
            let pack = self.0.join(format!("pack-{version}"));
            self.program(&pack.join("Pill.app"), version);
            let mut x: u32 = 7;
            let noise: Vec<u8> = (0..3_000_000u32)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x as u8
                })
                .collect();
            std::fs::write(pack.join("Pill.app/Contents/noise"), noise).unwrap();
            let tarball = self.0.join(format!("{version}.tar.gz"));
            assert!(std::process::Command::new("tar").arg("-czf").arg(&tarball).arg("-C").arg(&pack).arg("Pill.app").status().unwrap().success());
            std::fs::read(&tarball).unwrap()
        }
        fn service(&self, source: &Source) -> Arc<UpdaterService> {
            Arc::new(UpdaterService::of(&self.data(), "0.1.0", Some(self.app()), source.clone(), None))
        }
        fn parts(&self) -> usize {
            let folders = std::fs::read_dir(folder(&self.data())).into_iter().flatten().flatten().filter(|e| e.path().is_dir());
            folders.flat_map(|e| std::fs::read_dir(e.path()).unwrap().flatten()).filter(|f| f.path().extension().is_some_and(|x| x == "part")).count()
        }
        #[cfg(unix)]
        fn version(&self) -> String {
            std::fs::read_to_string(self.app().join("Contents/version")).unwrap()
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The last countdown of `service` made to end now, as if it had been waited out.
    fn wait_out(service: &UpdaterService) {
        lock(&service.inner).countdown.as_mut().expect("a countdown").lasts = Duration::ZERO;
    }

    /// How many times `service` would have quit Pill.
    fn quits(service: &UpdaterService) -> Arc<AtomicU64> {
        let quits: Arc<AtomicU64> = Arc::default();
        let to = quits.clone();
        service.on_due(move || {
            to.fetch_add(1, Ordering::SeqCst);
        });
        quits
    }

    /// `0.2.0` published, found and not downloaded.
    fn offered(name: &str) -> (Scratch, Server, Source, Arc<UpdaterService>) {
        let scratch = Scratch::new(name);
        let (server, source) = Server::start();
        let build = scratch.build("0.2.0");
        server.put("/build.tar.gz", Answer::Whole(build.clone()));
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        let service = scratch.service(&source);
        assert_eq!(service.check(None).unwrap().phase, Phase::Available);
        (scratch, server, source, service)
    }

    /// An update a person asked for: once it is ready Pill restarts into it by
    /// itself, half a minute later, with no page there to time it, and once.
    #[test]
    fn an_update_asked_for_restarts_by_itself() {
        let (_scratch, _server, _source, service) = offered("countdown");
        let quits = quits(&service);
        let before = now_ms();
        assert_eq!(service.download(true).unwrap().restart_at, None, "nothing counts before it is ready");
        let state = settled(&service);
        let at = state.restart_at.expect("it counts down as it is ready");
        assert!((before + AUTO_RESTART_DELAY_MS..=now_ms() + AUTO_RESTART_DELAY_MS).contains(&at));
        // Looked at again, asked again, or scheduled: it comes when it was to.
        assert_eq!(service.check(None).unwrap().restart_at, Some(at));
        assert_eq!(service.download(true).unwrap().restart_at, Some(at));
        assert_eq!(service.schedule_restart(1, true).unwrap().0.restart_at, Some(at));
        assert_eq!(quits.load(Ordering::SeqCst), 0);
        wait_out(&service);
        until("Pill quits", || quits.load(Ordering::SeqCst) == 1);
        let state = service.state();
        assert_eq!((state.phase, state.restart_at), (Phase::Restarting, None));
        assert!(service.relaunch.load(Ordering::SeqCst), "and opens again");
        assert!(!service.cancel_restart(false).1, "too late to call it off");
        std::thread::sleep(COUNT_EVERY * 2);
        assert_eq!(quits.load(Ordering::SeqCst), 1);
    }

    /// Had ahead of time, it waits for a person: nothing restarts Pill.
    #[test]
    fn an_update_had_ahead_of_time_only_waits() {
        let (_scratch, _server, _source, service) = offered("ahead");
        service.download(false).unwrap();
        assert_eq!((settled(&service).phase, service.state().restart_at), (Phase::Ready, None));
        service.ripen();
        assert_eq!(service.state().restart_at, None);
        // Asked for while it is there already, or while it still comes, it is a person's.
        assert!(service.download(true).unwrap().restart_at.is_some());
    }

    /// Called off, the update stays ready and auto-update never counts down to
    /// that version again; the person still restarts, now or by asking again.
    #[test]
    fn a_restart_called_off_stays_off() {
        let (_scratch, _server, _source, service) = offered("called-off");
        let quits = quits(&service);
        service.download(true).unwrap();
        settled(&service);
        let (state, off) = service.cancel_restart(false);
        assert_eq!((state.phase, state.restart_at, off), (Phase::Ready, None, true));
        assert_eq!(service.schedule_restart(1, true).unwrap_err(), PUT_OFF);
        assert_eq!(service.check(None).unwrap().phase, Phase::Ready);
        assert_eq!(service.schedule_restart(1, true).unwrap_err(), PUT_OFF, "nor after another look");
        service.set_channel("redpill").unwrap();
        service.set_channel("stable").unwrap();
        assert_eq!((service.state().phase, service.schedule_restart(1, true).unwrap_err().as_str()), (Phase::Ready, PUT_OFF), "nor after another channel");
        std::thread::sleep(COUNT_EVERY * 2);
        assert_eq!(quits.load(Ordering::SeqCst), 0);
        assert!(service.download(true).unwrap().restart_at.is_some(), "asked for again, it counts");
        // Restart now: at once, and what was counted goes with it.
        assert!(service.ready_to_restart().unwrap().1);
        assert_eq!(service.asked.load(Ordering::SeqCst), 0);
        std::thread::sleep(COUNT_EVERY * 2);
        assert_eq!((service.state().phase, quits.load(Ordering::SeqCst)), (Phase::Restarting, 0), "whoever asked quits it, once");
    }

    /// Auto-update takes back its own countdown alone, and may ask again; one
    /// a person asked for, or took over, is theirs.
    #[test]
    fn auto_update_takes_back_only_its_own() {
        let (_scratch, _server, _source, service) = offered("own");
        assert!(!service.schedule_restart(1_000, true).unwrap().1, "nothing is ready yet");
        service.download(false).unwrap();
        settled(&service);
        assert!(service.schedule_restart(60_000, true).unwrap().0.restart_at.is_some());
        assert_eq!(service.cancel_restart(true).0.restart_at, None);
        assert!(service.schedule_restart(60_000, true).unwrap().0.restart_auto, "it may ask again, and it is said to be auto-update's");
        // A person asks for it since: theirs, which the hub is told at once.
        let told: Arc<Mutex<Vec<(bool, bool)>>> = Arc::default();
        let to = told.clone();
        service.on_state(move |state| lock(&to).push((state.restart_at.is_some(), state.restart_auto)));
        service.download(true).unwrap();
        assert_eq!(*lock(&told), [(true, false)]);
        assert!(service.cancel_restart(true).0.restart_at.is_some(), "a person asked for it since");
        let (state, _) = service.cancel_restart(false);
        assert_eq!((state.restart_at, state.restart_auto), (None, false));
        // The same where it is asked for as a restart to come.
        lock(&service.inner).put_off = None;
        assert!(service.schedule_restart(60_000, true).unwrap().0.restart_auto);
        assert!(!service.schedule_restart(60_000, false).unwrap().0.restart_auto);
        assert_eq!(lock(&told).last(), Some(&(true, false)));
        service.cancel_restart(false);
        // Set ahead no further than it may be.
        let at = service.schedule_restart(u64::MAX, false).unwrap().0.restart_at.unwrap();
        assert!(at <= now_ms() + DELAY_MOST_MS);
    }

    /// While a press of Restart is decided (its build is read whole first) a
    /// Cancel is told it is too late, not that it went; while a countdown that
    /// ran out is, it still goes.
    #[test]
    fn a_cancel_is_never_said_to_have_gone_once_a_restart_was_pressed() {
        let (_scratch, _server, _source, service) = offered("pressed");
        service.download(true).unwrap();
        settled(&service);
        // Held where the press waits for its turn to read the build.
        let turn = lock(&service.restarting);
        let pressed = std::thread::spawn({
            let service = service.clone();
            move || service.ready_to_restart().unwrap()
        });
        until("the press", || service.asked.load(Ordering::SeqCst) == 1);
        for auto in [false, true] {
            let (state, off) = service.cancel_restart(auto);
            assert!(!off && state.restart_at.is_some(), "too late, and it still counts");
        }
        assert!(!lock(&service.inner).is_put_off());
        drop(turn);
        assert!(pressed.join().unwrap().1, "it goes");
        assert_eq!((service.state().phase, service.asked.load(Ordering::SeqCst)), (Phase::Restarting, 0));
    }

    /// A countdown that ran out and is being decided is still called off.
    #[test]
    fn a_countdown_that_ran_out_is_still_called_off_while_its_build_is_read() {
        let (_scratch, _server, _source, service) = offered("ran-out");
        let quits = quits(&service);
        service.download(true).unwrap();
        settled(&service);
        let turn = lock(&service.restarting);
        wait_out(&service);
        std::thread::sleep(COUNT_EVERY * 2);
        assert!(service.cancel_restart(false).1);
        drop(turn);
        std::thread::sleep(COUNT_EVERY * 2);
        assert_eq!((service.state().phase, quits.load(Ordering::SeqCst)), (Phase::Ready, 0));
    }

    /// A Cancel that lands after a newer version took the place of the one
    /// that counted down puts nothing off: that one was never called off.
    #[test]
    fn a_cancel_that_comes_late_puts_off_no_other_version() {
        let (_scratch, _server, _source, service) = offered("late");
        assert!(service.cancel_restart(false).1);
        assert!(!lock(&service.inner).is_put_off());
        assert_eq!(service.download(false).unwrap().phase, Phase::Downloading, "auto-update still takes it");
        settled(&service);
        service.schedule_restart(60_000, true).unwrap();
        // Another version is what is ready now: what counted down to the one before is gone.
        let mut inner = lock(&service.inner);
        inner.offer = None;
        inner.version = Some("0.3.0".into());
        inner.at(Phase::Ready, None);
        assert!(inner.countdown.is_none());
    }

    /// A download the person stopped is not begun again by itself.
    #[test]
    fn a_download_stopped_is_taken_again_only_by_the_person() {
        let (scratch, server, _source, service) = offered("stopped");
        server.put("/build.tar.gz", Answer::Slowly(std::fs::read(scratch.0.join("0.2.0.tar.gz")).unwrap()));
        service.download(true).unwrap();
        service.cancel();
        assert_eq!(service.download(false).unwrap_err(), PUT_OFF);
        assert_eq!(service.check(None).unwrap().phase, Phase::Available);
        assert_eq!(service.download(false).unwrap_err(), PUT_OFF, "nor after another look");
        assert_eq!(service.download(true).unwrap().phase, Phase::Downloading);
    }

    /// The build changed on the disk while it counted down: Pill does not quit
    /// for it, and says why. Nor does it for one called off as it was read.
    #[test]
    fn a_countdown_ends_in_a_restart_only_if_the_update_still_holds() {
        let (_scratch, _server, _source, service) = offered("holds");
        let quits = quits(&service);
        service.download(true).unwrap();
        settled(&service);
        let id = lock(&service.inner).counting().unwrap().id;
        service.cancel_restart(false);
        service.download(true).unwrap();
        assert!(!service.restart_into(Some(id)).unwrap().1, "one called off, whatever came after it");
        assert_eq!(service.state().phase, Phase::Ready);
        let staged = service.held("stable", |_| true).unwrap();
        std::fs::write(&staged.file, b"not what was signed").unwrap();
        wait_out(&service);
        until("it says why", || service.state().phase == Phase::Error);
        let state = service.state();
        assert_eq!((state.error_code, state.restart_at), (Some("verify_failed"), None));
        assert_eq!(quits.load(Ordering::SeqCst), 0);
        assert!(!service.relaunch.load(Ordering::SeqCst));
    }

    /// Every state told, in order.
    #[cfg(unix)]
    fn heard(service: &UpdaterService) -> Arc<Mutex<Vec<UpdaterState>>> {
        let all: Arc<Mutex<Vec<UpdaterState>>> = Arc::default();
        let to = all.clone();
        service.on_state(move |state| lock(&to).push(state.clone()));
        all
    }

    fn until(what: &str, mut so: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !so() {
            assert!(Instant::now() < end, "never: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn settled(service: &UpdaterService) -> UpdaterState {
        until("the download settles", || !matches!(service.state().phase, Phase::Downloading | Phase::Verifying));
        service.state()
    }

    /// The helper run as at a quit: `app` stands in for the app that is still
    /// running, `path` first on its PATH.
    #[cfg(unix)]
    fn swapped(pid: u32, build: &Staged, target: &Path, relaunch: bool, path: &Path) -> std::process::ExitStatus {
        let path = format!("{}:{}", path.display(), std::env::var("PATH").unwrap());
        swap_command(pid, build, target, build.file.parent().unwrap(), "", relaunch).env("PATH", path).status().unwrap()
    }

    /// `open`, as macOS has it, for a bundle whose program can run here.
    #[cfg(unix)]
    fn tools(scratch: &Scratch) -> PathBuf {
        let bin = scratch.0.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        crate::test_programs::write_program(&bin.join("open"), "#!/bin/sh\n[ \"$1\" = -n ] || exit 2\nexec \"$2/Contents/MacOS/pill-desktop\"\n");
        bin
    }

    /// A Pill on a data folder of its own opens again on that one, and any other as it always did.
    #[cfg(unix)]
    #[test]
    fn a_pill_on_another_data_folder_opens_again_on_it() {
        use std::ffi::OsString;
        assert!(data_dir_for_open(None).is_empty() && data_dir_for_open(Some(OsString::new())).is_empty());
        assert_eq!(data_dir_for_open(Some("/tmp/a b".into())), ["--env", "PILL_DESKTOP_DATA_DIR=/tmp/a b"]);

        let scratch = Scratch::new("open-again");
        let (target, stage, bin, told) = (scratch.0.join("Pill.app"), scratch.0.join("stage"), scratch.0.join("bin"), scratch.0.join("told"));
        for dir in [&target, &bin] {
            std::fs::create_dir_all(dir).unwrap();
        }
        crate::test_programs::write_program(&bin.join("open"), &format!("#!/bin/sh\nprintf '%s\\n' \"$@\" >'{}'\n", told.display()));
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        // No build there: the swap is refused, and the app opened all the same.
        let build = Staged { version: "0.2.0".into(), file: stage.join("none"), sha256: "0".repeat(64) };
        for (given, args) in [(None, vec!["-n"]), (Some(""), vec!["-n"]), (Some("/tmp/a b"), vec!["-n", "--env", "PILL_DESKTOP_DATA_DIR=/tmp/a b"])] {
            std::fs::create_dir_all(&stage).unwrap();
            let _ = std::fs::remove_file(&told);
            let mut command = swap_command(gone_pid(), &build, &target, &stage, "", true);
            command.env("PATH", &path).env_remove(crate::data_dir::OVERRIDE);
            if let Some(given) = given {
                command.env(crate::data_dir::OVERRIDE, given);
            }
            assert!(!command.status().unwrap().success());
            let said = std::fs::read_to_string(&told).unwrap();
            assert_eq!(said.lines().collect::<Vec<_>>(), [args, vec![target.to_str().unwrap()]].concat(), "{given:?}");
        }
    }

    #[cfg(unix)]
    fn gone_pid() -> u32 {
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        gone.wait().unwrap();
        gone.id()
    }

    /// The whole way, against a server of its own and a signed build: a look
    /// that fails, one that finds it, a download stopped and taken up again,
    /// a staged build tampered with, the swap and Pill opened again, and the
    /// new one kept or the old one put back.
    #[cfg(unix)]
    #[test]
    fn an_update_goes_from_a_failed_look_to_the_new_app_running() {
        let scratch = Scratch::new("e2e");
        let (server, source) = Server::start();
        let service = scratch.service(&source);
        let heard = heard(&service);
        let last_check = folder(&scratch.data()).join("last-check");
        assert_eq!(service.state(), UpdaterState { current_version: "0.1.0".into(), channel: "stable".into(), channel_pinned: false, install_mode: InstallMode::SelfUpdate, phase: Phase::Idle, version: None, published_at: None, notes: None, bytes_done: None, bytes_total: None, checked_at: None, error_code: None, restart_at: None, restart_auto: false });

        // Nothing published: the look fails, and is no look.
        let state = service.check(None).unwrap();
        assert_eq!((state.phase, state.error_code, state.checked_at), (Phase::Error, Some("fetch_failed"), None));
        assert!(!last_check.exists(), "a look that failed is not kept as one");

        // Published: found by the next look, at once.
        let build = scratch.build("0.2.0");
        server.put("/build.tar.gz", Answer::Slowly(build.clone()));
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        lock(&heard).clear();
        let state = service.check(None).unwrap();
        assert_eq!((state.phase, state.version.as_deref(), state.error_code), (Phase::Available, Some("0.2.0"), None));
        assert_eq!((state.bytes_total, state.notes.as_deref()), (Some(build.len() as u64), Some("## Calmer updates")));
        assert!(state.published_at.is_some() && state.checked_at.is_some());
        assert!(last_check.is_file(), "one that went through is");
        assert_eq!(lock(&heard).iter().map(|s| s.phase).collect::<Vec<_>>(), [Phase::Checking, Phase::Available]);
        assert_eq!(server.asked("/build.tar.gz"), 0, "nothing is downloaded until it is asked for");

        // Taken, and stopped on the way: offered again, and nothing left of it.
        lock(&heard).clear();
        assert_eq!(service.download(false).unwrap().phase, Phase::Downloading);
        assert_eq!(service.download(false).unwrap().phase, Phase::Downloading, "asked again, it goes on");
        until("half a megabyte", || service.state().bytes_done.is_some_and(|done| done > 500_000));
        assert_eq!(service.check(None).unwrap().phase, Phase::Downloading, "no look in its way");
        assert_eq!(service.cancel().phase, Phase::Available, "at once");
        assert_eq!(service.state().error_code, None);
        until("its part goes", || scratch.parts() == 0);
        assert_eq!(service.state().phase, Phase::Available, "nothing of the one stopped comes after");
        assert!(!folder(&scratch.data()).join("0.2.0/ready.json").exists());
        assert_eq!(server.asked("/build.tar.gz"), 1);

        // Taken again, whole: its bytes rise, it is checked, and it is ready.
        lock(&heard).clear();
        service.download(true).unwrap();
        let state = settled(&service);
        assert_eq!((state.phase, state.version.as_deref(), state.error_code), (Phase::Ready, Some("0.2.0"), None));
        let states = lock(&heard).clone();
        let bytes: Vec<u64> = states.iter().filter(|s| s.phase == Phase::Downloading).filter_map(|s| s.bytes_done).collect();
        assert_eq!((bytes.first(), bytes.last()), (Some(&0), Some(&(build.len() as u64))), "{bytes:?}");
        assert!(bytes.windows(2).all(|w| w[0] <= w[1]) && bytes.iter().filter(|b| **b > 0 && **b < build.len() as u64).count() >= 2, "it moves: {bytes:?}");
        assert!(bytes.len() < 40, "and is not said for each chunk: {}", bytes.len());
        let mut phases: Vec<Phase> = states.iter().map(|s| s.phase).collect();
        phases.dedup();
        assert_eq!(phases, [Phase::Downloading, Phase::Verifying, Phase::Ready]);
        assert_eq!(scratch.parts(), 0);

        // The staged build changed on the disk: Pill does not quit for it.
        let staged = service.held("stable", |_| true).unwrap();
        let tarball = staged.file.clone();
        std::fs::write(&tarball, b"not what was signed").unwrap();
        let (state, quit) = service.ready_to_restart().unwrap();
        assert_eq!((state.phase, state.error_code, quit), (Phase::Error, Some("verify_failed"), false));
        assert!(!service.relaunch.load(Ordering::SeqCst));
        // Tried again, it is had afresh.
        service.download(false).unwrap();
        assert_eq!(settled(&service).phase, Phase::Ready);
        assert_eq!(std::fs::read(&tarball).unwrap(), build);

        // Opened anew meanwhile (another launch): ready from the disk alone.
        let again = scratch.service(&source);
        again.take_staged();
        assert_eq!((again.state().phase, again.state().version.as_deref()), (Phase::Ready, Some("0.2.0")));

        // Restart: said, and once.
        let (state, quit) = service.ready_to_restart().unwrap();
        assert_eq!((state.phase, quit), (Phase::Restarting, true));
        assert!(!service.ready_to_restart().unwrap().1, "one quit");
        assert_eq!(service.check(None).unwrap().phase, Phase::Restarting);
        assert!(service.relaunch.load(Ordering::SeqCst));

        // The helper waits for the app to end, swaps, and opens the new one.
        let mut app = std::process::Command::new("sleep").arg("1").spawn().unwrap();
        let pid = app.id();
        let began = Instant::now();
        let reaped = std::thread::spawn(move || app.wait().unwrap());
        assert!(swapped(pid, &staged, &scratch.app(), true, &tools(&scratch)).success());
        reaped.join().unwrap();
        assert!(began.elapsed() >= Duration::from_millis(900), "it waited for the app to end");
        assert_eq!(scratch.version(), "0.2.0");
        let old = old_of(&scratch.app());
        assert_eq!(std::fs::read_to_string(old.join("Contents/version")).unwrap(), "0.1.0", "the old one is kept");
        assert!(!tarball.parent().unwrap().exists(), "what was staged goes");
        let ran = scratch.0.join("ran");
        until("the new app runs", || std::fs::read_to_string(&ran).is_ok_and(|t| t == "0.2.0\n"));
        assert!(std::fs::read_dir(scratch.0.join("Applications")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".pill-swap")));

        // On probation: it came up, and the old one goes; or it did not, and the old one is back.
        assert!(on_probation(&scratch.app()).is_some());
        let kept = scratch.0.join("kept");
        assert!(std::process::Command::new("cp").arg("-R").arg(&old).arg(&kept).status().unwrap().success());
        settle(&scratch.app(), true).unwrap();
        assert!(on_probation(&scratch.app()).is_none());
        assert_eq!(scratch.version(), "0.2.0");
        std::fs::rename(&kept, &old).unwrap();
        settle(&scratch.app(), false).unwrap();
        assert_eq!(scratch.version(), "0.1.0");
    }

    /// An AppImage is one file, run as it is.
    #[cfg(unix)]
    #[test]
    fn an_appimage_is_swapped_and_run_again() {
        let scratch = Scratch::new("appimage");
        let (stage, pack) = (scratch.0.join("stage"), scratch.0.join("pack"));
        let (target, ran) = (scratch.0.join("Applications/Pill.AppImage"), scratch.0.join("ran"));
        std::fs::create_dir_all(&stage).unwrap();
        std::fs::create_dir_all(&pack).unwrap();
        for (at, version) in [(&target, "0.1.0"), (&pack.join("Pill.AppImage"), "0.2.0")] {
            crate::test_programs::write_program(at, &format!("#!/bin/sh\necho {version} >>'{}'\n", ran.display()));
        }
        let tarball = stage.join("build.tar.gz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&tarball).arg("-C").arg(&pack).arg("Pill.AppImage").status().unwrap().success());
        let build = Staged { version: "0.2.0".into(), sha256: pill_release::trust::sha256_file(&tarball).unwrap(), file: tarball };
        assert!(swapped(gone_pid(), &build, &target, true, &scratch.0).success());
        until("the new one runs", || std::fs::read_to_string(&ran).is_ok_and(|t| t == "0.2.0\n"));
        assert!(old_of(&target).is_file());
    }

    /// Another program's AppImage is never taken for Pill's, and a link to
    /// Pill's own is followed to the file it names.
    #[cfg(unix)]
    #[test]
    fn only_the_appimage_this_program_runs_from_is_replaced() {
        let scratch = Scratch::new("own-appimage");
        let at = |name: &str| scratch.0.canonicalize().unwrap().join(name);
        for dir in ["mount/usr/bin", "mount-2/usr/bin", "share", "bin", "usr/bin"] {
            std::fs::create_dir_all(at(dir)).unwrap();
        }
        for file in ["mount/usr/bin/pill-desktop", "mount-2/usr/bin/pill-desktop", "usr/bin/pill-desktop", "share/Pill.AppImage"] {
            std::fs::write(at(file), "x").unwrap();
        }
        std::os::unix::fs::symlink(at("share/Pill.AppImage"), at("bin/pill")).unwrap();
        std::os::unix::fs::symlink(at("mount"), at("mounted")).unwrap();
        let own = |appimage: Option<&str>, appdir: Option<&str>, exe: &str| {
            let (appimage, appdir) = (appimage.map(at), appdir.map(at));
            own_appimage(appimage.as_deref().map(Path::as_os_str), appdir.as_deref().map(Path::as_os_str), Some(&at(exe)))
        };
        let (pill, exe) = (Some("share/Pill.AppImage"), "mount/usr/bin/pill-desktop");
        assert_eq!(own(pill, Some("mount"), exe), Some(at("share/Pill.AppImage")));
        assert_eq!(own(pill, Some("mounted"), exe), Some(at("share/Pill.AppImage")), "the mount named by a link");
        assert_eq!(own(Some("bin/pill"), Some("mount"), exe), Some(at("share/Pill.AppImage")), "the file, not the link to it");
        // Installed from a package, opened by another program's AppImage.
        assert_eq!(own(pill, Some("mount"), "usr/bin/pill-desktop"), None);
        assert_eq!(own(pill, Some("mount"), "mount-2/usr/bin/pill-desktop"), None, "a name that only begins the same");
        // One of the two alone, one that is not there, or a folder.
        assert_eq!(own(pill, None, exe), None);
        assert_eq!(own(None, Some("mount"), exe), None);
        assert_eq!(own(Some("share/gone.AppImage"), Some("mount"), exe), None);
        assert_eq!(own(Some("share"), Some("mount"), exe), None);
        assert_eq!(own(pill, Some("gone"), exe), None);
        let (exe, pill) = (at(exe), at("share/Pill.AppImage"));
        assert_eq!(own_appimage(Some(OsStr::new("Pill.AppImage")), Some(at("mount").as_os_str()), Some(&exe)), None, "a path from nowhere in particular");
        // Everything lies in `/`: it is no mount.
        for nowhere in ["/", "", "mount"] {
            assert_eq!(own_appimage(Some(pill.as_os_str()), Some(OsStr::new(nowhere)), Some(&exe)), None, "{nowhere:?}");
        }
        assert_eq!(own_appimage(Some(pill.as_os_str()), Some(at("mount").as_os_str()), None), None);
    }

    /// What an AppImage's start (`AppRun`) leaves in the environment.
    #[cfg(target_os = "linux")]
    fn mounted(mount: &Path) -> Vec<(OsString, OsString)> {
        let m = mount.display();
        [
            ("APPDIR", format!("{m}")),
            ("APPIMAGE", "/home/a/Pill.AppImage".into()),
            ("ARGV0", "Pill.AppImage".into()),
            ("OWD", "/home/a".into()),
            ("APPIMAGE_COMMAND", "pill".into()),
            ("APPIMAGE_EXTRACT_AND_RUN", "1".into()),
            ("PATH", format!("{m}/usr/bin/:{m}/usr/sbin/:/usr/local/bin:/usr/bin:/bin")),
            ("LD_LIBRARY_PATH", format!("{m}/usr/lib/:{m}/usr/lib/x86_64-linux-gnu/:")),
            ("XDG_DATA_DIRS", format!("{m}/usr/share/:/usr/local/share:/usr/share")),
            ("GTK_PATH", format!("{m}//usr/lib/gtk-3.0:{m}-2/gtk-3.0:/usr/lib64/gtk-3.0")),
            ("GSETTINGS_SCHEMA_DIR", format!("{m}/usr/share/glib-2.0/schemas")),
            ("GDK_PIXBUF_MODULE_FILE", format!("{m}//usr/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache")),
            ("GTK_IM_MODULE_FILE", format!("{m}//usr/lib/gtk-3.0/3.0.0/immodules.cache")),
            ("LANG", "en_US.UTF-8".into()),
            ("SAID", "a::b:".into()),
        ]
        .map(|(name, value)| (name.into(), value.into()))
        .into()
    }

    /// A program started to outlive the AppImage has nothing of its mount, and
    /// everything else as the person has it.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_outlives_the_appimage_has_nothing_of_its_mount() {
        let scratch = Scratch::new("mount-env");
        let mount = scratch.0.join("mount");
        std::fs::create_dir_all(&mount).unwrap();
        let exe = mount.join("usr/bin/pill-desktop");
        let said: std::collections::BTreeMap<String, Option<String>> = outside_mount(&ThisProcess::of(mounted(&mount), Some(&exe))).into_iter().map(|(name, value)| (name.into_string().unwrap(), value.map(|v| v.into_string().unwrap()))).collect();
        let is = |name: &str| said[name].as_deref();
        for gone in ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "APPIMAGE_COMMAND", "LD_LIBRARY_PATH", "GSETTINGS_SCHEMA_DIR", "GDK_PIXBUF_MODULE_FILE", "GTK_IM_MODULE_FILE"] {
            assert_eq!(is(gone), None, "{gone}");
        }
        assert_eq!(is("PATH"), Some("/usr/local/bin:/usr/bin:/bin"));
        assert_eq!(is("XDG_DATA_DIRS"), Some("/usr/local/share:/usr/share"));
        assert_eq!(is("GTK_PATH"), Some(format!("{}-2/gtk-3.0:/usr/lib64/gtk-3.0", mount.display()).as_str()), "another folder that begins the same");
        for kept in ["APPIMAGE_EXTRACT_AND_RUN", "LANG", "SAID"] {
            assert!(!said.contains_key(kept), "{kept} is as it was");
        }
        // Named by a link: both ways of saying it are the mount.
        let link = scratch.0.join("mounted");
        std::os::unix::fs::symlink(&mount, &link).unwrap();
        let vars = [("APPDIR", link.display().to_string()), ("PATH", format!("{}/a:{}/b:/bin", link.display(), mount.canonicalize().unwrap().display()))];
        assert!(outside_mount(&ThisProcess::of(vars.map(|(n, v)| (n.into(), v.into())), Some(&exe))).contains(&("PATH".into(), Some("/bin".into()))));
        // Not in an AppImage: nothing is touched.
        for appdir in [None, Some("/"), Some("")] {
            let vars = appdir.map(|dir| ("APPDIR".into(), dir.into())).into_iter().chain([("PATH".into(), "/usr/bin::/bin".into())]);
            assert_eq!(outside_mount(&ThisProcess::of(vars, Some(&exe))), [], "{appdir:?}");
        }
        // Nor where Pill lies outside what `$APPDIR` names: a package's Pill,
        // with the person's own `$APPDIR` or opened by another's AppImage.
        for elsewhere in [Some(Path::new("/usr/bin/pill-desktop")), Some(&*scratch.0.join("mount-2/usr/bin/pill-desktop")), None] {
            let this = ThisProcess::of(mounted(&mount), elsewhere);
            assert_eq!(outside_mount(&this), [], "{elsewhere:?}");
            assert_eq!(host_env(&this), mounted(&mount).into_iter().collect(), "{elsewhere:?}");
        }
        // The program named by a link into the mount is in it all the same.
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        let named = scratch.0.join("pill-desktop");
        std::os::unix::fs::symlink(&exe, &named).unwrap();
        assert_eq!(outside_mount(&ThisProcess::of(mounted(&mount), Some(&named))), outside_mount(&ThisProcess::of(mounted(&mount), Some(&exe))));
        // Both that Pill starts as it ends stand outside it, and keep the rest: this test runs from no AppImage.
        let target = scratch.0.join("Applications/Pill.AppImage");
        let build = Staged { version: "0.2.0".into(), file: scratch.0.join("b"), sha256: String::new() };
        for command in [swap_command(1, &build, &target, &scratch.0, "", true), relaunch_command(&target)] {
            assert_eq!(command.get_envs().map(|(name, _)| name).collect::<Vec<_>>(), ["PATH"], "{:?}", command.get_program());
            assert_eq!(command.get_current_dir(), Some(Path::new("/")));
        }
    }

    /// The whole swap as an AppImage's Pill starts it, its mount gone by the
    /// time the new one opens: from a link's real file, and run whatever its
    /// mode was packed as.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_appimage_opens_again_outside_the_mount_it_left() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("mount-swap");
        let (stage, pack, mount) = (scratch.0.join("stage"), scratch.0.join("pack"), scratch.0.join("mount"));
        for dir in [&stage, &pack, &mount.join("usr/bin")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let (target, link, ran) = (scratch.0.join("Applications/Pill.AppImage"), scratch.0.join("pill"), scratch.0.join("ran"));
        crate::test_programs::write_program(&target, "#!/bin/sh\nexit 1\n");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let new = pack.join("Pill.AppImage");
        crate::test_programs::write_program(&new, &format!("#!/bin/sh\n{{ pwd; env; }} >'{0}.part' && mv '{0}.part' '{0}'\n", ran.display()));
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o644)).unwrap();
        // The mount's own programs break once it is gone: none of them may be found.
        crate::test_programs::write_program(&mount.join("usr/bin/tar"), "#!/bin/sh\nexit 9\n");
        let tarball = stage.join("build.tar.gz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&tarball).arg("-C").arg(&pack).arg("Pill.AppImage").status().unwrap().success());
        let build = Staged { version: "0.2.0".into(), sha256: pill_release::trust::sha256_file(&tarball).unwrap(), file: tarball };
        let vars = mounted(&mount);
        let real = link.canonicalize().unwrap();
        let mut command = swap_command(gone_pid(), &build, &real, &stage, "", true);
        // These alone: what the new one writes down is never the environment of whoever runs the tests.
        command.env_clear().envs(vars.clone()).current_dir(&mount);
        leave_mount(&mut command, &ThisProcess::of(vars, Some(&mount.join("usr/bin/pill-desktop"))));
        let mut helper = command.spawn().unwrap();
        std::fs::remove_dir_all(&mount).unwrap();
        assert!(helper.wait().unwrap().success());
        until("the new one runs", || ran.is_file());
        let said = std::fs::read_to_string(&ran).unwrap();
        let mut lines = said.lines();
        assert_eq!(lines.next(), Some("/"));
        assert!(!said.contains(&format!("{}/", mount.display())), "{said}");
        assert!(lines.clone().all(|line| !APPIMAGE_VARS.iter().any(|name| line.starts_with(&format!("{name}=")))), "{said}");
        assert!(lines.clone().any(|line| line == "APPIMAGE_EXTRACT_AND_RUN=1") && lines.any(|line| line == "PATH=/usr/local/bin:/usr/bin:/bin"));
        assert!(link.is_symlink() && old_of(&real).is_file(), "the link still names the app, and the old one is beside the file");
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o755);
    }

    /// Pill in an AppImage among a person's downloads, where they have the
    /// folder they are in on their `PATH` and `LD_LIBRARY_PATH`: the helper that
    /// swaps it, the new one it opens and [`relaunch`] have nothing of the mount,
    /// and none of the programs and libraries that lie beside the AppImage.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_swap_runs_nothing_from_beside_the_appimage() {
        use crate::test_programs::{again_in_mount, in_mount, own_libraries, plant_libc, plant_program, write_program};
        if let Some(mount) = in_mount() {
            let dir = mount.parent().unwrap();
            let (target, stage, ran) = (dir.join("Downloads/Pill.AppImage"), dir.join("stage"), dir.join("ran"));
            let tarball = stage.join("build.tar.gz");
            let build = Staged { version: "0.2.0".into(), sha256: pill_release::trust::sha256_file(&tarball).unwrap(), file: tarball };
            let said = |how: &str| {
                until("the new one runs", || ran.is_file());
                assert_eq!(std::fs::read_to_string(&ran).unwrap(), format!("/\n/usr/bin:/bin\nnone none {}\n", own_libraries(&mount)), "{how}");
                std::fs::remove_file(&ran).unwrap();
            };
            assert!(swap_command(gone_pid(), &build, &target, &stage, "", true).status().unwrap().success());
            said("swapped");
            relaunch(&target).unwrap();
            said("opened again");
            return;
        }
        let scratch = Scratch::new("beside");
        let at = |name: &str| scratch.0.canonicalize().unwrap().join(name);
        let (mount, downloads, planted) = (at("mount"), at("Downloads"), at("planted"));
        for dir in [&mount, &downloads, &planted, &at("pack")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        // Every program the script starts by its bare name.
        for name in ["basename", "chmod", "cp", "cut", "dirname", "find", "head", "mkdir", "mv", "rm", "sha256sum", "shasum", "sleep", "tar", "uname"] {
            plant_program(&downloads.join(name), &planted);
        }
        plant_libc(&downloads);
        let ran = at("ran").display().to_string();
        write_program(&at("pack/Pill.AppImage"), &format!("#!/bin/sh\n{{ pwd; echo \"$PATH\"; echo \"${{APPDIR-none}} ${{APPIMAGE-none}} ${{LD_LIBRARY_PATH-none}}\"; }} >'{ran}.part' && mv '{ran}.part' '{ran}'\n"));
        let m = mount.display();
        for (path, libraries) in [
            (format!("{m}/usr/bin/:.:/usr/bin:/bin"), format!("{m}/usr/lib/:.")),
            (format!("../Downloads:{m}/usr/bin/:/usr/bin:/bin:./"), "../Downloads".to_owned()),
            (":/usr/bin:/bin".to_owned(), ":".to_owned()),
        ] {
            std::fs::create_dir_all(at("stage")).unwrap();
            write_program(&downloads.join("Pill.AppImage"), "#!/bin/sh\nexit 1\n");
            assert!(std::process::Command::new("tar").arg("-czf").arg(at("stage/build.tar.gz")).arg("-C").arg(at("pack")).arg("Pill.AppImage").status().unwrap().success());
            assert!(std::process::Command::new("/bin/sh").args(["-c", "dirname /a/b"]).env("PATH", &path).current_dir(&downloads).status().unwrap().success());
            std::fs::remove_file(planted.join("dirname")).expect("what this is for");
            again_in_mount(&mount, module_path!(), "the_swap_runs_nothing_from_beside_the_appimage", &[("PATH", path.clone()), ("LD_LIBRARY_PATH", libraries)]);
            assert_eq!(std::fs::read_dir(&planted).unwrap().flatten().map(|entry| entry.file_name()).collect::<Vec<_>>(), [""; 0], "{path}");
            std::fs::remove_file(old_of(&downloads.join("Pill.AppImage"))).unwrap();
        }
    }

    /// Whatever the swap cannot do, an app is left there and opened again,
    /// and Pill says so once.
    #[cfg(unix)]
    #[test]
    fn a_swap_that_fails_leaves_the_old_app_there_and_says_so() {
        let scratch = Scratch::new("swap-fails");
        let (server, source) = Server::start();
        let build = scratch.build("0.2.0");
        server.put("/build.tar.gz", Answer::Whole(build.clone()));
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        let service = scratch.service(&source);
        service.check(None).unwrap();
        service.download(false).unwrap();
        assert_eq!(settled(&service).phase, Phase::Ready);
        let staged = service.held("stable", |_| true).unwrap();
        let tarball = staged.file.clone();
        let ran = scratch.0.join("ran");
        let bin = tools(&scratch);

        // The last rename fails: the old app is put back, and opened.
        crate::test_programs::write_program(&bin.join("mv"), "#!/bin/sh\ncase \"$1\" in */.pill-swap.*) exit 1 ;; esac\nexec /bin/mv \"$@\"\n");
        assert!(!swapped(gone_pid(), &staged, &scratch.app(), true, &bin).success());
        std::fs::remove_file(bin.join("mv")).unwrap();
        assert_eq!(scratch.version(), "0.1.0");
        assert!(on_probation(&scratch.app()).is_none());
        until("the old app opens again", || std::fs::read_to_string(&ran).is_ok_and(|t| t == "0.1.0\n"));
        assert!(std::fs::read_dir(scratch.0.join("Applications")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".pill-swap")));

        // The next launch says so once, keeps saying it past a look in the background, and has it ready when tried again.
        let next = scratch.service(&source);
        next.take_staged();
        assert_eq!((next.state().phase, next.state().error_code, next.state().version.as_deref()), (Phase::Error, Some("swap_failed"), Some("0.2.0")));
        next.look(false);
        assert_eq!((next.state().phase, next.state().error_code), (Phase::Error, Some("swap_failed")));
        next.download(false).unwrap();
        assert_eq!(settled(&next).phase, Phase::Ready);
        assert_eq!(server.asked("/build.tar.gz"), 1, "what is on the disk is not had again");

        // An app that never ends is not touched, nor a second one opened.
        crate::test_programs::write_program(&bin.join("sleep"), "#!/bin/sh\nexit 0\n");
        std::fs::remove_file(&ran).unwrap();
        assert!(!swapped(std::process::id(), &staged, &scratch.app(), true, &bin).success());
        assert_eq!(scratch.version(), "0.1.0");
        assert!(tarball.is_file(), "it goes in another time");
        std::thread::sleep(Duration::from_millis(100));
        assert!(!ran.exists());
    }

    #[test]
    fn what_is_wrong_with_a_release_or_a_build_is_a_code() {
        let scratch = Scratch::new("faults");
        let (server, source) = Server::start();
        let service = scratch.service(&source);
        let said = |s: UpdaterState| (s.phase, s.version, s.error_code);

        // No one there: a port no test's server is ever given.
        let nowhere = Source { test: Some(mirror("http://127.0.0.1:1".into())) };
        assert_eq!(said(scratch.service(&nowhere).check(None).unwrap()), (Phase::Error, None, Some("offline")));

        // Expired; signed by a key that is not the channel's.
        server.publish_until(&source, "stable", "0.2.0", 2, None, now_secs() - 5);
        assert_eq!(said(service.check(None).unwrap()), (Phase::Error, None, Some("expired")));
        server.publish(&source, "stable", "0.2.0", 2, None);
        server.put("/channels/stable.json.sig", Answer::Whole(signed(&manifest("0.2.0", 2, vec![]), "stranger").1.into_bytes()));
        assert_eq!(said(service.check(None).unwrap()), (Phase::Error, None, Some("signature_invalid")));

        // The command-line programs alone: calm, and named.
        server.publish(&source, "stable", "0.2.0", 2, None);
        assert_eq!(said(service.check(None).unwrap()), (Phase::Idle, Some("0.2.0".into()), Some("no_desktop_build")));
        assert_eq!(said(service.download(false).unwrap()), (Phase::Idle, Some("0.2.0".into()), Some("no_desktop_build")), "nothing to download, and still said so");
        server.put("/channels/stable.json", Answer::Whole(b"{".to_vec()));
        assert_eq!(said(service.check(None).unwrap()), (Phase::Idle, Some("0.2.0".into()), Some("signature_invalid")), "a look that failed since changes nothing known");
        // The version that runs, then one before it (Stable again after Redpill).
        server.publish(&source, "stable", "0.1.0", 3, None);
        assert_eq!(said(service.check(None).unwrap()), (Phase::Idle, None, None));
        server.publish(&source, "stable", "0.0.9", 4, None);
        assert_eq!(said(service.check(None).unwrap()), (Phase::Idle, None, Some("downgrade")));

        // A build that is not what was signed: other bytes, too many of them, too few.
        let build = vec![7u8; 200_000];
        server.publish(&source, "stable", "0.2.0", 5, Some(&build));
        assert_eq!(said(service.check(None).unwrap()), (Phase::Available, Some("0.2.0".into()), None));
        for (answer, code) in [
            (Answer::Whole(vec![8u8; 200_000]), "verify_failed"),
            (Answer::Whole(vec![7u8; 900_000]), "verify_failed"),
            (Answer::Cut(build.clone()), "fetch_failed"),
            (Answer::Whole(vec![7u8; 1_000]), "fetch_failed"),
        ] {
            server.put("/build.tar.gz", answer);
            service.download(false).unwrap();
            assert_eq!(said(settled(&service)), (Phase::Error, Some("0.2.0".into()), Some(code)));
            assert_eq!(scratch.parts(), 0);
        }
        // A download the network cut short is offered again by the next look, never one that was wrong.
        service.look(false);
        assert_eq!(service.state().phase, Phase::Available);
        // The server gone since: what was found is still offered, and why the look failed is said beside it.
        lock(&server.paths).clear();
        assert_eq!(said(service.check(None).unwrap()), (Phase::Available, Some("0.2.0".into()), Some("fetch_failed")));
        // In the background, not a word.
        let before = service.check(None).unwrap();
        service.look(false);
        assert_eq!(service.state(), before);
        // An older copy of the manifest than the one taken: a cache's, never said to be unsigned.
        server.publish(&source, "stable", "0.2.0", 1, None);
        assert_eq!(service.check(None).unwrap().error_code, Some("fetch_failed"));
        assert_eq!(Failure::refused(&pill_release::Error::StaleSeq { got: 1, highest: 5 }).fault, Fault::FetchFailed);
        // No room left on the disk, whichever file was being written.
        for (code, fault) in [(if cfg!(unix) { 28 } else { 112 }, Fault::NoSpace), (5, Fault::FetchFailed)] {
            let said = format!("/x/ready.json: {}", std::io::Error::from_raw_os_error(code));
            assert_eq!(Failure::refused(&pill_release::Error::Io(said.clone())).fault, fault, "{said}");
        }
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        assert_eq!(Failure::disk(Path::new("/x"), &full).fault, Fault::NoSpace);
        #[cfg(unix)]
        assert_eq!(Failure::disk(Path::new("/x"), &std::io::Error::from_raw_os_error(libc::ENOSPC)).fault, Fault::NoSpace);
    }

    #[test]
    fn the_channel_picked_is_kept_and_the_environments_cannot_be_changed() {
        let scratch = Scratch::new("channel");
        let (server, source) = Server::start();
        let build = vec![7u8; 100_000];
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        server.put("/build.tar.gz", Answer::Whole(build.clone()));
        let service = scratch.service(&source);
        service.check(None).unwrap();
        service.download(false).unwrap();
        assert_eq!(settled(&service).phase, Phase::Ready);

        // Another channel: nothing of the last one's stays, and it is kept for the next launch.
        let state = service.set_channel("redpill").unwrap();
        assert_eq!((state.channel.as_str(), state.phase, state.version, state.checked_at), ("redpill", Phase::Idle, None, None));
        assert_eq!(scratch.service(&source).state().channel, "redpill");
        // And back: what was staged there is ready at once, its look the one it had.
        let state = service.set_channel("stable").unwrap();
        assert_eq!((state.phase, state.version.as_deref()), (Phase::Ready, Some("0.2.0")));
        assert!(state.checked_at.is_some());
        // Named with a look: looked at there.
        assert_eq!(service.check(Some("redpill")).unwrap().error_code, Some("fetch_failed"));
        assert_eq!(server.asked("/channels/redpill.json"), 1);

        // No channel this build has a root for: refused, nothing moved. Never an address.
        for bad in ["beta", "https://evil.example/stable", "../stable", ""] {
            assert_eq!(service.set_channel(bad).unwrap_err(), "unknown_channel", "{bad}");
            assert!(service.check(Some(bad)).is_err());
        }
        assert_eq!(service.state().channel, "redpill");
        std::fs::write(folder(&scratch.data()).join(CHANNEL_FILE), "beta\n").unwrap();
        assert_eq!(channel_of(&scratch.data(), None), ("stable".into(), false), "one no longer followed");

        // The environment's: pinned, whatever is kept or asked.
        let pinned = UpdaterService::of(&scratch.data(), "0.1.0", None, source.clone(), Some(" redpill "));
        assert_eq!((pinned.state().channel.as_str(), pinned.state().channel_pinned), ("redpill", true));
        assert_eq!(pinned.set_channel("stable").unwrap().channel, "redpill");
        assert!(!channel_of(&scratch.data(), Some("  ")).1);
        // One this build has no root for: never another's release in its place.
        let unknown = UpdaterService::of(&scratch.data(), "0.1.0", None, source, Some("beta"));
        assert_eq!(unknown.check(None).unwrap().error_code, Some("signature_invalid"));
    }

    /// The page is live from the first launch of a new version; the updater's
    /// own loop only once that version has proved itself. A download begun
    /// between the two is not the loop's to clean up.
    #[test]
    fn a_download_begun_before_the_loop_starts_is_not_swept_away() {
        let scratch = Scratch::new("early");
        let (server, source) = Server::start();
        let build = vec![7u8; 3_000_000];
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        server.put("/build.tar.gz", Answer::Slowly(build));
        let service = scratch.service(&source);
        service.check(None).unwrap();
        service.download(false).unwrap();
        until("it began", || scratch.parts() == 1 && service.state().bytes_done.is_some_and(|done| done > 0));
        service.start_with(true);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(scratch.parts(), 1, "its part is still there");
        let state = settled(&service);
        assert_eq!((state.phase, state.error_code), (Phase::Ready, None));
        assert_eq!(server.asked("/build.tar.gz"), 1);
    }

    /// While a new version is on probation the one before it is all there is
    /// to go back to: no restart and no quit puts another over it.
    #[cfg(unix)]
    #[test]
    fn nothing_goes_in_while_this_version_is_on_probation() {
        let scratch = Scratch::new("probation");
        let (server, source) = Server::start();
        let build = scratch.build("0.2.0");
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        server.put("/build.tar.gz", Answer::Whole(build));
        let service = scratch.service(&source);
        let old = old_of(&scratch.app());
        scratch.program(&old, "0.0.9");
        service.check(None).unwrap();
        service.download(true).unwrap();
        assert_eq!(settled(&service).phase, Phase::Ready, "it may be downloaded meanwhile");
        let standing = |service: &UpdaterService| {
            let mut seen = None;
            service.see(|state| seen = Some(service.standing(state)));
            seen.unwrap()
        };
        let settling = standing(&service);
        assert_eq!((settling.unproven, settling.can_restart, settling.restarts_to()), (true, false, None), "the hub is told so");
        assert_eq!(service.ready_to_restart().unwrap_err(), UNPROVEN);
        assert!(!service.relaunch.load(Ordering::SeqCst));
        assert!(service.quitting_as(gone_pid(), true).is_none(), "nor at a quit");
        assert_eq!(service.state().phase, Phase::Ready, "as ready as before");
        assert_eq!(std::fs::read_to_string(old.join("Contents/version")).unwrap(), "0.0.9");
        // Proved: it goes in at the quit.
        settle(&scratch.app(), true).unwrap();
        let proved = standing(&service);
        assert_eq!((proved.unproven, proved.can_restart, proved.restarts_to()), (false, true, Some("0.2.0")));
        // Asked for meanwhile, it was not to be counted down to: it is now, but never while Pill is moved.
        assert_eq!(service.state().restart_at, None);
        service.ripen();
        assert!(service.state().restart_at.is_some());
        let moved = service.hold().unwrap();
        service.ripen();
        assert_eq!(service.state().restart_at, None);
        drop(moved);
        service.ripen();
        assert!(service.state().restart_at.is_some(), "and again once it is there");
        let held = service.hold().unwrap();
        assert_eq!((standing(&service).can_restart, standing(&service).held_reason), (false, Some(BUSY)));
        drop(held);
        assert!(standing(&service).can_restart);
        assert!(service.quitting_as(gone_pid(), true).unwrap().wait().unwrap().success());
        assert_eq!(scratch.version(), "0.2.0");
        // Put back and opened as this one ends: nothing goes in under it.
        service.stand_down();
        assert!(service.quitting_as(gone_pid(), true).is_none());
    }

    /// `version`, staged for `stable` by hand, whole and signed.
    fn stage_by_hand(scratch: &Scratch, version: &str) -> PathBuf {
        let at = folder(&scratch.data()).join(version);
        std::fs::create_dir_all(&at).unwrap();
        let file = at.join("build.tar.gz");
        std::fs::write(&file, scratch.build(version)).unwrap();
        let mut build = artifact("build.tar.gz", this_os(), this_arch(), "desktop");
        (build.sha256, build.size) = (pill_release::trust::sha256_file(&file).unwrap(), std::fs::metadata(&file).unwrap().len());
        let (manifest, signature) = signed(&manifest(version, 1, vec![build.clone()]), "primary");
        say_staged(&at, "stable", &build, version, &Signed { manifest, signature }, None).unwrap();
        at
    }

    /// What is staged is what was signed, or it is not used: a build and the
    /// note beside it changed together, a manifest changed or gone, a trust
    /// that cannot be read. Whole, only its manifest is had again.
    #[cfg(unix)]
    #[test]
    fn a_staged_build_is_held_to_the_manifest_it_was_signed_in() {
        let scratch = Scratch::new("signed");
        let (server, source) = Server::start();
        let build = scratch.build("0.2.0");
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        server.put("/build.tar.gz", Answer::Whole(build.clone()));
        let service = scratch.service(&source);
        let ready = |asked: usize| {
            service.check(None).unwrap();
            service.download(false).unwrap();
            assert_eq!(settled(&service).phase, Phase::Ready);
            assert_eq!(server.asked("/build.tar.gz"), asked);
        };
        ready(1);
        let at = folder(&scratch.data()).join("0.2.0");
        let file = service.held("stable", |_| true).unwrap().file;
        let refused = |what: &str| {
            assert!(service.quitting_as(gone_pid(), true).is_none(), "{what}: not at a quit");
            let (state, quit) = service.ready_to_restart().unwrap();
            assert_eq!((state.phase, state.error_code, quit), (Phase::Error, Some("verify_failed"), false), "{what}");
            let next = scratch.service(&source);
            next.take_staged();
            assert_eq!(next.state().phase, Phase::Idle, "{what}: nor offered by the next launch");
            assert_eq!(scratch.version(), "0.1.0", "{what}");
        };

        // Another build, and the note beside it made to match.
        std::fs::write(&file, b"another").unwrap();
        let sum = pill_release::trust::sha256_file(&file).unwrap();
        let name = file.file_name().unwrap().to_str().unwrap();
        std::fs::write(at.join(READY_FILE), serde_json::json!({ "version": "0.2.0", "channel": "stable", "name": name, "sha256": sum, "size": 7 }).to_string()).unwrap();
        refused("another build");
        ready(2);
        // The manifest made to match it too, under the good signature.
        let kept = std::fs::read_to_string(at.join(MANIFEST_FILE)).unwrap();
        std::fs::write(at.join(MANIFEST_FILE), kept.replace("Calmer", "Louder")).unwrap();
        refused("an edited manifest");
        // The build is still what is signed: nothing of it is had again.
        ready(2);
        std::fs::remove_file(at.join(SIGNATURE_FILE)).unwrap();
        refused("no signature");
        ready(2);
        // What is trusted cannot be read: nothing staged is used.
        let trust = folder(&scratch.data()).join("trust.json");
        let was = std::fs::read(&trust).unwrap();
        std::fs::write(&trust, b"{").unwrap();
        refused("no trust");
        std::fs::write(&trust, was).unwrap();
        ready(2);
        assert!(service.quitting_as(gone_pid(), true).unwrap().wait().unwrap().success());
        assert_eq!(scratch.version(), "0.2.0");
    }

    /// A stable build is held to its provenance: before it is downloaded, and
    /// again before it goes in, by what is kept beside it.
    #[cfg(unix)]
    #[test]
    fn a_stable_build_is_held_to_its_provenance() {
        use pill_release::slsa::test::{require_provenance, signed_root, Provenance, Sigstore, ROTATED, SIGSTORE, STRANGER};
        let scratch = Scratch::new("provenance");
        let (server, source) = Server::start();
        let build = scratch.build("0.2.0");
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        server.put("/build.tar.gz", Answer::Whole(build.clone()));
        let trust_path = folder(&scratch.data()).join("trust.json");
        private_folder(&scratch.data()).unwrap();
        let mut trust = TrustState::with_root(test::root());
        require_provenance(&mut trust);
        trust.save(&trust_path).unwrap();
        let published = |file: &str, bytes: Vec<u8>| server.put(&format!("/v0.2.0/{file}"), Answer::Whole(bytes));
        let attest = |by: Sigstore| {
            let Some(Answer::Whole(manifest)) = lock(&server.paths).get("/channels/stable.json").cloned() else { panic!("published") };
            published(slsa::BUNDLE, Provenance::of(&Manifest::parse(&manifest).unwrap(), 1_800_000_000).signed_by(by).bundle());
        };
        let service = scratch.service(&source);
        let tried = |service: &Arc<UpdaterService>| {
            service.check(None).unwrap();
            service.download(false).unwrap();
            let state = settled(service);
            (state.phase, state.error_code)
        };
        assert_eq!(tried(&service), (Phase::Error, Some("fetch_failed")), "none");
        attest(STRANGER);
        assert_eq!(tried(&service), (Phase::Error, Some("verify_failed")), "by another");
        assert_eq!(server.asked("/build.tar.gz"), 0, "nothing of it was downloaded");
        attest(SIGSTORE);
        assert_eq!(tried(&service), (Phase::Ready, None));

        // What proves it gone, or of something else: it does not go in, and
        // only what proves it is had again.
        let kept = folder(&scratch.data()).join("0.2.0").join(slsa::BUNDLE);
        for spoilt in [None, Some(&b"{}"[..])] {
            match spoilt {
                None => std::fs::remove_file(&kept).unwrap(),
                Some(bytes) => std::fs::write(&kept, bytes).unwrap(),
            }
            assert!(service.held("stable", |_| true).is_none());
            let next = scratch.service(&source);
            next.take_staged();
            assert_eq!(next.state().phase, Phase::Idle);
            assert_eq!(tried(&next), (Phase::Ready, None));
            assert!(service.held("stable", |_| true).is_some());
        }
        assert_eq!(server.asked("/build.tar.gz"), 1);

        // Sigstore changed its keys since this app was built.
        std::fs::remove_file(&kept).unwrap();
        attest(ROTATED);
        assert_eq!(tried(&scratch.service(&source)), (Phase::Error, Some("verify_failed")));
        let next = ROTATED.root(2);
        published(slsa::ROOT_UPDATE, next.clone().into_bytes());
        published(&format!("{}.sig", slsa::ROOT_UPDATE), signed_root(&next).into_bytes());
        let service = scratch.service(&source);
        assert_eq!(tried(&service), (Phase::Ready, None));
        assert_eq!(TrustState::load_with(&trust_path, &test::root()).unwrap().sigstore_root().sigstore_version, 2, "kept");
        assert!(service.quitting_as(gone_pid(), true).unwrap().wait().unwrap().success());
        assert_eq!(scratch.version(), "0.2.0");
    }

    /// Only to be warned of, a stable build with no provenance goes on, on its
    /// signature.
    #[test]
    fn a_build_nothing_proves_is_taken_where_it_is_only_warned_of() {
        let scratch = Scratch::new("unproven");
        let (server, mut source) = Server::start();
        source.test.as_mut().unwrap().mode = slsa::Mode::Warn;
        let build = vec![7u8; 1000];
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        server.put("/build.tar.gz", Answer::Whole(build));
        private_folder(&scratch.data()).unwrap();
        let mut trust = TrustState::with_root(test::root());
        pill_release::slsa::test::require_provenance(&mut trust);
        trust.save(&folder(&scratch.data()).join("trust.json")).unwrap();
        let service = scratch.service(&source);
        service.check(None).unwrap();
        service.download(false).unwrap();
        assert_eq!(settled(&service).phase, Phase::Ready);
        assert!(service.held("stable", |_| true).is_some());
    }

    /// A build a shell before this one staged has no manifest beside it: never
    /// put in as it is, and not downloaded twice.
    #[test]
    fn a_build_staged_before_manifests_were_kept_is_checked_and_not_had_again() {
        let scratch = Scratch::new("earlier");
        let (server, source) = Server::start();
        let build = vec![7u8; 100_000];
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        let at = folder(&scratch.data()).join("0.2.0");
        std::fs::create_dir_all(&at).unwrap();
        let name = format!("pill-desktop-v0.2.0-{}-{}.tar.gz", this_os(), this_arch());
        std::fs::write(at.join(&name), &build).unwrap();
        let sum = pill_release::trust::sha256_file(&at.join(&name)).unwrap();
        std::fs::write(at.join(READY_FILE), serde_json::json!({ "version": "0.2.0", "channel": "stable", "name": name, "sha256": sum }).to_string()).unwrap();
        let service = scratch.service(&source);
        service.take_staged();
        assert_eq!(service.state().phase, Phase::Idle);
        assert_eq!(service.check(None).unwrap().phase, Phase::Available);
        service.download(false).unwrap();
        assert_eq!(settled(&service).phase, Phase::Ready);
        assert_eq!(server.asked("/build.tar.gz"), 0);
        assert!(service.ready_to_restart().unwrap().1);
    }

    /// Every folder and file the updater makes, by its own hand, is this
    /// user's alone, whatever an earlier shell left them as.
    #[cfg(unix)]
    #[test]
    fn what_the_updater_keeps_is_this_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("modes");
        let (server, source) = Server::start();
        let build = vec![7u8; 100_000];
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        server.put("/build.tar.gz", Answer::Whole(build));
        let (dir, at) = (folder(&scratch.data()), folder(&scratch.data()).join("0.2.0"));
        std::fs::create_dir_all(&at).unwrap();
        for open in [&dir, &at] {
            std::fs::set_permissions(open, std::fs::Permissions::from_mode(0o777)).unwrap();
        }
        let service = scratch.service(&source);
        service.check(None).unwrap();
        service.download(false).unwrap();
        assert_eq!(settled(&service).phase, Phase::Ready);
        let file = service.held("stable", |_| true).unwrap().file;
        service.set_channel("redpill").unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        for private in [&dir, &at] {
            assert_eq!(mode(private), 0o700, "{}", private.display());
        }
        for private in [file, at.join(READY_FILE), at.join(MANIFEST_FILE), at.join(SIGNATURE_FILE), dir.join("last-check"), dir.join(CHANNEL_FILE)] {
            assert_eq!(mode(&private), 0o600, "{}", private.display());
        }
        // A link in the folder's place: nothing is written through it.
        std::fs::rename(&dir, scratch.0.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(scratch.0.join("elsewhere"), &dir).unwrap();
        service.set_channel("stable").unwrap_err();
        assert_eq!(service.check(None).unwrap().error_code, Some("fetch_failed"));
    }

    /// A new app the old one's team did not sign is dropped, the old one left
    /// as it is; and where that team cannot be read, nothing is begun. Either
    /// way the next launch says so, and it is had again when asked.
    #[cfg(unix)]
    #[test]
    fn an_app_signed_by_another_team_is_refused_and_said_so() {
        for (tag, requirement) in [("team", Ok(requirement_from("TeamIdentifier=AB12CD34EF").unwrap())), ("unread", Err("this app's own signature could not be read".to_owned()))] {
            let begun = requirement.is_ok();
            let scratch = Scratch::new(&format!("refused-{tag}"));
            let (server, mut source) = Server::start();
            source.test.as_mut().unwrap().requirement = requirement;
            let build = scratch.build("0.2.0");
            server.publish(&source, "stable", "0.2.0", 2, Some(&build));
            server.put("/build.tar.gz", Answer::Whole(build));
            let service = scratch.service(&source);
            service.check(None).unwrap();
            service.download(false).unwrap();
            assert_eq!(settled(&service).phase, Phase::Ready);
            // Not signed here, and with no `codesign` (Linux) nothing says it is: refused all the same.
            let helper = service.quitting_as(gone_pid(), true);
            assert_eq!(helper.is_some(), begun, "{tag}");
            if let Some(mut helper) = helper {
                assert!(!helper.wait().unwrap().success());
            }
            assert_eq!(scratch.version(), "0.1.0", "{tag}");
            assert!(on_probation(&scratch.app()).is_none(), "{tag}");
            assert_eq!(folder(&scratch.data()).join("0.2.0").exists(), !begun, "{tag}: what was refused is dropped");
            assert!(std::fs::read_dir(scratch.0.join("Applications")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".pill-swap")));

            let next = scratch.service(&source);
            next.take_staged();
            let said = |s: UpdaterState| (s.phase, s.version, s.error_code);
            assert_eq!(said(next.state()), (Phase::Error, Some("0.2.0".into()), Some("swap_failed")), "{tag}");
            next.look(false);
            assert_eq!(said(next.state()), (Phase::Error, Some("0.2.0".into()), Some("swap_failed")), "{tag}: past a look in the background");
            next.download(false).unwrap();
            assert_eq!(settled(&next).phase, Phase::Ready, "{tag}");
            assert_eq!(server.asked("/build.tar.gz"), if begun { 2 } else { 1 }, "{tag}");
            // Said once.
            let after = scratch.service(&source);
            after.take_staged();
            assert_eq!(after.state().phase, Phase::Ready, "{tag}");
        }
    }

    /// A release taken back (the channel signed again, at an older version
    /// and a higher number) is let go, and what goes in is the version said.
    #[cfg(unix)]
    #[test]
    fn a_release_taken_back_never_goes_in() {
        let scratch = Scratch::new("taken-back");
        let (server, source) = Server::start();
        let newer = scratch.build("0.3.0");
        server.publish(&source, "stable", "0.3.0", 3, Some(&newer));
        server.put("/build.tar.gz", Answer::Whole(newer));
        let service = scratch.service(&source);
        service.check(None).unwrap();
        service.download(false).unwrap();
        assert_eq!(settled(&service).version.as_deref(), Some("0.3.0"));
        let staged = folder(&scratch.data()).join("0.3.0");
        assert!(staged.join("ready.json").is_file());

        // Back to 0.2.0: offered, 0.3.0 gone.
        let build = scratch.build("0.2.0");
        server.publish(&source, "stable", "0.2.0", 4, Some(&build));
        server.put("/build.tar.gz", Answer::Whole(build));
        let state = service.check(None).unwrap();
        assert_eq!((state.phase, state.version.as_deref()), (Phase::Available, Some("0.2.0")));
        assert!(!staged.exists(), "what was taken back is let go");
        service.download(false).unwrap();
        assert_eq!(settled(&service).phase, Phase::Ready);
        // Whatever else is on the disk, the version said is the one that goes in.
        stage_by_hand(&scratch, "0.9.0");
        let (state, quit) = service.ready_to_restart().unwrap();
        assert_eq!((state.version.as_deref(), quit), (Some("0.2.0"), true));
        service.relaunch.store(false, Ordering::SeqCst);
        assert!(service.quitting_as(gone_pid(), true).unwrap().wait().unwrap().success());
        assert_eq!(scratch.version(), "0.2.0");
    }

    /// Taken back to the version that runs, or to one before it: nothing is
    /// ready any more, and nothing goes in at the quit. One staged before a
    /// release with no build for this system still does.
    #[cfg(unix)]
    #[test]
    fn a_channel_back_at_this_version_lets_go_of_what_was_staged() {
        for (back_to, code) in [("0.1.0", None), ("0.0.9", Some("downgrade"))] {
            let scratch = Scratch::new(&format!("back-{back_to}"));
            let (server, source) = Server::start();
            let service = scratch.service(&source);
            let staged = stage_by_hand(&scratch, "0.3.0");
            service.take_staged();
            assert_eq!(service.state().phase, Phase::Ready);
            server.publish(&source, "stable", "0.3.1", 5, None);
            let state = service.check(None).unwrap();
            assert_eq!((state.phase, state.version.as_deref()), (Phase::Ready, Some("0.3.0")), "0.3.1 has no build for this system");
            server.publish(&source, "stable", back_to, 6, None);
            let state = service.check(None).unwrap();
            assert_eq!((state.phase, state.version, state.error_code), (Phase::Idle, None, code), "{back_to}");
            assert!(!staged.exists(), "{back_to}");
            assert!(service.quitting_as(gone_pid(), true).is_none(), "{back_to}");
            assert_eq!(scratch.version(), "0.1.0");
        }
    }

    /// A quit with a newer release found and not downloaded puts in nothing:
    /// the page says no build is ready.
    #[cfg(unix)]
    #[test]
    fn a_quit_puts_in_only_what_is_said_to_be_ready() {
        let scratch = Scratch::new("quit");
        let (server, source) = Server::start();
        let service = scratch.service(&source);
        assert!(service.quitting_as(gone_pid(), true).is_none(), "nothing known");
        stage_by_hand(&scratch, "0.2.0");
        service.take_staged();
        server.publish(&source, "stable", "0.3.0", 3, Some(b"a build"));
        assert_eq!(service.check(None).unwrap().phase, Phase::Available);
        assert!(service.quitting_as(gone_pid(), true).is_none(), "0.3.0 is not here yet");
        assert_eq!(scratch.version(), "0.1.0");
        // Changed on the disk since it was said to be ready: not that either.
        let again = scratch.service(&source);
        again.take_staged();
        assert_eq!(again.state().phase, Phase::Ready);
        std::fs::write(folder(&scratch.data()).join("0.2.0/build.tar.gz"), b"not it").unwrap();
        assert!(again.quitting_as(gone_pid(), true).is_none());
        assert_eq!(scratch.version(), "0.1.0");
    }

    /// Tried again after its swap failed, with the staged build damaged since
    /// and no look gone through: it says so rather than nothing, and is had
    /// afresh as soon as the channel can be reached.
    #[test]
    fn a_damaged_build_tried_again_is_had_afresh_or_says_why() {
        let scratch = Scratch::new("damaged");
        let (server, source) = Server::start();
        let at = stage_by_hand(&scratch, "0.2.0");
        std::fs::write(at.join(SWAP_FAILED), b"").unwrap();
        let service = scratch.service(&source);
        service.take_staged();
        assert_eq!(service.state().error_code, Some("swap_failed"));
        std::fs::write(at.join("build.tar.gz"), b"damaged").unwrap();
        for _ in 0..2 {
            let state = service.download(false).unwrap();
            assert_eq!((state.phase, state.version.as_deref(), state.error_code), (Phase::Error, Some("0.2.0"), Some("verify_failed")));
        }
        let build = vec![7u8; 100_000];
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        server.put("/build.tar.gz", Answer::Whole(build));
        assert_eq!(service.download(false).unwrap().phase, Phase::Downloading);
        assert_eq!(settled(&service).phase, Phase::Ready);
    }

    /// A swap that failed, or that refused its build, is said even when the
    /// page looked first: what says so stays until it is said, and no longer.
    #[test]
    fn a_failed_swap_is_said_by_the_next_launch_when_the_page_looked_first() {
        let said = |s: UpdaterState| (s.phase, s.version, s.error_code);
        let failed = (Phase::Error, Some("0.2.0".to_owned()), Some("swap_failed"));
        for refused in [false, true] {
            let scratch = Scratch::new(&format!("said-late-{refused}"));
            let (server, source) = Server::start();
            let note = if refused {
                std::fs::create_dir_all(folder(&scratch.data())).unwrap();
                folder(&scratch.data()).join(SWAP_REFUSED)
            } else {
                stage_by_hand(&scratch, "0.2.0").join(SWAP_FAILED)
            };
            std::fs::write(&note, b"0.2.0\n").unwrap();
            server.publish(&source, "stable", "0.2.0", 2, Some(&scratch.build("0.2.0")));
            let service = scratch.service(&source);
            let first = service.check(None).unwrap();
            assert_eq!(first.phase, if refused { Phase::Available } else { Phase::Ready });
            service.take_staged();
            assert_eq!(service.state(), first, "refused {refused}: what the page was told stands");
            assert!(note.exists(), "refused {refused}: not said yet");

            let next = scratch.service(&source);
            next.take_staged();
            assert_eq!(said(next.state()), failed, "refused {refused}");
            assert!(!note.exists(), "refused {refused}: said once");
        }
        // Of the version that runs by now: nothing to say, and not kept.
        let scratch = Scratch::new("said-past");
        std::fs::create_dir_all(folder(&scratch.data())).unwrap();
        let note = folder(&scratch.data()).join(SWAP_REFUSED);
        std::fs::write(&note, b"0.1.0\n").unwrap();
        let service = scratch.service(&Server::start().1);
        service.take_staged();
        assert_eq!((service.state().phase, note.exists()), (Phase::Idle, false));
    }

    /// Retry on a failed swap while the launch's own look is still out: ready
    /// stays ready as that look ends, and a release it finds taken back is let
    /// go all the same.
    #[test]
    fn a_retry_stands_past_the_look_it_was_pressed_during() {
        for taken_back in [false, true] {
            let scratch = Scratch::new(&format!("retry-{taken_back}"));
            let (server, source) = Server::start();
            let at = stage_by_hand(&scratch, "0.2.0");
            std::fs::write(at.join(SWAP_FAILED), b"").unwrap();
            let build = std::fs::read(at.join("build.tar.gz")).unwrap();
            if taken_back {
                server.publish(&source, "stable", "0.1.0", 3, None);
            } else {
                server.publish(&source, "stable", "0.2.0", 3, Some(&build));
            }
            let go = server.hold("/channels/stable.json");
            let service = scratch.service(&source);
            service.take_staged();
            assert_eq!(service.state().error_code, Some("swap_failed"));
            let looking = service.clone();
            let look = std::thread::spawn(move || looking.look(false));
            until("the look is out", || server.asked("/channels/stable.json") == 1);
            assert_eq!(service.download(false).unwrap().phase, Phase::Ready);
            go.store(true, Ordering::SeqCst);
            look.join().unwrap();
            let state = service.state();
            let stands = if taken_back { (Phase::Idle, None, None) } else { (Phase::Ready, Some("0.2.0"), None) };
            assert_eq!((state.phase, state.version.as_deref(), state.error_code), stands, "taken back {taken_back}");
            assert_eq!(at.exists(), !taken_back);
            assert_eq!(server.asked("/build.tar.gz"), 0);
        }
    }

    /// Pill could not start: what an earlier launch staged goes in as it
    /// quits, one whose swap failed before too. Not without that, nor while
    /// this version is on probation, nor once Pill has started after all.
    #[cfg(unix)]
    #[test]
    fn a_staged_build_goes_in_at_the_quit_when_pill_could_not_start() {
        for failed_before in [false, true] {
            let scratch = Scratch::new(&format!("no-start-{failed_before}"));
            let (_, source) = Server::start();
            let at = stage_by_hand(&scratch, "0.2.0");
            if failed_before {
                std::fs::write(at.join(SWAP_FAILED), b"").unwrap();
            }
            let service = scratch.service(&source);
            assert!(service.quitting_as(gone_pid(), true).is_none(), "still starting");
            service.boot_failed();
            let old = old_of(&scratch.app());
            scratch.program(&old, "0.0.9");
            assert!(service.quitting_as(gone_pid(), true).is_none(), "on probation");
            std::fs::remove_dir_all(&old).unwrap();
            assert_eq!(service.state().phase, Phase::Idle, "nothing is said of it");
            assert_eq!(at.join(SWAP_FAILED).exists(), failed_before, "nor is what is still to say let go");
            assert!(service.quitting_as(gone_pid(), true).unwrap().wait().unwrap().success());
            assert_eq!(scratch.version(), "0.2.0");
        }
        // "Try again" started it: as any launch from then on.
        let scratch = Scratch::new("no-start-then");
        let (server, source) = Server::start();
        std::fs::write(stage_by_hand(&scratch, "0.2.0").join(SWAP_FAILED), b"").unwrap();
        let service = scratch.service(&source);
        service.boot_failed();
        service.start_with(true);
        until("the failed swap is said", || service.state().error_code == Some("swap_failed"));
        service.boot_failed();
        assert!(service.quitting_as(gone_pid(), true).is_none(), "the person has not tried it again");
        assert_eq!((scratch.version().as_str(), server.asked("/channels/stable.json")), ("0.1.0", 0));
    }

    /// A link among the staged builds is not one of them: what it leads to is
    /// left alone.
    #[cfg(unix)]
    #[test]
    fn tidying_follows_no_link() {
        let scratch = Scratch::new("tidy-link");
        let elsewhere = scratch.0.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("mine.part"), b"x").unwrap();
        std::fs::create_dir_all(folder(&scratch.data())).unwrap();
        std::os::unix::fs::symlink(&elsewhere, folder(&scratch.data()).join("0.3.0")).unwrap();
        tidy(&scratch.data(), "0.1.0");
        assert!(elsewhere.join("mine.part").is_file());
    }

    /// Whatever is asked with nothing to act on is answered, never left
    /// waiting on the updater's own lock: each on a thread of its own, so one
    /// that waits fails here rather than hanging every test.
    #[test]
    fn every_ask_is_answered_with_nothing_to_act_on() {
        let scratch = Scratch::new("answered");
        let (server, source) = Server::start();
        let service = scratch.service(&source);
        let answered = |when: &str| {
            type Ask = fn(&Arc<UpdaterService>) -> UpdaterState;
            let asks: [(&str, Ask); 9] = [
                ("download", |s| s.download(false).unwrap()),
                ("update", |s| s.download(true).unwrap()),
                ("a restart to come", |s| s.schedule_restart(1, false).unwrap().0),
                ("its cancel", |s| s.cancel_restart(false).0),
                ("auto-update's cancel", |s| s.cancel_restart(true).0),
                ("cancel", |s| s.cancel()),
                ("restart", |s| s.ready_to_restart().unwrap().0),
                ("the same channel", |s| s.set_channel("stable").unwrap()),
                ("state", |s| s.state()),
            ];
            for (name, ask) in asks {
                let before = service.state();
                let (say, hear) = std::sync::mpsc::channel();
                let asked = service.clone();
                std::thread::spawn(move || drop(say.send(ask(&asked))));
                let said = hear.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| panic!("{name}, {when}: never answered"));
                assert_eq!(said, before, "{name}, {when}: nothing moved");
            }
        };
        answered("before the first look");
        assert_eq!(service.check(None).unwrap().phase, Phase::Error);
        answered("after a look that failed, with nothing known");
        server.publish(&source, "stable", "0.1.0", 2, None);
        assert_eq!(service.check(None).unwrap().phase, Phase::Idle);
        answered("up to date");
        server.publish(&source, "stable", "0.2.0", 3, None);
        assert_eq!(service.check(None).unwrap().error_code, Some("no_desktop_build"));
        answered("with no build for this system");
    }

    #[test]
    fn a_download_stops_when_the_channel_changes() {
        let scratch = Scratch::new("channel-mid");
        let (server, source) = Server::start();
        let build = vec![7u8; 3_000_000];
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        server.put("/build.tar.gz", Answer::Slowly(build));
        let service = scratch.service(&source);
        service.check(None).unwrap();
        service.download(false).unwrap();
        until("it began", || service.state().bytes_done.is_some_and(|done| done > 0));
        assert_eq!(service.set_channel("redpill").unwrap().phase, Phase::Idle);
        until("its part goes", || scratch.parts() == 0);
        assert_eq!((service.state().phase, service.state().version), (Phase::Idle, None));
        assert!(!folder(&scratch.data()).join("0.2.0/ready.json").exists());
    }

    #[test]
    fn an_install_says_how_it_is_updated_and_touches_nothing_to_know() {
        let scratch = Scratch::new("mode");
        let app = scratch.app();
        assert_eq!(install_mode(Some(&app)), InstallMode::SelfUpdate);
        assert_eq!(install_mode(None), InstallMode::PackageManager);
        assert_eq!(install_mode(Some(&scratch.0.join("nowhere/Pill.app"))), InstallMode::ReadOnly);
        let here = || std::fs::read_dir(scratch.0.join("Applications")).unwrap().count();
        assert_eq!(here(), 1);
        #[cfg(unix)]
        // SAFETY: `geteuid` takes nothing and cannot fail.
        if unsafe { libc::geteuid() } != 0 {
            use std::os::unix::fs::PermissionsExt;
            let folder = scratch.0.join("Applications");
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
            let mode = install_mode(Some(&app));
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(mode, InstallMode::ReadOnly);
        }
        // Refused with its code, and offered all the same.
        let (server, source) = Server::start();
        server.publish(&source, "stable", "0.2.0", 2, Some(b"a build"));
        for (target, mode, code) in [(None, InstallMode::PackageManager, "package_manager"), (Some(scratch.0.join("nowhere/Pill.app")), InstallMode::ReadOnly, "read_only")] {
            let service = Arc::new(UpdaterService::of(&scratch.data(), "0.1.0", target, source.clone(), None));
            assert_eq!(service.check(None).unwrap().phase, Phase::Available);
            assert_eq!(service.download(false).unwrap_err(), code);
            assert_eq!(service.ready_to_restart().unwrap_err(), code);
            assert_eq!((service.state().phase, service.state().install_mode), (Phase::Available, mode));
        }
        assert_eq!(server.asked("/build.tar.gz"), 0);
    }

    #[test]
    fn a_launch_looks_once_and_tidies_what_is_behind_it() {
        let scratch = Scratch::new("launch");
        let (server, source) = Server::start();
        server.publish(&source, "stable", "0.2.0", 2, Some(b"a build"));
        let at = |version: &str| folder(&scratch.data()).join(version);
        for version in ["0.0.9", "0.1.0", "0.3.0"] {
            std::fs::create_dir_all(at(version)).unwrap();
            std::fs::write(at(version).join("build.tar.gz.3.part"), b"cut short").unwrap();
        }
        std::fs::write(folder(&scratch.data()).join("trust-note"), b"x").unwrap();
        let service = scratch.service(&source);
        service.start_with(false);
        service.start_with(false);
        until("the first look", || service.state().phase == Phase::Available);
        assert_eq!(server.asked("/channels/stable.json"), 1, "one loop");
        assert!(!at("0.0.9").exists() && !at("0.1.0").exists() && at("0.3.0").is_dir());
        assert_eq!(scratch.parts(), 0);
        assert!(folder(&scratch.data()).join("trust-note").is_file());

        // Checks off: nothing is fetched by itself; the person may still ask.
        let quiet = scratch.service(&source);
        quiet.start_with(true);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(server.asked("/channels/stable.json"), 1);
        assert_eq!(quiet.check(None).unwrap().phase, Phase::Available);
    }

    /// `image`, staged as `version`'s AppImage by an earlier launch, and the updater that swaps `target` for it
    /// (`appimage`, which moves the same file).
    #[cfg(target_os = "linux")]
    pub(crate) fn ready_with(data: &Path, target: &Path, version: &str, image: &Path) -> Arc<UpdaterService> {
        let at = folder(data).join(version);
        std::fs::create_dir_all(&at).unwrap();
        let file = at.join("build.tar.gz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&file).arg("-C").arg(image.parent().unwrap()).arg(image.file_name().unwrap()).status().unwrap().success());
        let mut build = artifact("build.tar.gz", this_os(), this_arch(), "desktop");
        (build.sha256, build.size) = (pill_release::trust::sha256_file(&file).unwrap(), std::fs::metadata(&file).unwrap().len());
        let (manifest, signature) = signed(&manifest(version, 1, vec![build.clone()]), "primary");
        say_staged(&at, "stable", &build, version, &Signed { manifest, signature }, None).unwrap();
        let service = Arc::new(UpdaterService::of(data, "0.1.0", Some(target.to_path_buf()), Server::start().1, None));
        service.take_staged();
        assert_eq!(service.state().phase, Phase::Ready);
        service
    }

    /// While Pill's file is moved, none is downloaded and no restart begins; and what is swapped after is where it was
    /// moved to, which the page is told of.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_moved_app_is_swapped_where_it_went_and_not_while_it_moves() {
        let scratch = Scratch::new("moved");
        let (server, source) = Server::start();
        let build = scratch.build("0.2.0");
        server.put("/build.tar.gz", Answer::Slowly(build.clone()));
        server.publish(&source, "stable", "0.2.0", 2, Some(&build));
        // Run from where it cannot be replaced.
        let gone = scratch.0.join("nowhere/Pill.app");
        let service = Arc::new(UpdaterService::of(&scratch.data(), "0.1.0", Some(gone), source.clone(), None));
        let heard = heard(&service);
        assert_eq!(service.check(None).unwrap().install_mode, InstallMode::ReadOnly);
        service.set_target(scratch.app());
        assert_eq!(lock(&heard).last().unwrap().install_mode, InstallMode::SelfUpdate);
        let told = lock(&heard).len();
        service.set_target(scratch.app());
        assert_eq!(lock(&heard).len(), told, "said once");

        let held = service.hold().unwrap();
        assert!(service.hold().is_none());
        assert_eq!(service.download(false).unwrap_err(), BUSY);
        assert_eq!(service.check(None).unwrap().phase, Phase::Available, "looking goes on");
        drop(held);
        service.download(false).unwrap();
        assert!(service.hold().is_none(), "nor is it moved while a build comes");
        assert_eq!(settled(&service).phase, Phase::Ready);
        let held = service.hold().unwrap();
        assert_eq!(service.ready_to_restart().unwrap_err(), BUSY);
        assert_eq!((service.state().phase, service.reopens()), (Phase::Ready, false));
        drop(held);
        assert!(service.ready_to_restart().unwrap().1 && service.reopens() && service.hold().is_none());
        // Another helper opens it: this one swaps, and no more.
        assert!(service.quitting_as(gone_pid(), false).unwrap().wait().unwrap().success());
        assert_eq!(scratch.version(), "0.2.0");
        std::thread::sleep(Duration::from_millis(300));
        assert!(!scratch.0.join("ran").exists());
    }

    /// The page's words are held to the same codes (`desktopUpdater.test.mjs`).
    #[test]
    fn every_fault_is_a_code_of_its_own_and_the_state_is_said_as_the_page_reads_it() {
        let codes: std::collections::BTreeSet<&str> = Fault::ALL.iter().map(|f| f.code()).collect();
        assert_eq!(codes.len(), 12);
        assert!(codes.iter().all(|c| c.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')));
        let scratch = Scratch::new("shape");
        let said = serde_json::to_value(scratch.service(&Source::default()).state()).unwrap();
        assert_eq!(
            said,
            serde_json::json!({ "current_version": "0.1.0", "channel": "stable", "channel_pinned": false, "install_mode": "self_update", "phase": "idle", "version": null, "published_at": null, "notes": null, "bytes_done": null, "bytes_total": null, "checked_at": null, "error_code": null, "restart_at": null, "restart_auto": false })
        );
    }

    /// Without a test's own server, only the pinned release server over https.
    #[test]
    fn a_shipped_source_is_https_alone() {
        let source = Source::default();
        assert!(source.https_only());
        assert_eq!(source.channel_url("stable"), "https://releases.pill.dev/channels/stable.json");
        let failure = source.get("http://127.0.0.1:1/channels/stable.json", 10).unwrap_err();
        assert!(failure.said.contains("is not https"), "{}", failure.said);
    }

    #[test]
    fn only_a_port_of_this_machine_is_had_over_http() {
        for base in ["http://127.0.0.1:8899", "http://localhost:1/feed"] {
            assert!(on_this_machine(base), "{base}");
        }
        for base in ["https://releases.pill.dev", "https://127.0.0.1:8899", "http://127.0.0.1", "http://127.0.0.1:80@example.com", "http://localhost:80@example.com/", "http://localhost:1.example.com", "http://u@127.0.0.1:1", "http://127.0.0.1.example.com:1", ""] {
            assert!(!on_this_machine(base), "{base}");
        }
    }

    #[test]
    fn the_commands_are_the_main_windows_on_the_hubs_origin_alone() {
        let said: serde_json::Value = serde_json::from_str(&capability(7420)).unwrap();
        assert_eq!(said["windows"], serde_json::json!(["main"]));
        assert_eq!(said["remote"]["urls"], serde_json::json!(["http://127.0.0.1:7420"]));
        assert_eq!(said["local"], false);
        let build = include_str!("../build.rs");
        let main = include_str!("main.rs");
        let own = include_str!("update.rs");
        for command in COMMANDS {
            assert!(build.contains(&format!("\"{command}\"")), "{command} in build.rs");
            assert!(main.contains(&format!("update::{command},")), "{command} in main.rs");
            assert!(said["permissions"].as_array().unwrap().contains(&serde_json::json!(format!("allow-{}", command.replace('_', "-")))));
            let body = &own[own.find(&format!("pub async fn {command}(")).unwrap()..];
            assert!(body[..body.find("\n}\n").unwrap()].contains("for_caller(&window, &app)?"), "{command} checks who asks");
        }
        assert_eq!(said["permissions"].as_array().unwrap().len(), COMMANDS.len() + 2, "and hearing events");
        assert!(main.contains("update::allow_ipc(app, port)"));
    }
}
