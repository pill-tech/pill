//! The volumes of this machine: its home, its startup disk, and every
//! external SSD, USB drive and network share mounted on it, each looked at
//! to say whether it can be read now and, when not, which permission the
//! system wants given and what to do in plain words.
//!
//! Finding the volumes reads only names (`/Volumes` on macOS,
//! `/proc/mounts` on Linux, the drive letters on Windows), so it never
//! waits on a drive. Each volume is then looked at on a thread of its own,
//! for at most [`PROBE_WAIT`]: a network share or USB drive that does not
//! answer is said to be unreadable, never left to hold the listing up.
//! What was found is kept ([`Volumes`]) and said again at once until the
//! mounts change, a minute passes, or a fresh look is asked for.
//!
//! Nothing here names any one person's folders or drives.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use pill_proto::wire::ReadFailure;
use pill_proto::{DeniedFolder, PermissionKind, Volume, VolumeKind, VolumeStatus, DENIED_MOST};

/// How long one volume has to answer a look.
pub const PROBE_WAIT: Duration = Duration::from_millis(1_500);
/// How long what was found is said again before it is looked at anew, the
/// mounts unchanged.
const KEPT: Duration = Duration::from_secs(60);

/// The id of the home volume and of the startup disk.
pub const HOME_ID: &str = "vol:home";
pub const SYSTEM_ID: &str = "vol:system";

/// The folders in a macOS home the system guards one by one (Files and
/// Folders): looked at for a home's `denied`.
const MAC_PROTECTED: &[&str] = &["Desktop", "Documents", "Downloads"];

/// File systems that are no drive of anyone's (Linux).
const VIRTUAL_FS: &[&str] = &[
    "tmpfs", "devtmpfs", "proc", "sysfs", "overlay", "squashfs", "autofs", "tracefs", "debugfs", "pstore", "securityfs", "efivarfs", "hugetlbfs", "mqueue", "rpc_pipefs", "nsfs", "ramfs",
    "devpts", "configfs", "fusectl", "bpf", "binfmt_misc", "cgroup", "cgroup2",
];

/// File systems that live across the network.
const NETWORK_FS: &[&str] = &["nfs", "nfs4", "cifs", "smb3", "smbfs", "afpfs", "webdav", "fuse.sshfs", "sshfs", "davfs", "fuse.rclone", "9p", "ceph", "glusterfs", "fuse.glusterfs"];

/// `macos`, `linux`, `windows` or the system's own name.
pub fn os_name() -> &'static str {
    std::env::consts::OS
}

/// The home folder.
pub fn home() -> PathBuf {
    crate::expand("~")
}

/// The app the system asks about when it guards a folder: the app the node's
/// program is in, by the name System Settings lists it under (`Pill`, `Pill
/// Node`), else the terminal the node was started from, else the program
/// itself (`pill-node`). The app first, as computer use has it
/// (`os_permissions::host_name`): one opened from a terminal inherits its
/// `TERM_PROGRAM`, and is still the one asked about. Never a person's name or
/// folder.
/// Read once: neither changes while the node runs.
pub fn permission_subject() -> String {
    static SUBJECT: OnceLock<String> = OnceLock::new();
    SUBJECT.get_or_init(|| subject_started_as(std::env::var("TERM_PROGRAM").ok().as_deref(), std::env::current_exe().ok())).clone()
}

/// [`subject_of`] for a node started as `exe`: by its real program, a link to
/// it (`/usr/local/bin/pill-node`) resolved first.
fn subject_started_as(term: Option<&str>, exe: Option<PathBuf>) -> String {
    let exe = exe.map(|exe| exe.canonicalize().unwrap_or(exe));
    subject_of(term, exe.as_deref())
}

fn subject_of(term: Option<&str>, exe: Option<&Path>) -> String {
    if let Some(app) = exe.and_then(crate::app_bundle::host_app_name) {
        return app;
    }
    let known = match term.map(str::trim) {
        Some("Apple_Terminal") => Some("Terminal"),
        Some("iTerm.app") => Some("iTerm"),
        Some("WarpTerminal") => Some("Warp"),
        Some("ghostty") => Some("Ghostty"),
        Some("WezTerm") => Some("WezTerm"),
        Some("vscode") => Some("Visual Studio Code"),
        Some("Hyper") => Some("Hyper"),
        _ => None,
    };
    if let Some(known) = known {
        return known.to_owned();
    }
    exe.and_then(Path::file_name).map(|name| name.to_string_lossy().trim_end_matches(".exe").to_owned()).filter(|name| !name.is_empty()).unwrap_or_else(|| "pill-node".into())
}

/// A mount found by its name alone, not yet looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountPoint {
    pub path: PathBuf,
    pub name: String,
    pub kind: VolumeKind,
    pub fs_type: Option<String>,
    pub device: Option<String>,
}

/// The startup disk: `/`, or the system drive on Windows.
#[cfg(windows)]
fn system_root() -> MountPoint {
    let drive = std::env::var("SystemDrive").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "C:".into());
    let drive = drive.trim_end_matches(['\\', '/']).to_owned();
    MountPoint { path: PathBuf::from(format!("{drive}\\")), name: drive, kind: VolumeKind::Internal, fs_type: None, device: None }
}

/// The startup disk: `/`, or the system drive on Windows.
#[cfg(not(windows))]
fn system_root() -> MountPoint {
    MountPoint { path: PathBuf::from("/"), name: if cfg!(target_os = "macos") { "Startup disk".into() } else { "System".into() }, kind: VolumeKind::Internal, fs_type: None, device: None }
}

/// Every mount besides home, by name alone: the startup disk first, then
/// the drives, each once.
pub fn mount_points() -> Vec<MountPoint> {
    let mut out = vec![system_root()];
    #[cfg(target_os = "macos")]
    out.extend(mac_mounts(Path::new("/Volumes")));
    #[cfg(target_os = "linux")]
    if let Ok(text) = std::fs::read_to_string("/proc/self/mounts").or_else(|_| std::fs::read_to_string("/proc/mounts")) {
        out.extend(parse_mounts(&text));
    }
    #[cfg(windows)]
    out.extend(windows::drives());
    out
}

/// What `/Volumes` holds that is a drive: never a dot name, the startup disk
/// by its other name (a link to `/`), or the system's own snapshots.
#[cfg(any(target_os = "macos", test))]
fn mac_mounts(volumes: &Path) -> Vec<MountPoint> {
    let Ok(read) = std::fs::read_dir(volumes) else { return Vec::new() };
    let mut out: Vec<MountPoint> = Vec::new();
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name.starts_with("com.apple.") || name.starts_with(".timemachine") {
            continue;
        }
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_symlink()) {
            // `Macintosh HD` is a link to `/`: the startup disk, listed once.
            match std::fs::read_link(&path) {
                Ok(to) if to == Path::new("/") => continue,
                _ => {}
            }
        }
        out.push(MountPoint { path, name, kind: VolumeKind::External, fs_type: None, device: None });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// `/proc/mounts`' user drives: under `/media`, `/run/media` or `/mnt`,
/// never a file system that is no drive, each mount point once (the last
/// mount over it wins).
pub fn parse_mounts(text: &str) -> Vec<MountPoint> {
    let mut out: Vec<MountPoint> = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (Some(device), Some(point), Some(fs)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let point = unescape_mount(point);
        let user = point == "/mnt" || ["/media/", "/run/media/", "/mnt/"].iter().any(|top| point.starts_with(top));
        if !user || virtual_fs(fs) {
            continue;
        }
        let kind = if network_fs(fs) {
            VolumeKind::Network
        } else if point.starts_with("/media/") || point.starts_with("/run/media/") {
            VolumeKind::Removable
        } else {
            VolumeKind::External
        };
        let name = Path::new(&point).file_name().map_or_else(|| point.clone(), |n| n.to_string_lossy().into_owned());
        out.retain(|had| had.path != Path::new(&point));
        out.push(MountPoint { path: PathBuf::from(&point), name, kind, fs_type: Some(fs.to_owned()), device: Some(unescape_mount(device)) });
    }
    out
}

/// A mount's path as `/proc/mounts` writes it: `\040` for a space, and so on.
fn unescape_mount(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 4 <= bytes.len() && bytes[i + 1..i + 4].iter().all(|b| (b'0'..=b'7').contains(b)) {
            let n = (bytes[i + 1] - b'0') as u32 * 64 + (bytes[i + 2] - b'0') as u32 * 8 + (bytes[i + 3] - b'0') as u32;
            if let Ok(byte) = u8::try_from(n) {
                out.push(byte);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn virtual_fs(fs: &str) -> bool {
    VIRTUAL_FS.contains(&fs) || fs.starts_with("cgroup") || fs.starts_with("fuse.snap") || fs == "fuse.portal" || fs == "fuse.gvfsd-fuse"
}

fn network_fs(fs: &str) -> bool {
    NETWORK_FS.contains(&fs) || fs.starts_with("nfs") || fs.starts_with("smb")
}

/// A stable id. With the system's own volume id (its UUID: the same
/// across plugs, renames and macOS's `Name 1` re-mounts) the id is a hash
/// of that alone, `vol:<hash>`; without one, `vol:<name>-<hash>` of the
/// mount's path.
pub fn volume_id(name: &str, stable: Option<&str>, path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let short = |source: String| -> String { Sha256::digest(source.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect() };
    if let Some(id) = stable.map(str::trim).filter(|id| !id.is_empty()) {
        return format!("vol:{}", short(format!("uuid:{}", id.to_ascii_lowercase())));
    }
    let mut slug: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    while slug.contains("--") {
        slug = slug.replace("--", "-");
    }
    let slug: String = slug.trim_matches('-').chars().take(32).collect();
    let slug = if slug.is_empty() { "drive".to_owned() } else { slug };
    format!("vol:{slug}-{}", short(format!("path:{}", path.to_string_lossy())))
}

// --- a look at a folder ---------------------------------------------------------

/// Whether a folder can be read: opened and its first name read, a read
/// macOS interrupts (EINTR, its privacy service not answering) tried once
/// more, as the node's own folder reads do.
pub fn probe_dir(path: &Path) -> io::Result<()> {
    let once = || -> io::Result<()> {
        let mut read = std::fs::read_dir(path)?;
        match read.next() {
            Some(Err(err)) => Err(err),
            _ => Ok(()),
        }
    };
    match once() {
        Err(err) if err.kind() == io::ErrorKind::Interrupted => once(),
        done => done,
    }
}

/// How a failed read reads to a person: its status, the permission the
/// system wants (if any), and what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub status: VolumeStatus,
    pub permission_kind: Option<PermissionKind>,
    pub hint: String,
}

/// Where a path lies, for which permission guards it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// A drive under `/Volumes` (macOS), or any drive elsewhere.
    Drive,
    /// A network share.
    Network,
    /// One of the home's guarded folders (Desktop, Documents, Downloads).
    Protected,
    /// Anywhere else.
    Other,
}

/// Where `path` lies, on this system.
pub fn spot_of(path: &Path, home: &Path) -> Spot {
    if cfg!(target_os = "macos") || cfg!(test) {
        if let Ok(rest) = path.strip_prefix(home) {
            if rest.components().next().is_some_and(|first| MAC_PROTECTED.iter().any(|p| first.as_os_str() == *p)) {
                return Spot::Protected;
            }
        }
        if path.starts_with("/Volumes") {
            return Spot::Drive;
        }
    }
    Spot::Other
}

/// What a failed read means, by the error the system gave, where it was,
/// and on which system. `subject` is the app the system asks about.
pub fn verdict(err: &io::Error, spot: Spot, macos: bool, subject: &str) -> Verdict {
    verdict_of(err.kind(), err.raw_os_error(), spot, macos, subject)
}

/// [`verdict`], from the error's kind and the system's own number for it.
/// The number is read as an errno on Unix alone: on Windows its codes mean
/// other things (1 is `ERROR_INVALID_FUNCTION`, never "denied").
pub fn verdict_of(kind: io::ErrorKind, raw: Option<i32>, spot: Spot, macos: bool, subject: &str) -> Verdict {
    let errno = if cfg!(unix) { raw } else { None };
    let denied = kind == io::ErrorKind::PermissionDenied || matches!(errno, Some(1) | Some(13));
    let interrupted = kind == io::ErrorKind::Interrupted || errno == Some(4);
    if kind == io::ErrorKind::NotFound || errno == Some(2) {
        return Verdict { status: VolumeStatus::Unmounted, permission_kind: None, hint: "It isn't there any more: the drive may have been unplugged or unmounted. Plug it in again, then retry.".into() };
    }
    if interrupted && macos {
        return Verdict {
            status: VolumeStatus::NeedsPermission,
            permission_kind: Some(PermissionKind::TccdInterrupted),
            hint: "macOS's privacy service didn't answer whether this may be read. Try again; if it keeps happening, restart the Mac.".into(),
        };
    }
    if denied {
        if !macos {
            return Verdict {
                status: VolumeStatus::NeedsPermission,
                permission_kind: Some(PermissionKind::OsDenied),
                hint: "This machine's user isn't allowed to read it. Change the folder's permissions or the drive's mount options, then retry.".into(),
            };
        }
        return match spot {
            Spot::Drive => Verdict {
                status: VolumeStatus::NeedsPermission,
                permission_kind: Some(PermissionKind::MacosRemovableVolumes),
                hint: format!("Allow {subject} to read removable volumes: System Settings → Privacy & Security → Files and Folders → {subject} → Removable Volumes. Or give it Full Disk Access. Then retry."),
            },
            Spot::Protected => Verdict {
                status: VolumeStatus::NeedsPermission,
                permission_kind: Some(PermissionKind::MacosFilesAndFolders),
                hint: format!("Allow {subject} to read this folder: System Settings → Privacy & Security → Files and Folders → {subject}. Then retry."),
            },
            Spot::Network | Spot::Other => Verdict {
                status: VolumeStatus::NeedsPermission,
                permission_kind: Some(PermissionKind::MacosFullDiskAccess),
                hint: format!("Give {subject} Full Disk Access: System Settings → Privacy & Security → Full Disk Access. Then retry."),
            },
        };
    }
    Verdict { status: VolumeStatus::Unreadable, permission_kind: None, hint: "It couldn't be read. Check that the drive is connected and working, then retry.".into() }
}

// --- one volume, looked at ----------------------------------------------------------

/// The looks going on, by the path each looks at: one at a time for each,
/// so a drive that never answers holds one thread, never one more per look.
/// A look whose path still has one going is not started again; it is said
/// to be still not answering.
#[derive(Default)]
pub struct Inflight {
    paths: Mutex<HashMap<PathBuf, Instant>>,
}

impl Inflight {
    fn paths(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Instant>> {
        self.paths.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Since when a look at `path` goes, if one does.
    pub fn since(&self, path: &Path) -> Option<Instant> {
        self.paths().get(path).copied()
    }

    /// `look` run on a thread of its own, its answer sent: `None` when a
    /// look at `path` still goes from before (or no thread could be made).
    pub fn start<T: Send + 'static>(self: &Arc<Self>, path: &Path, look: impl FnOnce() -> T + Send + 'static) -> Option<mpsc::Receiver<T>> {
        match self.start_named(path, "pill-volume-look", look) {
            Start::Started(got) => Some(got),
            Start::Busy(_) | Start::Failed => None,
        }
    }

    /// As [`Inflight::start`], on a thread called `name`, saying why a look
    /// was not started: one at `path` still goes (since when, as the lock
    /// held it), or no thread could be made.
    pub(crate) fn start_named<T: Send + 'static>(self: &Arc<Self>, path: &Path, name: &str, look: impl FnOnce() -> T + Send + 'static) -> Start<T> {
        {
            let mut paths = self.paths();
            if let Some(since) = paths.get(path) {
                return Start::Busy(*since);
            }
            paths.insert(path.to_path_buf(), Instant::now());
        }
        let (send, got) = mpsc::channel();
        let (me, at) = (self.clone(), path.to_path_buf());
        let started = std::thread::Builder::new().name(name.into()).spawn(move || {
            let answer = look();
            me.paths().remove(&at);
            let _ = send.send(answer);
        });
        if started.is_err() {
            self.paths().remove(path);
            return Start::Failed;
        }
        Start::Started(got)
    }

    /// How many looks go on now.
    pub fn going(&self) -> usize {
        self.paths().len()
    }
}

/// Whether [`Inflight::start_named`] started a look.
pub(crate) enum Start<T> {
    /// Started: its answer comes here.
    Started(mpsc::Receiver<T>),
    /// A look at that path goes on from before, since then.
    Busy(Instant),
    /// No thread could be made for it.
    Failed,
}

/// What a look at one volume found.
struct Looked {
    ok: io::Result<()>,
    total: Option<u64>,
    available: Option<u64>,
    fs_type: Option<String>,
    stable: Option<String>,
    network: bool,
    removable: bool,
    /// Not a mount of its own (an empty folder left in `/Volumes`).
    not_mounted: bool,
}

/// Look at one mount: can it be read, how big, what kind. Blocking: run it
/// through [`Inflight::start`].
fn look(point: &MountPoint, home: bool) -> Looked {
    let path = &point.path;
    let mut looked = Looked { ok: probe_dir(path), total: None, available: None, fs_type: point.fs_type.clone(), stable: None, network: point.kind == VolumeKind::Network, removable: point.kind == VolumeKind::Removable, not_mounted: false };
    #[cfg(unix)]
    if let Some((total, available)) = unix::space(path) {
        looked.total = Some(total);
        looked.available = Some(available);
    }
    #[cfg(target_os = "macos")]
    if let Some(fs) = unix::mac_fs(path) {
        looked.fs_type = Some(fs.kind);
        looked.network |= !fs.local || NETWORK_FS.contains(&looked.fs_type.as_deref().unwrap_or_default());
        looked.removable |= fs.removable;
        // A folder left in /Volumes with nothing mounted on it: on the
        // startup disk, not a drive.
        looked.not_mounted = !home && point.kind != VolumeKind::Internal && fs.root_fs;
        looked.stable = unix::mac_volume_uuid(path);
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(device) = &point.device {
            looked.stable = unix::linux_uuid(device);
            looked.removable |= unix::linux_removable(device);
        }
    }
    #[cfg(windows)]
    if let Some((serial, fs)) = windows::volume_info(path) {
        looked.stable = Some(format!("{serial:08x}"));
        looked.fs_type = Some(fs);
    }
    #[cfg(windows)]
    if let Some((total, available)) = windows::space(path) {
        looked.total = Some(total);
        looked.available = Some(available);
    }
    let _ = home;
    looked
}

/// How a look ended: its answer, or that it did not answer in time
/// (`stuck` when one from before was still going, so none was started).
enum Answer<T> {
    Done(T),
    Late,
    Stuck,
}

/// The answer to a look started with [`Inflight::start`], waited on until
/// `deadline` at most.
fn answer<T>(started: Option<mpsc::Receiver<T>>, deadline: Instant) -> Answer<T> {
    match started {
        None => Answer::Stuck,
        Some(got) => match got.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(done) => Answer::Done(done),
            Err(_) => Answer::Late,
        },
    }
}

/// Whether a drive's look said there is nothing to list: gone since it was
/// named (`NotFound`), or, on Windows, a drive with no disk in it.
fn nothing_there(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::NotFound {
        return true;
    }
    // ERROR_NOT_READY: a card reader or a DVD drive with no media.
    cfg!(windows) && err.raw_os_error() == Some(21)
}

/// A volume as said, from what a look at it found; `None` for one that is
/// no volume to list (gone since it was named, nothing mounted there, no
/// disk in it).
fn volume_of(point: &MountPoint, looked: Answer<Looked>, subject: &str, home: &Path) -> Option<Volume> {
    let macos = cfg!(target_os = "macos");
    let kind = point.kind;
    let mut volume = Volume { name: point.name.clone(), path: point.path.to_string_lossy().into_owned(), kind, fs_type: point.fs_type.clone(), ..Volume::default() };
    let looked = match looked {
        Answer::Done(looked) => looked,
        late => {
            volume.id = match kind {
                VolumeKind::Home => HOME_ID.into(),
                VolumeKind::Internal => SYSTEM_ID.into(),
                _ => volume_id(&point.name, None, &point.path),
            };
            volume.status = VolumeStatus::Unreadable;
            volume.error = Some(match late {
                Answer::Stuck => "it has not answered a look from before yet".into(),
                _ => format!("it did not answer within {} s", PROBE_WAIT.as_millis() as f64 / 1000.0),
            });
            volume.hint = Some("The drive isn't answering. Check that it's connected (for a network share, that the network is up), then retry.".into());
            volume.removable = kind == VolumeKind::Removable;
            return Some(volume);
        }
    };
    if looked.not_mounted {
        return None;
    }
    if let Err(err) = &looked.ok {
        if !matches!(kind, VolumeKind::Home | VolumeKind::Internal) && nothing_there(err) {
            return None;
        }
    }
    volume.kind = match kind {
        VolumeKind::Home | VolumeKind::Internal => kind,
        _ if looked.network => VolumeKind::Network,
        _ if looked.removable => VolumeKind::Removable,
        other => other,
    };
    volume.removable = looked.removable && !matches!(volume.kind, VolumeKind::Home | VolumeKind::Internal);
    volume.id = match volume.kind {
        VolumeKind::Home => HOME_ID.into(),
        VolumeKind::Internal => SYSTEM_ID.into(),
        _ => volume_id(&point.name, looked.stable.as_deref(), &point.path),
    };
    volume.total_bytes = looked.total;
    volume.available_bytes = looked.available;
    volume.fs_type = looked.fs_type.or(volume.fs_type);
    match &looked.ok {
        Ok(()) => volume.status = VolumeStatus::Ready,
        Err(err) => {
            let spot = if volume.kind == VolumeKind::Network { Spot::Network } else { spot_of(&point.path, home) };
            let said = verdict(err, spot, macos, subject);
            volume.status = said.status;
            volume.permission_kind = said.permission_kind;
            volume.hint = Some(said.hint);
            volume.error = Some(err.to_string());
        }
    }
    if volume.permission_kind.is_some() {
        volume.permission_subject = Some(subject.to_owned());
    }
    Some(volume)
}

/// Every volume, each looked at at once and none waited on past
/// [`PROBE_WAIT`]. A drive whose look from before still goes gets no other
/// look: it is said as it was last (`previous`) while that look is younger
/// than [`PROBE_WAIT`], and as still not answering after. On macOS,
/// Home's guarded folders are looked at apart from Home itself: one waiting
/// on a consent prompt leaves Home ready, and is named in Home's `denied`
/// only once the system said no.
pub fn discover(inflight: &Arc<Inflight>, previous: &[Volume]) -> Vec<Volume> {
    let home = home();
    let subject = permission_subject();
    let home_point = MountPoint { path: home.clone(), name: "Home".into(), kind: VolumeKind::Home, fs_type: None, device: None };
    let points: Vec<MountPoint> = std::iter::once(home_point).chain(mount_points()).collect();
    let deadline = Instant::now() + PROBE_WAIT;
    let waiting: Vec<(MountPoint, Option<mpsc::Receiver<Looked>>)> = points
        .into_iter()
        .map(|point| {
            let (at, is_home) = (point.clone(), point.kind == VolumeKind::Home);
            let started = inflight.start(&point.path, move || look(&at, is_home));
            (point, started)
        })
        .collect();
    let guarded: Vec<(PathBuf, Option<mpsc::Receiver<io::Result<()>>>)> = if cfg!(target_os = "macos") {
        MAC_PROTECTED
            .iter()
            .map(|folder| {
                let at = home.join(folder);
                let probe = at.clone();
                let started = inflight.start(&at, move || probe_dir(&probe));
                (at, started)
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut out: Vec<Volume> = Vec::new();
    for (point, started) in waiting {
        let looked = answer(started, deadline);
        if matches!(looked, Answer::Stuck) {
            let young = inflight.since(&point.path).is_none_or(|at| at.elapsed() < PROBE_WAIT);
            if let Some(was) = previous.iter().find(|v| Path::new(&v.path) == point.path).filter(|_| young) {
                if !out.iter().any(|had| had.id == was.id) {
                    out.push(was.clone());
                }
                continue;
            }
        }
        if let Some(volume) = volume_of(&point, looked, &subject, &home) {
            // The same drive by two names (a bind mount, a link): once.
            if !out.iter().any(|had| had.id == volume.id && volume.kind != VolumeKind::Home) {
                out.push(volume);
            }
        }
    }
    let mut denied: Vec<DeniedFolder> = Vec::new();
    for (at, started) in guarded {
        if let Answer::Done(Err(err)) = answer(started, deadline) {
            let refused = err.kind() == io::ErrorKind::PermissionDenied || matches!(err.raw_os_error(), Some(1) | Some(13) | Some(4));
            if refused {
                if let Some(kind) = verdict(&err, Spot::Protected, true, &subject).permission_kind {
                    denied.push(DeniedFolder { path: at.to_string_lossy().into_owned(), permission_kind: kind });
                }
            }
        }
    }
    if let Some(home_volume) = out.iter_mut().find(|v| v.kind == VolumeKind::Home) {
        if home_volume.status == VolumeStatus::Ready && !denied.is_empty() {
            denied.truncate(DENIED_MOST);
            // Home reads, but folders in it are guarded: said, and still indexed.
            home_volume.status = VolumeStatus::NeedsPermission;
            home_volume.permission_kind = Some(denied[0].permission_kind);
            home_volume.permission_subject = Some(subject.clone());
            home_volume.hint = Some(format!("Some folders in your home need permission. Allow {subject} in System Settings → Privacy & Security → Files and Folders, then retry."));
            home_volume.denied = denied;
        }
    }
    out
}

// --- kept --------------------------------------------------------------------------

/// What was found of the volumes, kept and said again at once (from memory:
/// safe to ask every few seconds). It is looked at again in the background
/// when the mounts change or [`KEPT`] passes, and at once when a fresh look
/// is asked for or there is none yet. `rev` goes up whenever the mounts or
/// any volume's status change, from a start that is the time the node
/// started, so it never goes back when the node restarts.
pub struct Volumes {
    kept: Mutex<Kept>,
    inflight: Arc<Inflight>,
    refreshing: AtomicBool,
    /// One look at all the volumes at a time: another caller waits for it
    /// and takes what it found.
    discovering: Mutex<()>,
}

impl Default for Volumes {
    fn default() -> Self {
        Volumes { kept: Mutex::new(Kept { rev: crate::now_millis().max(1) as u64, ..Kept::default() }), inflight: Arc::default(), refreshing: AtomicBool::new(false), discovering: Mutex::new(()) }
    }
}

#[derive(Default)]
struct Kept {
    key: Vec<PathBuf>,
    volumes: Vec<Volume>,
    rev: u64,
    at: Option<Instant>,
    refreshed_at: i64,
    /// Every drive seen, by its path, with its id: a read under one gone
    /// since is said to be on that volume, unmounted.
    seen: HashMap<PathBuf, String>,
}

/// The volumes, how often they changed, and when they were looked at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub volumes: Vec<Volume>,
    pub rev: u64,
    pub refreshed_at: i64,
}

impl Volumes {
    pub fn new() -> Self {
        Self::default()
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The mounts by name alone: cheap, never waits on a drive.
    pub fn mount_key() -> Vec<PathBuf> {
        let mut key: Vec<PathBuf> = mount_points().into_iter().map(|point| point.path).collect();
        key.sort();
        key
    }

    /// The volumes. From memory, unless `fresh` asks for a look now or there
    /// has been none yet (each look bounded by [`PROBE_WAIT`]); kept ones
    /// that are stale are looked at again in the background.
    pub fn list(self: &Arc<Self>, fresh: bool) -> Listed {
        let key = Self::mount_key();
        let (never, stale) = {
            let kept = self.kept();
            (kept.at.is_none(), kept.key != key || kept.at.is_some_and(|at| at.elapsed() >= KEPT))
        };
        if fresh || never {
            return self.look_now(key);
        }
        if stale && !self.refreshing.swap(true, Ordering::AcqRel) {
            let me = self.clone();
            let started = std::thread::Builder::new().name("pill-volumes".into()).spawn(move || {
                me.look_now(key);
                me.refreshing.store(false, Ordering::Release);
            });
            if started.is_err() {
                self.refreshing.store(false, Ordering::Release);
            }
        }
        self.listed()
    }

    /// The volumes looked at now, one look at a time: a caller that waited
    /// on another's look takes what it found rather than look again.
    fn look_now(&self, key: Vec<PathBuf>) -> Listed {
        let asked = Instant::now();
        let _one = self.discovering.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.kept().at.is_some_and(|at| at >= asked) {
            return self.listed();
        }
        let previous = self.kept().volumes.clone();
        let found = discover(&self.inflight, &previous);
        self.keep(key, found)
    }

    /// What is kept, as it is: no look at all.
    pub fn listed(&self) -> Listed {
        let kept = self.kept();
        Listed { volumes: kept.volumes.clone(), rev: kept.rev, refreshed_at: kept.refreshed_at }
    }

    /// The volumes a look found, kept for mounts `key`: `rev` goes up when
    /// anything a client shows changed.
    fn keep(&self, key: Vec<PathBuf>, volumes: Vec<Volume>) -> Listed {
        let mut kept = self.kept();
        let changed = kept.at.is_none()
            || kept.key != key
            || kept.volumes.len() != volumes.len()
            || kept.volumes.iter().zip(&volumes).any(|(a, b)| a.id != b.id || a.path != b.path || a.status != b.status || a.permission_kind != b.permission_kind || a.denied != b.denied);
        if changed {
            kept.rev += 1;
        }
        for volume in &volumes {
            if !matches!(volume.kind, VolumeKind::Home | VolumeKind::Internal) {
                kept.seen.insert(PathBuf::from(&volume.path), volume.id.clone());
            }
        }
        kept.volumes = volumes;
        kept.key = key;
        kept.at = Some(Instant::now());
        kept.refreshed_at = crate::now_millis();
        Listed { volumes: kept.volumes.clone(), rev: kept.rev, refreshed_at: kept.refreshed_at }
    }

    /// How many looks at drives go on now (one at most for each).
    pub fn looks_going(&self) -> usize {
        self.inflight.going()
    }

    /// The id of a drive seen at `path` before, gone or not.
    pub fn seen_id(&self, path: &Path) -> Option<String> {
        self.kept().seen.get(path).cloned()
    }

    /// The volume a path lies on, of those listed last: the one whose path
    /// is the longest that holds it.
    pub fn volume_of_path(&self, path: &Path) -> Option<Volume> {
        let kept = self.kept();
        kept.volumes.iter().filter(|v| path.starts_with(&v.path)).max_by_key(|v| v.path.len()).cloned()
    }

    /// Why a listing or a read of `path` failed, as the app can act on it,
    /// from the system's own failure ([`crate::OsFailure`]) and the volumes
    /// kept: never a look at the path again (no `stat`, no `open`). None
    /// when Pill itself refused it (a secret, a place outside the request's),
    /// or for a file that is simply not there.
    pub fn classify(&self, path: &str, failure: Option<crate::OsFailure>) -> ReadFailure {
        let Some(failure) = failure else { return ReadFailure::default() };
        let named = path.trim();
        let expanded = crate::expand(named.strip_prefix("file://").unwrap_or(named));
        if !expanded.is_absolute() {
            return ReadFailure::default();
        }
        let volume = self.volume_of_path(&expanded);
        if failure.kind == io::ErrorKind::NotFound {
            // Under a drive seen before and no longer listed: unmounted.
            let kept = self.kept();
            let gone = kept.seen.iter().filter(|(root, _)| expanded.starts_with(root) && !kept.volumes.iter().any(|v| Path::new(&v.path) == root.as_path())).max_by_key(|(root, _)| root.components().count());
            return match gone {
                Some((_, id)) => ReadFailure { status: Some(VolumeStatus::Unmounted), volume_id: Some(id.clone()), hint: Some("The drive isn't mounted any more. Plug it in again, then retry.".into()), ..ReadFailure::default() },
                None => ReadFailure::default(),
            };
        }
        let subject = permission_subject();
        let spot = match &volume {
            Some(v) if v.kind == VolumeKind::Network => Spot::Network,
            _ => spot_of(&expanded, &home()),
        };
        let said = verdict_of(failure.kind, failure.raw, spot, cfg!(target_os = "macos"), &subject);
        ReadFailure {
            status: Some(said.status),
            permission_subject: said.permission_kind.map(|_| subject.clone()),
            permission_kind: said.permission_kind,
            volume_id: volume.map(|v| v.id),
            hint: Some(said.hint),
        }
    }
}

/// The root of the drive `path` would be on, when that drive is not
/// mounted: `/Volumes/<name>` (macOS), `/media/<user>/<name>`,
/// `/run/media/<user>/<name>` or `/mnt/<name>` (Linux), `X:\` (Windows),
/// and nothing there now.
pub fn gone_drive_root(path: &Path) -> Option<PathBuf> {
    let parts: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let depth = match parts.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["/", "Volumes", _, ..] => 3,
        ["/", "media", _, _, ..] => 4,
        ["/", "run", "media", _, _, ..] => 5,
        ["/", "mnt", _, ..] => 3,
        #[cfg(windows)]
        [drive, ..] if drive.len() == 2 && drive.ends_with(':') => 1,
        _ => return None,
    };
    let root: PathBuf = path.components().take(depth).collect();
    let mut parent = root.clone();
    parent.pop();
    (!root.exists() && (depth == 1 || parent.is_dir())).then_some(root)
}

#[cfg(unix)]
mod unix {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    fn c_path(path: &Path) -> Option<CString> {
        CString::new(path.as_os_str().as_bytes()).ok()
    }

    /// The volume's size and what is free, in bytes: from `statfs`, whose
    /// block counts are 64-bit on macOS (`statvfs`'s are 32-bit there).
    #[cfg(target_os = "macos")]
    pub fn space(path: &Path) -> Option<(u64, u64)> {
        let at = c_path(path)?;
        // SAFETY: a zeroed `statfs` is a valid value to fill.
        let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: a path in a live C string and a `statfs` to fill.
        if unsafe { libc::statfs(at.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        let unit = stat.f_bsize as u64;
        Some((stat.f_blocks.saturating_mul(unit), stat.f_bavail.saturating_mul(unit)))
    }

    /// The volume's size and what is free, in bytes.
    #[cfg(not(target_os = "macos"))]
    pub fn space(path: &Path) -> Option<(u64, u64)> {
        let at = c_path(path)?;
        // SAFETY: a zeroed `statvfs` is a valid value to fill.
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: a path in a live C string and a `statvfs` to fill.
        if unsafe { libc::statvfs(at.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        let unit = if stat.f_frsize > 0 { stat.f_frsize as u64 } else { stat.f_bsize as u64 };
        Some(((stat.f_blocks as u64).saturating_mul(unit), (stat.f_bavail as u64).saturating_mul(unit)))
    }

    #[cfg(target_os = "macos")]
    pub struct MacFs {
        pub kind: String,
        pub local: bool,
        pub removable: bool,
        pub root_fs: bool,
    }

    /// What macOS says of the file system a path is on.
    #[cfg(target_os = "macos")]
    pub fn mac_fs(path: &Path) -> Option<MacFs> {
        /// `MNT_REMOVABLE` in `<sys/mount.h>`: the media can be taken out.
        const MNT_REMOVABLE: u32 = 0x0000_0200;
        let at = c_path(path)?;
        // SAFETY: a zeroed `statfs` is a valid value to fill.
        let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: a path in a live C string and a `statfs` to fill.
        if unsafe { libc::statfs(at.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        let name: Vec<u8> = stat.f_fstypename.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
        let flags = stat.f_flags;
        // The startup disk's own mount: a folder left in /Volumes is on it.
        let mounted_on: Vec<u8> = stat.f_mntonname.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
        let root_fs = mounted_on.as_slice() == b"/" || mounted_on.as_slice() == b"/System/Volumes/Data";
        Some(MacFs { kind: String::from_utf8_lossy(&name).into_owned(), local: flags & libc::MNT_LOCAL as u32 != 0, removable: flags & MNT_REMOVABLE != 0, root_fs })
    }

    /// The volume's own UUID (the same however often it is plugged in), as
    /// macOS keeps it.
    #[cfg(target_os = "macos")]
    pub fn mac_volume_uuid(path: &Path) -> Option<String> {
        #[repr(C)]
        struct Answer {
            length: u32,
            uuid: [u8; 16],
        }
        let at = c_path(path)?;
        // SAFETY: zeroed plain structs are valid values to fill.
        let mut list: libc::attrlist = unsafe { std::mem::zeroed() };
        list.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        list.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_UUID;
        let mut answer = Answer { length: 0, uuid: [0; 16] };
        // SAFETY: a path in a live C string, an attribute list and a buffer of the size said.
        let done = unsafe {
            libc::getattrlist(at.as_ptr(), (&mut list as *mut libc::attrlist).cast(), (&mut answer as *mut Answer).cast(), std::mem::size_of::<Answer>(), 0)
        };
        if done != 0 || answer.uuid == [0; 16] {
            return None;
        }
        Some(answer.uuid.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// The file system's UUID, from `/dev/disk/by-uuid`.
    #[cfg(target_os = "linux")]
    pub fn linux_uuid(device: &str) -> Option<String> {
        let device = std::fs::canonicalize(device).ok()?;
        for entry in std::fs::read_dir("/dev/disk/by-uuid").ok()?.flatten() {
            if std::fs::canonicalize(entry.path()).ok().as_deref() == Some(device.as_path()) {
                return Some(entry.file_name().to_string_lossy().into_owned());
            }
        }
        None
    }

    /// Whether the disk a device is on says it is removable (`/sys/block`).
    #[cfg(target_os = "linux")]
    pub fn linux_removable(device: &str) -> bool {
        let Some(name) = Path::new(device).file_name().map(|n| n.to_string_lossy().into_owned()) else { return false };
        // `sdb1` is on `sdb`; `nvme0n1p2` on `nvme0n1`; `mmcblk0p1` on `mmcblk0`.
        let disk = if name.starts_with("nvme") || name.starts_with("mmcblk") {
            name.rsplit_once('p').filter(|(_, part)| part.chars().all(|c| c.is_ascii_digit())).map_or(name.clone(), |(disk, _)| disk.to_owned())
        } else {
            name.trim_end_matches(|c: char| c.is_ascii_digit()).to_owned()
        };
        std::fs::read_to_string(format!("/sys/block/{disk}/removable")).is_ok_and(|text| text.trim() == "1")
    }
}

#[cfg(windows)]
mod windows {
    use super::MountPoint;
    use pill_proto::VolumeKind;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetDiskFreeSpaceExW(root: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        fn GetVolumeInformationW(root: *const u16, name: *mut u16, name_len: u32, serial: *mut u32, max_component: *mut u32, flags: *mut u32, fs: *mut u16, fs_len: u32) -> i32;
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Every drive letter but the system's own (Home and the startup disk
    /// cover it), A: and B: left out.
    pub fn drives() -> Vec<MountPoint> {
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_ascii_uppercase();
        // SAFETY: no arguments; returns a bit mask.
        let mask = unsafe { GetLogicalDrives() };
        let mut out = Vec::new();
        for n in 2..26u32 {
            if mask & (1 << n) == 0 {
                continue;
            }
            let letter = char::from(b'A' + n as u8);
            let name = format!("{letter}:");
            if name == system.trim_end_matches(['\\', '/']) {
                continue;
            }
            let path = PathBuf::from(format!("{name}\\"));
            // SAFETY: a NUL-ended wide string, alive for the call.
            let kind = match unsafe { GetDriveTypeW(wide(&path).as_ptr()) } {
                2 => VolumeKind::Removable,
                4 => VolumeKind::Network,
                // No disk, or none known.
                0 | 1 => continue,
                _ => VolumeKind::External,
            };
            out.push(MountPoint { path, name, kind, fs_type: None, device: None });
        }
        out
    }

    pub fn space(path: &Path) -> Option<(u64, u64)> {
        let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: a NUL-ended wide string and three numbers to fill.
        (unsafe { GetDiskFreeSpaceExW(wide(path).as_ptr(), &mut available, &mut total, &mut free) } != 0).then_some((total, available))
    }

    /// The volume's serial number and its file system's name.
    pub fn volume_info(path: &Path) -> Option<(u32, String)> {
        let (mut serial, mut max, mut flags) = (0u32, 0u32, 0u32);
        let mut fs = [0u16; 64];
        // SAFETY: a NUL-ended wide string, and buffers of the sizes said.
        let ok = unsafe { GetVolumeInformationW(wide(path).as_ptr(), std::ptr::null_mut(), 0, &mut serial, &mut max, &mut flags, fs.as_mut_ptr(), fs.len() as u32) };
        if ok == 0 {
            return None;
        }
        let end = fs.iter().position(|c| *c == 0).unwrap_or(fs.len());
        Some((serial, String::from_utf16_lossy(&fs[..end]).to_ascii_lowercase()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_mounts_keep_user_drives_and_leave_out_the_systems_own() {
        let text = "\
sysfs /sys sysfs rw,nosuid 0 0
proc /proc proc rw 0 0
tmpfs /run tmpfs rw 0 0
/dev/nvme0n1p2 / ext4 rw 0 0
/dev/sdb1 /media/ana/USB\\040Stick vfat rw 0 0
/dev/sdc1 /run/media/ana/Backup exfat rw 0 0
/dev/sdd1 /mnt/archive ext4 rw 0 0
server:/export /mnt/nas nfs4 rw 0 0
//nas/share /mnt/smb cifs rw 0 0
tmpfs /mnt/ram tmpfs rw 0 0
/dev/loop3 /mnt/snap squashfs ro 0 0
/dev/loop4 /media/ana/app fuse.snapfuse ro 0 0
overlay /mnt/overlay overlay rw 0 0
cgroup2 /mnt/cg cgroup2 rw 0 0
/dev/sde1 /mnt/archive ext4 rw 0 0
/dev/sdf1 /srv/data ext4 rw 0 0
";
        let found = parse_mounts(text);
        let paths: Vec<&str> = found.iter().map(|m| m.path.to_str().unwrap()).collect();
        assert_eq!(paths, vec!["/media/ana/USB Stick", "/run/media/ana/Backup", "/mnt/nas", "/mnt/smb", "/mnt/archive"]);
        let kind = |p: &str| found.iter().find(|m| m.path == Path::new(p)).unwrap().kind;
        assert_eq!(kind("/media/ana/USB Stick"), VolumeKind::Removable);
        assert_eq!(kind("/mnt/nas"), VolumeKind::Network);
        assert_eq!(kind("/mnt/smb"), VolumeKind::Network);
        assert_eq!(kind("/mnt/archive"), VolumeKind::External);
        // The last mount over a point wins.
        assert_eq!(found.iter().find(|m| m.path == Path::new("/mnt/archive")).unwrap().device.as_deref(), Some("/dev/sde1"));
        assert_eq!(found[0].name, "USB Stick");
    }

    #[test]
    fn macos_volumes_leave_out_dot_names_snapshots_and_the_startup_disks_other_name() {
        let dir = std::env::temp_dir().join(format!("pill-volumes-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        for name in ["Backup", "USB Stick", ".timemachine", ".hidden", "com.apple.TimeMachine.localsnapshots"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("/", dir.join("Macintosh HD")).unwrap();
        let found = mac_mounts(&dir);
        let names: Vec<&str> = found.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["Backup", "USB Stick"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_volumes_id_is_stable_by_its_own_uuid_and_else_by_its_path() {
        let a = volume_id("Ext SSD", Some("1234-ABCD"), Path::new("/Volumes/Ext SSD"));
        // The same drive renamed, or mounted by macOS as `Name 1`: the same id.
        assert_eq!(a, volume_id("Backup", Some("1234-abcd"), Path::new("/Volumes/Backup")));
        assert_eq!(a, volume_id("Ext SSD 1", Some("1234-ABCD"), Path::new("/Volumes/Ext SSD 1")));
        assert!(a.starts_with("vol:") && !a.contains("ext") && a.len() == "vol:".len() + 12, "{a}");
        assert_ne!(a, volume_id("Ext SSD", Some("9999"), Path::new("/Volumes/Ext SSD")));
        // No id of the system's own: by the path, its name said for reading.
        let b = volume_id("Ext SSD", None, Path::new("/Volumes/Ext SSD"));
        assert_eq!(b, volume_id("Ext SSD", None, Path::new("/Volumes/Ext SSD")));
        assert!(b.starts_with("vol:ext-ssd-"), "{b}");
        assert_ne!(a, b);
        assert!(volume_id("☃", None, Path::new("/mnt/x")).starts_with("vol:drive-"));
    }

    // Unix errno values (`EPERM` 1, `EACCES` 13) and a Mac's permissions.
    #[cfg(unix)]
    #[test]
    fn a_failed_read_says_which_permission_and_what_to_do() {
        let home = Path::new("/Users/someone");
        let denied = io::Error::from_raw_os_error(1);
        let refused = io::Error::from_raw_os_error(13);
        let interrupted = io::Error::from_raw_os_error(4);
        let gone = io::Error::from(io::ErrorKind::NotFound);
        let other = io::Error::other("bad sector");
        let on = |path: &str| spot_of(Path::new(path), home);
        assert_eq!(on("/Volumes/USB/a"), Spot::Drive);
        assert_eq!(on("/Users/someone/Desktop/x"), Spot::Protected);
        assert_eq!(on("/Users/someone/Documents"), Spot::Protected);
        assert_eq!(on("/Users/someone/code"), Spot::Other);
        let said = verdict(&denied, Spot::Drive, true, "pill-node");
        assert_eq!((said.status, said.permission_kind), (VolumeStatus::NeedsPermission, Some(PermissionKind::MacosRemovableVolumes)));
        assert!(said.hint.contains("Removable Volumes") && said.hint.contains("pill-node"), "{}", said.hint);
        let said = verdict(&refused, Spot::Protected, true, "Terminal");
        assert_eq!(said.permission_kind, Some(PermissionKind::MacosFilesAndFolders));
        assert!(said.hint.contains("Terminal"), "{}", said.hint);
        assert_eq!(verdict(&denied, Spot::Other, true, "x").permission_kind, Some(PermissionKind::MacosFullDiskAccess));
        assert_eq!(verdict(&denied, Spot::Network, true, "x").permission_kind, Some(PermissionKind::MacosFullDiskAccess));
        assert_eq!(verdict(&interrupted, Spot::Drive, true, "x").permission_kind, Some(PermissionKind::TccdInterrupted));
        assert_eq!(verdict(&denied, Spot::Drive, false, "x").permission_kind, Some(PermissionKind::OsDenied));
        assert_eq!(verdict(&gone, Spot::Drive, true, "x").status, VolumeStatus::Unmounted);
        let bad = verdict(&other, Spot::Drive, true, "x");
        assert_eq!((bad.status, bad.permission_kind), (VolumeStatus::Unreadable, None));
        // No raw error in the hint.
        assert!(!bad.hint.contains("bad sector"));
    }

    #[test]
    fn the_app_asked_about_is_the_terminal_or_the_node_itself() {
        assert_eq!(subject_of(Some("Apple_Terminal"), None), "Terminal");
        assert_eq!(subject_of(Some("iTerm.app"), Some(Path::new("/x/pill-node"))), "iTerm");
        assert_eq!(subject_of(Some("WarpTerminal"), None), "Warp");
        assert_eq!(subject_of(Some("ghostty"), None), "Ghostty");
        assert_eq!(subject_of(Some("WezTerm"), None), "WezTerm");
        assert_eq!(subject_of(None, Some(Path::new("/opt/pill/bin/pill-node"))), "pill-node");
        assert_eq!(subject_of(Some("something-else"), None), "pill-node");
        assert_eq!(subject_of(Some("tmux"), Some(Path::new("/x/pill-node"))), "pill-node", "tmux is no app to grant");
    }

    #[test]
    fn a_node_in_an_app_is_asked_about_by_the_apps_name() {
        let root = std::env::temp_dir().join(format!("pill-files-subject-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // The plist PillNode.app ships with, and Pill.app's name.
        let shipped = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/macos-node/Info.plist")).unwrap();
        let desktop = "<dict><key>CFBundleName</key><string>Pill</string></dict>";
        for (app, plist, name) in [("PillNode.app", shipped.as_str(), "Pill Node"), ("Pill.app", desktop, "Pill")] {
            let contents = root.join(app).join("Contents");
            std::fs::create_dir_all(contents.join("MacOS")).unwrap();
            std::fs::write(contents.join("Info.plist"), plist).unwrap();
            let exe = contents.join("MacOS/pill-node");
            std::fs::write(&exe, "").unwrap();
            assert_eq!(subject_of(None, Some(&exe)), name);
            assert_eq!(subject_of(Some("tmux"), Some(&exe)), name, "tmux is no app to grant");
            assert_eq!(subject_of(Some("Apple_Terminal"), Some(&exe)), name, "an app opened from a terminal is still the one asked about");
            let denied = io::Error::from_raw_os_error(1);
            let hint = verdict(&denied, Spot::Drive, true, &subject_of(None, Some(&exe))).hint;
            assert!(hint.contains(&format!("Files and Folders → {name} → Removable Volumes")), "{hint}");
            #[cfg(unix)]
            {
                let link = root.join(format!("{app}-link"));
                std::os::unix::fs::symlink(&exe, &link).unwrap();
                assert_eq!(subject_started_as(None, Some(link)), name, "a link to the program is resolved");
            }
        }
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(subject_started_as(None, Some(PathBuf::from("/no/such/bin/pill-node"))), "pill-node", "a program in no app is named itself");
        assert_eq!(subject_started_as(Some("Apple_Terminal"), Some(PathBuf::from("/no/such/bin/pill-node"))), "Terminal", "or by the terminal it was started from");
    }

    #[test]
    fn a_drive_gone_is_known_by_where_it_was_mounted() {
        assert_eq!(gone_drive_root(Path::new("/Volumes/pill-no-such-drive-xyz/a/b")), Path::new("/Volumes").is_dir().then(|| PathBuf::from("/Volumes/pill-no-such-drive-xyz")));
        assert_eq!(gone_drive_root(Path::new("/mnt/pill-no-such-drive-xyz/a")), Path::new("/mnt").is_dir().then(|| PathBuf::from("/mnt/pill-no-such-drive-xyz")));
        assert_eq!(gone_drive_root(Path::new("/srv/data/a")), None);
        assert_eq!(gone_drive_root(&std::env::temp_dir()), None);
    }

    #[test]
    fn volumes_are_kept_and_their_rev_goes_up_only_on_a_change() {
        let kept = Volumes::new();
        let start = kept.listed().rev;
        // Seeded from the time: a node that restarts never goes back.
        assert!(start > 1_700_000_000_000, "{start}");
        let one = |status: VolumeStatus| vec![Volume { id: "vol:a-1".into(), path: "/Volumes/A".into(), status, ..Volume::default() }];
        let key = vec![PathBuf::from("/Volumes/A")];
        assert_eq!(kept.keep(key.clone(), one(VolumeStatus::Ready)).rev, start + 1);
        // The same again: the same rev.
        assert_eq!(kept.keep(key.clone(), one(VolumeStatus::Ready)).rev, start + 1);
        // A status changed: a new rev.
        assert_eq!(kept.keep(key.clone(), one(VolumeStatus::NeedsPermission)).rev, start + 2);
        // The mounts changed: a new rev.
        let more = vec![PathBuf::from("/Volumes/A"), PathBuf::from("/Volumes/B")];
        assert_eq!(kept.keep(more, one(VolumeStatus::NeedsPermission)).rev, start + 3);
        assert_eq!(kept.listed().rev, start + 3);
        assert_eq!(kept.seen_id(Path::new("/Volumes/A")).as_deref(), Some("vol:a-1"));
    }

    /// A look whose path still has one going is never started again: a
    /// drive that never answers holds one thread, however often it is asked.
    #[test]
    fn a_drive_that_never_answers_holds_one_look_at_most() {
        let inflight = Arc::new(Inflight::default());
        let (release, wait) = mpsc::channel::<()>();
        let held = Arc::new(Mutex::new(wait));
        let stuck = Path::new("/never/answers");
        let first = {
            let held = held.clone();
            inflight.start(stuck, move || {
                let _ = held.lock().unwrap().recv();
            })
        };
        assert!(first.is_some());
        for _ in 0..20 {
            assert!(inflight.start(stuck, || ()).is_none(), "no second look while the first goes");
        }
        assert!(matches!(answer(inflight.start(stuck, || ()), Instant::now()), Answer::Stuck));
        assert_eq!(inflight.going(), 1);
        // Another path is looked at as ever.
        assert!(matches!(answer(inflight.start(Path::new("/answers"), || 7), Instant::now() + Duration::from_secs(5)), Answer::Done(7)));
        release.send(()).unwrap();
        first.unwrap().recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(inflight.going(), 0);
        assert!(inflight.start(stuck, || ()).is_some(), "looked at again once it answered");
    }

    /// Why a read failed is told from the system's own failure alone; a
    /// refusal of Pill's own is told nothing more.
    // Unix errno values (`EPERM` 1, `EACCES` 13) and a Mac's permissions.
    #[cfg(unix)]
    #[test]
    fn a_failed_read_is_told_from_its_own_failure_and_a_refusal_not_at_all() {
        let kept = Volumes::new();
        kept.keep(vec![PathBuf::from("/Volumes/USB")], vec![Volume { id: "vol:usb-1".into(), name: "USB".into(), path: "/Volumes/USB".into(), kind: VolumeKind::Removable, ..Volume::default() }]);
        // Pill's own refusal: no failure the system gave, nothing said.
        assert_eq!(kept.classify("/Volumes/USB/.ssh/id", None), ReadFailure::default());
        // Denied on a drive.
        let denied = kept.classify("/Volumes/USB/a", Some(crate::OsFailure { kind: io::ErrorKind::PermissionDenied, raw: Some(1) }));
        assert_eq!(denied.status, Some(VolumeStatus::NeedsPermission));
        assert_eq!(denied.volume_id.as_deref(), Some("vol:usb-1"));
        assert!(denied.permission_subject.is_some() && denied.hint.is_some());
        // Missing on a drive that is still there: simply not there.
        assert_eq!(kept.classify("/Volumes/USB/nope", Some(crate::OsFailure { kind: io::ErrorKind::NotFound, raw: Some(2) })), ReadFailure::default());
        // The drive gone since: unmounted, on that drive's id.
        kept.keep(Vec::new(), Vec::new());
        let gone = kept.classify("/Volumes/USB/nope", Some(crate::OsFailure { kind: io::ErrorKind::NotFound, raw: Some(2) }));
        assert_eq!((gone.status, gone.volume_id.as_deref()), (Some(VolumeStatus::Unmounted), Some("vol:usb-1")));
        // Any other failure: unreadable, its own words left to `error`.
        let bad = kept.classify("/srv/a", Some(crate::OsFailure { kind: io::ErrorKind::Other, raw: Some(5) }));
        assert_eq!(bad.status, Some(VolumeStatus::Unreadable));
        assert_eq!(kept.classify("relative/path", Some(crate::OsFailure { kind: io::ErrorKind::PermissionDenied, raw: None })), ReadFailure::default());
    }

    /// Raw numbers are errno on Unix alone.
    #[test]
    fn a_raw_number_is_read_as_errno_on_unix_alone() {
        let said = verdict_of(io::ErrorKind::Other, Some(1), Spot::Other, false, "x");
        if cfg!(unix) {
            assert_eq!(said.permission_kind, Some(PermissionKind::OsDenied));
        } else {
            assert_eq!(said.status, VolumeStatus::Unreadable, "ERROR_INVALID_FUNCTION is no denial");
        }
    }

    /// On this machine: Home and the startup disk are always there, once
    /// each, and no look waits past its time.
    #[test]
    fn this_machine_has_a_home_and_one_startup_disk() {
        let began = Instant::now();
        let inflight = Arc::new(Inflight::default());
        let found = discover(&inflight, &[]);
        assert!(began.elapsed() < PROBE_WAIT + Duration::from_secs(1), "{:?}", began.elapsed());
        assert_eq!(found.iter().filter(|v| v.kind == VolumeKind::Home).count(), 1, "{found:?}");
        assert_eq!(found.iter().filter(|v| v.kind == VolumeKind::Internal).count(), 1, "{found:?}");
        assert_eq!(found[0].id, HOME_ID);
        assert!(found.iter().any(|v| v.id == SYSTEM_ID));
    }

    /// Several looks at once (the app's first listing, the index's, a
    /// retry while a look goes): one look goes, the others take what it
    /// found, and Home or the startup disk is never said to be unreadable.
    #[test]
    fn looks_at_once_never_say_a_volume_that_reads_is_unreadable() {
        let volumes = Arc::new(Volumes::new());
        let looks: Vec<std::thread::JoinHandle<Listed>> = (0..4)
            .map(|n| {
                let volumes = volumes.clone();
                std::thread::spawn(move || volumes.list(n % 2 == 0))
            })
            .collect();
        let listed: Vec<Listed> = looks.into_iter().map(|look| look.join().unwrap()).collect();
        for list in &listed {
            assert!(list.volumes.iter().any(|v| v.kind == VolumeKind::Home), "{list:?}");
            for volume in list.volumes.iter().filter(|v| matches!(v.kind, VolumeKind::Home | VolumeKind::Internal)) {
                assert_ne!(volume.status, VolumeStatus::Unreadable, "{volume:?}");
            }
        }
        // A drive whose look from before still goes: said as it was.
        let inflight = Arc::new(Inflight::default());
        let (release, wait) = mpsc::channel::<()>();
        let home = home();
        let blocker = inflight.start(&home, move || {
            let _ = wait.recv();
        });
        assert!(blocker.is_some());
        let was = Volume { id: HOME_ID.into(), name: "Home".into(), path: home.to_string_lossy().into_owned(), kind: VolumeKind::Home, status: VolumeStatus::Ready, ..Volume::default() };
        let found = discover(&inflight, std::slice::from_ref(&was));
        let said = found.iter().find(|v| v.kind == VolumeKind::Home).expect("home");
        assert_eq!(said, &was);
        release.send(()).unwrap();
    }
}
