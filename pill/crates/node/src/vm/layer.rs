//! The harnesses an isolated thread runs that its guest image does not carry:
//! their own makers' Linux builds for the guest's processor (the machine's own:
//! x86_64, or aarch64 on Apple silicon too), which this node fetches itself
//! at the builds `pill/packaging/harness-pins.json` pins (`guest`), and shares
//! with every VM, read only, at [`GUEST_ROOT`].
//!
//! `<node data>/vm/harness/<program>-<version>-<digest>/` holds one build and
//! nothing else, in the folders its maker gives it (`bin/claude`). It gets that
//! name only once it is whole: the archive is checked against its pinned
//! SHA-256 before a byte of it is unpacked, and what is kept of it against the
//! pinned digest of all its files ([`tree_sum`]). That second digest is the
//! node's own, so what is on the disk is checked against the node again as it
//! starts, never against a note beside it. A build that does not match is
//! removed, and is no harness a thread may be given ([`Layers::ready`]).
//!
//! Nothing here is ever run on the machine, and no guest can write it: the
//! VM's helper holds the share to reading, and no file of a build may be written
//! by its owner either (`0555`), which holds a file server that was talked into
//! trying (`linux`). A build is only ever replaced or removed whole.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use sha2::{Digest, Sha256};

use crate::harness_install::{GuestArchive, GuestArchiveKind, GuestPin, guest_pins};

/// Where the guest sees them.
pub const GUEST_ROOT: &str = "/opt/pill/harness";
/// The share's tag.
pub const TAG: &str = "harness";

/// Where a VM sees them a second time: the one folder Muse Code reads a
/// machine's policy in ([`POLICY_FILE`]). The same share, not one of its own:
/// each is a device, and libkrun has room on x86_64 for no more than a VM has
/// already (11 with its disks, network and the rest: `IRQ_MAX`), past which it
/// does not boot.
pub const POLICY_GUEST_ROOT: &str = "/etc/muse";
const POLICY_FILE: &str = "enterprise-policy.json";
/// [`POLICY_FILE`] as a harness in the guest finds it.
pub const POLICY_AT: &str = "/etc/muse/enterprise-policy.json";
/// By this one Muse Code runs no hook, a trusted folder's `.muse/hooks.json`
/// among them (`super::guest` trusts a folder only where it is there).
pub const POLICY: &str = r#"{"schema_version":1,"extensions":{"hooks":{"fallback_enabled":false}}}"#;

/// The most one build may unpack to.
const UNPACKED_CAP: u64 = 2 << 30;

const USER_AGENT: &str = concat!("pill-node/", env!("PILL_STAMPED_VERSION"));

/// The folder shared with every VM.
pub fn root(data: &Path) -> PathBuf {
    data.join("vm").join("harness")
}

/// Where a build is put together: beside the shared folder, never in it.
fn staging(data: &Path) -> PathBuf {
    data.join("vm").join("harness-part")
}

/// A build's folder in the shared one.
fn folder_name(pin: &GuestPin) -> String {
    format!("{}-{}-{}", pin.program, pin.version, pin.tree_sha256.get(..12).unwrap_or(&pin.tree_sha256))
}

/// The folder a build's program is in, as the guest sees it.
fn guest_bin(pin: &GuestPin) -> String {
    format!("{GUEST_ROOT}/{}/bin", folder_name(pin))
}

/// The builds pinned for this machine's guests, which are of its own processor
/// ([`super::image::this_arch`]): of the harnesses a launcher is made for here.
pub fn pinned() -> &'static [GuestPin] {
    static PINNED: std::sync::OnceLock<Vec<GuestPin>> = std::sync::OnceLock::new();
    PINNED.get_or_init(|| guest_pins().iter().filter(|pin| super::exec::is_launched(&pin.program)).cloned().collect())
}

/// What a build's files are while they are the same files: the digest of each
/// one's name, size and time. Never the list itself: a node keeps this for as
/// long as it runs, and the builds are tens of thousands of files.
type Seen = [u8; 32];

/// The builds found whole since this node started.
#[derive(Default)]
pub struct Layers {
    ready: Mutex<HashMap<String, Seen>>,
}

impl Layers {
    /// Looks at which of `pins` are there and whole. One not looked at yet, or
    /// changed since, is read through (seconds, once a node's run); one that
    /// is not as pinned is removed, to be fetched again. Blocks: from async
    /// code, on a thread for it.
    ///
    /// How many were lost: there once and not now, or there and not whole.
    /// What took them (a virus scanner) may take the next ones too.
    pub fn check(&self, data: &Path, pins: &[GuestPin]) -> usize {
        let root = match own_root(data) {
            Ok(root) => root,
            Err(why) => {
                tracing::warn!(why, "the harnesses fetched for isolated threads are not used");
                None
            }
        };
        let Some(root) = root else {
            let mut ready = self.ready.lock().unwrap_or_else(PoisonError::into_inner);
            return pins.iter().filter(|pin| ready.remove(&folder_name(pin)).is_some()).count();
        };
        // Side by side: a node's start waits for it.
        std::thread::scope(|scope| {
            let root = &root;
            let each: Vec<_> = pins.iter().map(|pin| scope.spawn(move || self.check_one(root, pin))).collect();
            each.into_iter().map(|one| usize::from(one.join().unwrap_or(true))).sum()
        })
    }

    /// Looks at one build; whether it was lost.
    fn check_one(&self, root: &Path, pin: &GuestPin) -> bool {
        let name = folder_name(pin);
        let folder = root.join(&name);
        let now = seen(&folder).ok();
        let was = {
            let mut ready = self.ready.lock().unwrap_or_else(PoisonError::into_inner);
            if now.is_some() && ready.get(&name) == now.as_ref() {
                return false;
            }
            ready.remove(&name).is_some()
        };
        if std::fs::symlink_metadata(&folder).is_err() {
            return was;
        }
        let since = std::time::Instant::now();
        match now.ok_or_else(|| "it could not be read".to_owned()).and_then(|now| whole(&folder, pin).map(|()| now)) {
            Ok(now) => {
                tracing::info!(harness = pin.harness, version = pin.version, ms = since.elapsed().as_millis() as u64, "a harness for isolated threads is as pinned");
                self.ready.lock().unwrap_or_else(PoisonError::into_inner).insert(name, now);
                false
            }
            Err(why) => {
                tracing::warn!(folder = %folder.display(), why, "a harness for isolated threads is not as it was fetched: removed");
                let _ = remove(&folder);
                true
            }
        }
    }

    /// Those of `pins` last found whole.
    pub fn ready<'a>(&self, pins: &'a [GuestPin]) -> Vec<&'a GuestPin> {
        let ready = self.ready.lock().unwrap_or_else(PoisonError::into_inner);
        pins.iter().filter(|pin| ready.contains_key(&folder_name(pin))).collect()
    }

    /// The folder of the build of `program`, where it was found whole: on this
    /// machine and, on a second line, in the guest.
    pub fn both_places(&self, data: &Path, pins: &[GuestPin], program: &str) -> Option<String> {
        let name = folder_name(self.ready(pins).into_iter().find(|pin| pin.program == program)?);
        Some(format!("{}\n{GUEST_ROOT}/{name}", root(data).join(&name).display()))
    }

    /// Where the guest finds the programs of `pins` found whole, as a `PATH`
    /// lists them. None: none is.
    pub fn guest_path(&self, pins: &[GuestPin]) -> Option<String> {
        let dirs: Vec<String> = self.ready(pins).into_iter().map(guest_bin).collect();
        (!dirs.is_empty()).then(|| dirs.join(":"))
    }
}

/// The shared folder, made if it is not there. None when it is a link or no
/// folder: never followed out to the machine.
pub fn shared(data: &Path) -> Option<PathBuf> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    let root = root(data);
    if std::fs::symlink_metadata(&root).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound) {
        // Owner only as it is made, and not again after: a VM's helper is let
        // read it for as long as the VM runs.
        OsStorage.create_dir_all_private(&root).ok()?;
    }
    match own_root(data) {
        // Opened to the guest each time: an earlier node made it this user's
        // alone, and whoever the guest's user is could not enter it.
        Ok(at) => at.inspect(|at| {
            if let Err(err) = guest_mode::set_folder(at) {
                tracing::warn!("the harnesses fetched for isolated threads could not be opened to a VM's guest: {err}");
            }
        }),
        Err(why) => {
            tracing::warn!(why, "the harnesses fetched for isolated threads are not shared into a VM");
            None
        }
    }
}

/// The harnesses as every VM is given them, read only, and where the guest sees
/// them: at [`GUEST_ROOT`], and at [`POLICY_GUEST_ROOT`] with Muse Code's policy
/// among them. None where there is no folder of them to share.
pub fn share(data: &Path) -> Option<(super::driver::Share, Vec<&'static str>)> {
    let path = shared(data)?;
    let mut places = vec![GUEST_ROOT];
    match put_policy(data, &path) {
        Ok(()) => places.push(POLICY_GUEST_ROOT),
        Err(why) => tracing::warn!(why, "Muse Code's policy is not shared into a VM: it trusts no folder there"),
    }
    Some((super::driver::Share { tag: TAG.into(), path, read_only: true }, places))
}

/// Has [`POLICY`] alone in its file in the shared folder `root`, whatever was
/// there: a guest cannot write it, and nothing but this does.
fn put_policy(data: &Path, root: &Path) -> Result<(), String> {
    use std::io::Write;
    let file = root.join(POLICY_FILE);
    let mut held = String::new();
    let read = open_plain(&file, std::fs::OpenOptions::new().read(true)).and_then(|file| file.take(4096).read_to_string(&mut held));
    if read.is_err() || held != POLICY {
        // Whole or not at all, and in place of a link, never through it.
        let part = data.join("vm").join(format!("{POLICY_FILE}-{}", uuid::Uuid::new_v4().simple()));
        let put = std::fs::OpenOptions::new().write(true).create_new(true).open(&part).and_then(|mut made| made.write_all(POLICY.as_bytes())).and_then(|()| std::fs::rename(&part, &file));
        if let Err(err) = put {
            let _ = std::fs::remove_file(&part);
            return Err(err.to_string());
        }
    }
    guest_mode::set(&file).map_err(|err| err.to_string())
}

/// The shared folder where it really is; none when it is not there. An error
/// when it, or a folder of pill's own above it, is a link: nothing behind one
/// is read as pill's, shared or removed.
fn own_root(data: &Path) -> Result<Option<PathBuf>, String> {
    let root = root(data);
    match std::fs::symlink_metadata(&root) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(meta) if meta.is_dir() => {}
        _ => return Err(format!("{} is not a folder", root.display())),
    }
    let at = super::paths::resolved(&root);
    let wanted = super::paths::resolved(data).join("vm").join("harness");
    if super::told(&at) == super::told(&wanted) { Ok(Some(at)) } else { Err(format!("{} leads elsewhere", root.display())) }
}

/// Removes what is no build of `pins`: older ones, and what a fetch that was
/// cut short left. As a node starts, when no VM of its runs yet.
pub fn sweep(data: &Path, pins: &[GuestPin]) {
    // Where the shared folder is pill's own, so is the folder both are in.
    let Ok(Some(root)) = own_root(data) else { return };
    let _ = remove(&staging(data));
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        if entry.file_name() != POLICY_FILE && !pins.iter().any(|pin| entry.file_name() == folder_name(pin).as_str()) {
            let _ = remove(&entry.path());
        }
    }
}

/// Fetches `pin`'s build and puts it in place whole, or leaves nothing.
pub async fn fetch(data: &Path, pin: &GuestPin) -> Result<(), String> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    let Some(root) = shared(data) else { return Err("the folder it goes in is not there".into()) };
    let part = staging(data);
    let work = part.join(uuid::Uuid::new_v4().simple().to_string());
    let made = {
        let work = work.clone();
        blocking(move || OsStorage.create_dir_all_private(&work).map_err(|err| format!("{}: {err}", work.display()))).await
    };
    let fetched = async {
        made?;
        let archives = download(&work, &pin.archives).await?;
        let (work, pin) = (work.clone(), pin.clone());
        blocking(move || {
            let unpacked = work.join("build");
            std::fs::create_dir(&unpacked).map_err(|err| err.to_string())?;
            let mut left = UNPACKED_CAP;
            for (archive, of) in archives.iter().zip(&pin.archives) {
                unpack(archive, &unpacked, of, &mut left).map_err(|why| format!("{}: {why}", of.url))?;
                // Two copies of a large build at once are one too many.
                let _ = std::fs::remove_file(archive);
            }
            for (place, body) in &pin.write {
                put(&unpacked, place, &mut body.as_bytes(), &mut left)?;
            }
            whole(&unpacked, &pin)?;
            swap_in(&unpacked, &root.join(folder_name(&pin)), &work.join("old"))
        })
        .await
    }
    .await;
    let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(work)).await;
    fetched
}

/// Puts `new` at `folder`; what was there goes to `old`, and back if that fails.
fn swap_in(new: &Path, folder: &Path, old: &Path) -> Result<(), String> {
    let said = |err: std::io::Error| format!("{}: {err}", folder.display());
    let had = match std::fs::rename(folder, old) {
        Ok(()) => true,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => return Err(said(err)),
    };
    std::fs::rename(new, folder).map_err(|err| {
        if had && let Err(back) = std::fs::rename(old, folder) {
            tracing::warn!(folder = %folder.display(), error = %back, "the harness that was there could not be put back");
        }
        said(err)
    })
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|err| err.to_string())?
}

/// Removes a build's folder, or whatever has its name; nothing there is fine.
fn remove(path: &Path) -> std::io::Result<()> {
    let gone = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        // A link to a folder is removed as one on Windows, never followed.
        Ok(_) => std::fs::remove_file(path).or_else(|_| std::fs::remove_dir(path)),
        Err(err) => Err(err),
    };
    gone.or_else(|err| if err.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(err) })
}

/// Downloads at once of a build that is many small archives.
const DOWNLOADS_AT_ONCE: usize = 8;

/// Fetches each of `archives` into `work`, checked against its own SHA-256;
/// where each is, in their order. One that fails ends them all.
async fn download(work: &Path, archives: &[GuestArchive]) -> Result<Vec<PathBuf>, String> {
    use futures::{StreamExt, TryStreamExt};
    let mut each = Vec::with_capacity(archives.len());
    for (n, archive) in archives.iter().enumerate() {
        let at = work.join(format!("archive-{n}"));
        each.push(async move {
            crate::harness_install::download_verified(&archive.url, &archive.sha256, &at, user_agent(&archive.url)).await.map_err(|err| format!("{err:#}"))?;
            Ok::<_, String>(at)
        });
    }
    futures::stream::iter(each).buffered(DOWNLOADS_AT_ONCE).try_collect().await
}

/// What a maker's server is told is asking: Muse Code's gives its builds to its
/// own launcher alone.
fn user_agent(url: &str) -> &'static str {
    if url.starts_with("https://lookaside.facebook.com/") { crate::harness_install::MUSE_USER_AGENT } else { USER_AGENT }
}

/// Unpacks what `of` takes of `archive` into the folder `to`. Files alone: a
/// link among what is taken is refused, and no file is written over another
/// archive's. (One that is in an archive twice is the last, as `tar` has it.)
/// `left`: what the build may still unpack to.
fn unpack(archive: &Path, to: &Path, of: &GuestArchive, left: &mut u64) -> Result<(), String> {
    let file = std::io::BufReader::new(std::fs::File::open(archive).map_err(|err| err.to_string())?);
    match of.kind {
        GuestArchiveKind::File => {
            let place = of.place("").ok_or("it goes nowhere")?;
            put(to, &place, &mut { file }, left)
        }
        GuestArchiveKind::Tgz => {
            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
            let mut own = std::collections::HashSet::new();
            for entry in tar.entries().map_err(|err| err.to_string())? {
                let mut entry = entry.map_err(|err| err.to_string())?;
                let name = String::from_utf8(entry.path_bytes().into_owned()).map_err(|_| "the archive has a name that is no text".to_owned())?;
                let Some(place) = of.place(&without_dots(&name)) else { continue };
                if entry.header().entry_type().is_dir() {
                    continue;
                }
                if !entry.header().entry_type().is_file() {
                    return Err(format!("{name} in the archive is no file"));
                }
                if !own.insert(place.clone()) {
                    std::fs::remove_file(place.split('/').fold(to.to_path_buf(), |at, part| at.join(part))).map_err(|err| format!("{place}: {err}"))?;
                }
                put(to, &place, &mut entry, left)?;
            }
            Ok(())
        }
        GuestArchiveKind::Zip => {
            let mut zip = zip::ZipArchive::new(file).map_err(|err| err.to_string())?;
            for at in 0..zip.len() {
                let mut entry = zip.by_index(at).map_err(|err| err.to_string())?;
                let name = entry.name().to_owned();
                let Some(place) = of.place(&without_dots(&name)) else { continue };
                if crate::node_runtime::zip_entry_is_dir(&entry).map_err(|what| format!("{name} in the archive is no file: {what}"))? {
                    continue;
                }
                put(to, &place, &mut entry, left)?;
            }
            Ok(())
        }
    }
}

/// `name` without the `.` some packers write in one (`package/./dist/a.js`),
/// which leads nowhere else. (One with a `..` is no plain name: [`put`].)
fn without_dots(name: &str) -> String {
    name.split('/').filter(|part| *part != ".").collect::<Vec<_>>().join("/")
}

/// Writes `from` as the new file `place` below `to`, by its plain name.
fn put(to: &Path, place: &str, from: &mut dyn Read, left: &mut u64) -> Result<(), String> {
    let plain = !place.is_empty() && place.split('/').all(|part| !matches!(part, "" | "." | "..") && !part.contains(['\\', ':']));
    if !plain {
        return Err(format!("{place} in the archive has no plain name"));
    }
    let at = place.split('/').fold(to.to_path_buf(), |at, part| at.join(part));
    std::fs::create_dir_all(at.parent().unwrap_or(to)).map_err(|err| err.to_string())?;
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&at).map_err(|err| format!("{place}: {err}"))?;
    let wrote = std::io::copy(&mut from.take(*left + 1), &mut out).map_err(|err| format!("{place}: {err}"))?;
    *left = left.checked_sub(wrote).ok_or("the archive unpacks to more than a harness may")?;
    out.sync_all().map_err(|err| format!("{place}: {err}"))
}

/// Whether the build in `folder` is `pin`'s, whole and no more, and the guest
/// may run it; made runnable there, and nobody's to write, if only that is missing.
fn whole(folder: &Path, pin: &GuestPin) -> Result<(), String> {
    let got = tree_sum(folder).map_err(|err| err.to_string())?;
    if got != pin.tree_sha256 {
        return Err(format!("its files' SHA-256 {got} is not the pinned {}", pin.tree_sha256));
    }
    let files = files(folder).map_err(|err| err.to_string())?;
    // The folders on the way to each: made here, as this process's mask had it.
    let mut entered = std::collections::BTreeSet::from([folder.to_path_buf()]);
    entered.extend(files.iter().flat_map(|(_, path, _)| path.ancestors().skip(1).take_while(|at| *at != folder).map(Path::to_path_buf)));
    for at in &entered {
        guest_mode::set_folder(at).map_err(|err| format!("{} could not be opened to the guest: {err}", at.display()))?;
    }
    let (mut writable, mut why) = (0, None);
    for (name, path, _) in files {
        if guest_mode::is_set(&path) {
            continue;
        }
        let set = guest_mode::set(&path);
        if !guest_mode::runs(&path) {
            return Err(match set {
                Err(err) => format!("{name} could not be marked as a program for the guest: {err}"),
                Ok(()) => format!("{name} is no program to the guest: this disk does not keep that"),
            });
        }
        if !guest_mode::is_set(&path) {
            writable += 1;
            why = set.err().or(why);
        }
    }
    if writable > 0 {
        tracing::warn!(folder = %folder.display(), writable, error = ?why, "files of a harness for isolated threads stay writable on this disk: only the VM's file server holds them to reading");
    }
    if folder.join("bin").join(&pin.program).is_file() { Ok(()) } else { Err(format!("it holds no bin/{}", pin.program)) }
}

/// Every file below `folder`, by its name there (`bin/claude`), in the order
/// of the names' bytes. A link, wherever it leads, is an error.
fn files(folder: &Path) -> std::io::Result<Vec<(String, PathBuf, std::fs::Metadata)>> {
    fn walk(dir: &Path, below: &str, out: &mut Vec<(String, PathBuf, std::fs::Metadata)>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| std::io::Error::other("a name that is no text"))?;
            let (name, meta) = (format!("{below}{name}"), std::fs::symlink_metadata(entry.path())?);
            if meta.is_dir() {
                walk(&entry.path(), &format!("{name}/"), out)?;
            } else if meta.is_file() {
                out.push((name, entry.path(), meta));
            } else {
                return Err(std::io::Error::other(format!("{name} is neither a file nor a folder")));
            }
        }
        Ok(())
    }
    if !std::fs::symlink_metadata(folder)?.is_dir() {
        return Err(std::io::Error::other("it is no folder"));
    }
    let mut out = Vec::new();
    walk(folder, "", &mut out)?;
    out.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    Ok(out)
}

fn seen(folder: &Path) -> std::io::Result<Seen> {
    let mut all = Sha256::new();
    for (name, _, meta) in files(folder)? {
        let time = meta.modified().ok().map(|at| at.duration_since(std::time::UNIX_EPOCH).map_or_else(|before| (true, before.duration()), |since| (false, since)));
        // Its name's length first, and each part told apart: no two lists are
        // the same bytes.
        all.update((name.len() as u64).to_le_bytes());
        all.update(name.as_bytes());
        all.update(meta.len().to_le_bytes());
        let (told, apart) = time.map_or((0u8, std::time::Duration::ZERO), |(before, apart)| (1 + u8::from(before), apart));
        all.update([told]);
        all.update(apart.as_secs().to_le_bytes());
        all.update(apart.subsec_nanos().to_le_bytes());
    }
    Ok(all.finalize().into())
}

/// Opens the plain file at `path` as `options` say, never what a link put there
/// meanwhile leads to.
fn open_plain(path: &Path, options: &mut std::fs::OpenOptions) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(options, libc::O_NOFOLLOW);
    // FILE_FLAG_OPEN_REPARSE_POINT: a link itself is opened, and told by that.
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(options, 0x0020_0000);
    let file = options.open(path)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(std::io::Error::other("it is no plain file"));
    }
    Ok(file)
}

/// Files of a build summed at once: one may have some large ones, or thousands.
const SUMMED_MOST: usize = 8;

/// What `made` makes of each of `all`, in their order, at most `most` of them at
/// once. None for one it did not end with.
fn of_each<T: Sync, R: Send + Sync>(all: &[T], most: usize, made: impl Fn(&T) -> R + Sync) -> Vec<Option<R>> {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let each: Vec<OnceLock<R>> = all.iter().map(|_| OnceLock::new()).collect();
    let work = || {
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some((one, place)) = all.get(at).zip(each.get(at)) else { return };
            let _ = place.set(made(one));
        }
    };
    std::thread::scope(|scope| {
        // This thread is one of them, and does it all where no other can be made.
        let others: Vec<_> = (1..most.min(all.len())).map_while(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok()).collect();
        work();
        for other in others {
            let _ = other.join();
        }
    });
    each.into_iter().map(OnceLock::into_inner).collect()
}

/// The digest of a folder's files: the SHA-256 of the lines `sha256sum` prints
/// of them all (`<sha256>  <name>`), in the order of the names' bytes:
/// `LC_ALL=C; find . -type f -printf '%P\n' | sort | xargs sha256sum | sha256sum`.
fn tree_sum(folder: &Path) -> std::io::Result<String> {
    let files = files(folder)?;
    let most = std::thread::available_parallelism().map_or(4, std::num::NonZero::get).min(SUMMED_MOST);
    let sums = of_each(&files, most, |(_, path, _)| super::image::sha256_of_file(&mut open_plain(path, std::fs::OpenOptions::new().read(true))?));
    let mut all = Sha256::new();
    for ((name, ..), sum) in files.iter().zip(sums) {
        let sum = sum.unwrap_or_else(|| Err(std::io::Error::other("it could not be summed")))?;
        all.update(format!("{sum}  {name}\n"));
    }
    Ok(all.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// A file's mode, as the guest is told it: whether it runs there.
#[cfg(unix)]
mod guest_mode {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    fn open(path: &Path) -> std::io::Result<std::fs::File> {
        super::open_plain(path, std::fs::OpenOptions::new().read(true))
    }

    pub fn runs(path: &Path) -> bool {
        open(path).and_then(|file| file.metadata()).is_ok_and(|meta| meta.permissions().mode() & 0o555 == 0o555)
    }

    /// Everyone's to read and run, and nobody's to write, their owner included.
    const MODE: u32 = 0o555;

    /// Whether it is just as [`set`] leaves it. An earlier node's is `0755`.
    pub fn is_set(path: &Path) -> bool {
        open(path).and_then(|file| file.metadata()).is_ok_and(|meta| meta.permissions().mode() & 0o7777 == MODE)
    }

    pub fn set(path: &Path) -> std::io::Result<()> {
        open(path)?.set_permissions(std::fs::Permissions::from_mode(MODE))
    }

    /// Lets the guest's user into the folder at `path`, whoever that is there:
    /// the owner of the thread's folder, or `pill` where that is root. What is
    /// in it is its maker's public build, and pill's own folder around it is
    /// this user's alone.
    pub fn set_folder(path: &Path) -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW | libc::O_DIRECTORY);
        let folder = options.read(true).open(path)?;
        if folder.metadata()?.permissions().mode() & 0o555 == 0o555 {
            return Ok(());
        }
        folder.set_permissions(std::fs::Permissions::from_mode(0o755))
    }
}

/// Windows keeps no such thing of a file, and libkrun tells the guest that one
/// is `0644`, which it does not run, unless the file says otherwise where WSL
/// has it said: the extended attribute `$LXMOD`, a Linux `st_mode` in four
/// bytes.
#[cfg(windows)]
mod guest_mode {
    use std::ffi::c_void;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    const NAME: &[u8; 6] = b"$LXMOD";
    /// A plain file, `0755`.
    const MODE: u32 = 0o100_755;
    const FILE_READ_EA: u32 = 0x8;
    const FILE_WRITE_EA: u32 = 0x10;
    /// What `open_plain` asks what it opened by.
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const SYNCHRONIZE: u32 = 0x10_0000;

    #[repr(C)]
    struct IoStatusBlock {
        status: *mut c_void,
        information: usize,
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSetEaFile(file: *mut c_void, status: *mut IoStatusBlock, buffer: *const c_void, length: u32) -> i32;
        fn NtQueryEaFile(file: *mut c_void, status: *mut IoStatusBlock, buffer: *mut c_void, length: u32, single: u8, list: *const c_void, list_length: u32, index: *const u32, restart: u8) -> i32;
        fn RtlNtStatusToDosError(status: i32) -> u32;
    }

    /// What both calls take a list of, in memory aligned to four bytes:
    /// `FILE_FULL_EA_INFORMATION` with this one name and value (its last).
    #[repr(C, align(4))]
    struct Entry {
        next: u32,
        flags: u8,
        name_length: u8,
        value_length: u16,
        /// The name, its NUL, the value.
        rest: [u8; 6 + 1 + 4],
    }

    /// `FILE_GET_EA_INFORMATION`, this one name.
    #[repr(C, align(4))]
    struct Asked {
        next: u32,
        name_length: u8,
        name: [u8; 6 + 1],
    }

    fn done(status: i32) -> std::io::Result<()> {
        if status >= 0 {
            return Ok(());
        }
        // SAFETY: takes a number and gives one.
        Err(std::io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32))
    }

    fn status_block() -> IoStatusBlock {
        IoStatusBlock { status: std::ptr::null_mut(), information: 0 }
    }

    pub fn set(path: &Path) -> std::io::Result<()> {
        // `SYNCHRONIZE`: the handle is a synchronous one, so the call has
        // ended when it returns.
        let file = super::open_plain(path, std::fs::OpenOptions::new().access_mode(FILE_WRITE_EA | FILE_READ_ATTRIBUTES | SYNCHRONIZE))?;
        let mut rest = [0u8; 11];
        rest[..6].copy_from_slice(NAME);
        rest[7..].copy_from_slice(&MODE.to_le_bytes());
        let entry = Entry { next: 0, flags: 0, name_length: 6, value_length: 4, rest };
        let mut status = status_block();
        // SAFETY: the handle is open with the right it needs, and the entry and
        // the status block outlive the call. The length is the entry's, without
        // what pads the struct.
        done(unsafe { NtSetEaFile(file.as_raw_handle(), &mut status, (&raw const entry).cast(), (8 + rest.len()) as u32) })
    }

    pub fn runs(path: &Path) -> bool {
        stored(path).is_ok_and(|mode| mode == Some(MODE))
    }

    pub fn is_set(path: &Path) -> bool {
        runs(path)
    }

    /// A folder is entered there as it is.
    pub fn set_folder(_path: &Path) -> std::io::Result<()> {
        Ok(())
    }

    fn stored(path: &Path) -> std::io::Result<Option<u32>> {
        let file = super::open_plain(path, std::fs::OpenOptions::new().access_mode(FILE_READ_EA | FILE_READ_ATTRIBUTES | SYNCHRONIZE))?;
        let mut name = [0u8; 7];
        name[..6].copy_from_slice(NAME);
        let asked = Asked { next: 0, name_length: 6, name };
        let mut found = [0u32; 32];
        let mut status = status_block();
        // SAFETY: as in `set`; the buffer is this call's alone, its length its
        // own.
        done(unsafe {
            NtQueryEaFile(file.as_raw_handle(), &mut status, found.as_mut_ptr().cast(), size_of_val(&found) as u32, 0, (&raw const asked).cast(), (4 + 1 + name.len()) as u32, std::ptr::null(), 1)
        })?;
        let bytes: Vec<u8> = found.iter().flat_map(|word| word.to_le_bytes()).collect();
        if status.information < 19 {
            return Ok(None);
        }
        // One it does not have comes back with no value.
        let is_it = bytes[5] == 6 && bytes[8..14].eq_ignore_ascii_case(NAME) && u16::from_le_bytes([bytes[6], bytes[7]]) == 4;
        Ok(is_it.then(|| u32::from_le_bytes([bytes[15], bytes[16], bytes[17], bytes[18]])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn scratch() -> PathBuf {
        let at = super::super::paths::resolved(&std::env::temp_dir()).join(format!("pvl-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        std::fs::create_dir_all(&at).unwrap();
        at
    }

    /// A build of thousands of files is summed a few at a time, each once and in
    /// its place: one thread and one open file for each would be more than a
    /// process may have.
    #[test]
    fn thousands_of_files_are_summed_a_few_at_a_time() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (now, peak) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let all: Vec<usize> = (0..5000).collect();
        let made = of_each(&all, 4, |one| {
            peak.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            std::thread::yield_now();
            now.fetch_sub(1, Ordering::SeqCst);
            one * 2
        });
        assert!(made.iter().enumerate().all(|(at, made)| *made == Some(at * 2)));
        assert!((1..=4).contains(&peak.load(Ordering::SeqCst)), "{peak:?} at once");
        assert!(of_each(&[] as &[usize], 4, |one| *one).is_empty());

        let at = scratch();
        let mut listing = Vec::new();
        for n in 0..5000 {
            let (name, body) = (format!("d{:02}/f{n:04}", n % 40), format!("file {n}"));
            std::fs::create_dir_all(at.join(&name).parent().unwrap()).unwrap();
            std::fs::write(at.join(&name), &body).unwrap();
            listing.push((name, hex(body.as_bytes())));
        }
        listing.sort();
        let listing: String = listing.into_iter().map(|(name, sum)| format!("{sum}  {name}\n")).collect();
        assert_eq!(tree_sum(&at).unwrap(), hex(listing.as_bytes()));
        let _ = std::fs::remove_dir_all(&at);
    }

    const KEPT: &[(&str, &str)] = &[("bin/agent", "a program"), ("tools/rg", "another")];

    /// `entries` packed, and the pin of what [`KEPT`] is of them.
    fn packed(at: &Path, entries: &[(&str, &str)]) -> (PathBuf, GuestPin) {
        let archive = at.join("agent.tgz");
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(std::fs::File::create(&archive).unwrap(), flate2::Compression::fast()));
        for (name, body) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            // As it is, and not as the builder would have it.
            header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            tar.append(&header, body.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
        let listing: String = KEPT.iter().map(|(name, body)| format!("{}  {name}\n", hex(body.as_bytes()))).collect();
        let pin = GuestPin {
            harness: "agent".into(),
            program: "agent".into(),
            version: "1.2.3".into(),
            archives: vec![GuestArchive {
                url: String::new(),
                sha256: super::super::image::sha256_of(&archive).unwrap(),
                kind: GuestArchiveKind::Tgz,
                take: BTreeMap::from([("package/vendor/".to_owned(), String::new())]),
                leave: vec!["voice/".into()],
            }],
            write: BTreeMap::new(),
            tree_sha256: hex(listing.as_bytes()),
        };
        (archive, pin)
    }

    fn hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    const PACKED: &[(&str, &str)] = &[("package/README.md", "no"), ("package/vendor/tools/rg", "another"), ("package/vendor/bin/agent", "a program"), ("package/vendor/voice/lib.so", "no")];

    /// Answers every request with `body`.
    async fn serve(body: Vec<u8>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}/agent.tgz", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let body = body.clone();
                tokio::spawn(async move {
                    let mut asked = [0u8; 4096];
                    let _ = stream.read(&mut asked).await;
                    let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                });
            }
        });
        at
    }

    /// Muse Code's policy goes into a VM among the harnesses, by their one share,
    /// seen at the one place it is read too: word for word each time, never by
    /// way of a link, and there still after a sweep.
    #[test]
    fn muses_policy_is_shared_with_the_harnesses_and_put_right_each_time() {
        let at = scratch();
        let data = at.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let folder = root(&data);
        let file = folder.join(POLICY_FILE);
        assert_eq!(POLICY_AT, format!("{POLICY_GUEST_ROOT}/{POLICY_FILE}"));
        let given = || {
            let (share, places) = share(&data).unwrap();
            assert_eq!((share.tag.as_str(), &share.path, share.read_only), (TAG, &super::super::paths::resolved(&folder), true));
            places
        };
        let whole = || {
            assert_eq!(given(), ["/opt/pill/harness", "/etc/muse"]);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), POLICY);
            assert!(std::fs::symlink_metadata(&file).unwrap().is_file());
            // Whoever the guest's user is, it gets to it.
            #[cfg(unix)]
            for (at, mode) in [(&folder, 0o555), (&file, 0o444)] {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(at).unwrap().permissions().mode() & mode, mode, "{}", at.display());
            }
        };
        whole();
        // Nobody's to write, its owner included: another is put in its place.
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&file, POLICY.replace("false", "true")).unwrap();
        whole();
        std::fs::create_dir(folder.join("an-older-build")).unwrap();
        sweep(&data, &[]);
        assert_eq!(std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name()).collect::<Vec<_>>(), [POLICY_FILE]);
        whole();
        #[cfg(unix)]
        {
            let elsewhere = at.join("elsewhere");
            std::fs::write(&elsewhere, POLICY).unwrap();
            std::fs::remove_file(&file).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
            whole();
        }
        // Where it cannot be put, the harnesses alone.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert_eq!(given(), ["/opt/pill/harness"]);
        assert_eq!(std::fs::read_dir(data.join("vm")).unwrap().count(), 1, "no part of one is left");
    }

    #[tokio::test]
    async fn a_build_is_fetched_whole_and_only_then_ready() {
        let at = scratch();
        let data = at.join("data");
        let (archive, mut pin) = packed(&at, PACKED);
        pin.archives[0].url = serve(std::fs::read(&archive).unwrap()).await;
        let pins = [pin.clone()];
        let layers = Layers::default();
        layers.check(&data, &pins);
        assert!(layers.ready(&pins).is_empty() && layers.guest_path(&pins).is_none());
        fetch(&data, &pin).await.unwrap();
        assert!(layers.ready(&pins).is_empty(), "not before it was looked at");
        layers.check(&data, &pins);
        assert_eq!(layers.ready(&pins), [&pin]);
        let folder = root(&data).join(folder_name(&pin));
        assert_eq!(layers.guest_path(&pins).unwrap(), format!("/opt/pill/harness/{}/bin", folder_name(&pin)));
        assert_eq!(files(&folder).unwrap().into_iter().map(|(name, ..)| name).collect::<Vec<_>>(), ["bin/agent", "tools/rg"]);
        for (_, file, _) in files(&folder).unwrap() {
            assert!(guest_mode::runs(&file) && guest_mode::is_set(&file), "{}", file.display());
        }
        // Whoever the guest's user is, it gets to them.
        #[cfg(unix)]
        for at in [&root(&data), &folder, &folder.join("bin"), &folder.join("tools")] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(at).unwrap().permissions().mode() & 0o555, 0o555, "{}", at.display());
        }
        assert_eq!(std::fs::read_dir(staging(&data)).unwrap().count(), 0, "nothing of the fetch is left");
        // Again, over what is there.
        fetch(&data, &pin).await.unwrap();
        // A node started again finds it as it is.
        let again = Layers::default();
        again.check(&data, &pins);
        assert_eq!(again.ready(&pins), [&pin]);
        let _ = std::fs::remove_dir_all(&at);
    }

    #[tokio::test]
    async fn what_does_not_match_its_pin_is_never_put_in_place() {
        let at = scratch();
        let data = at.join("data");
        let (archive, good) = packed(&at, PACKED);
        let url = serve(std::fs::read(&archive).unwrap()).await;
        let mut good = good;
        good.archives[0].url = url;
        let mut other_archive = good.clone();
        other_archive.archives[0].sha256 = "0".repeat(64);
        let other_files = GuestPin { tree_sha256: "1".repeat(64), ..good.clone() };
        let not_there = GuestPin { program: "missing".into(), ..good };
        for (pin, why) in [(other_archive, "is not the pinned"), (other_files, "is not the pinned"), (not_there, "holds no bin/missing")] {
            let err = fetch(&data, &pin).await.unwrap_err();
            assert!(err.contains(why), "{err}");
            assert_eq!(std::fs::read_dir(root(&data)).unwrap().count(), 0);
            assert_eq!(std::fs::read_dir(staging(&data)).unwrap().count(), 0);
        }
        let _ = std::fs::remove_dir_all(&at);
    }

    /// A build put together from an archive of each kind and a file of Pill's
    /// own; and none where two of them would be the same file.
    #[tokio::test]
    async fn a_build_of_several_archives_is_put_together_whole() {
        let at = scratch();
        let (tgz, mut pin) = packed(&at, PACKED);
        let zipped = {
            use std::io::Write;
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, body) in [("lib/a.js", "a"), ("README.md", "no")] {
                zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.finish().unwrap().into_inner()
        };
        let sum = |body: &[u8]| hex(body);
        pin.archives[0].url = serve(std::fs::read(&tgz).unwrap()).await;
        let take = |from: &str, to: &str| BTreeMap::from([(from.to_owned(), to.to_owned())]);
        pin.archives.push(GuestArchive { url: serve(zipped.clone()).await, sha256: sum(&zipped), kind: GuestArchiveKind::Zip, take: take("lib/", "node_modules/a/"), leave: vec![] });
        pin.archives.push(GuestArchive { url: serve(b"itself".to_vec()).await, sha256: sum(b"itself"), kind: GuestArchiveKind::File, take: take("", "tools/one"), leave: vec![] });
        pin.write = BTreeMap::from([("bin/start".to_owned(), "#!/bin/sh\n".to_owned())]);
        let kept = [("bin/agent", "a program"), ("bin/start", "#!/bin/sh\n"), ("node_modules/a/a.js", "a"), ("tools/one", "itself"), ("tools/rg", "another")];
        pin.tree_sha256 = sum(kept.iter().map(|(name, body)| format!("{}  {name}\n", sum(body.as_bytes()))).collect::<String>().as_bytes());
        let data = at.join("data");
        fetch(&data, &pin).await.unwrap();
        let layers = Layers::default();
        layers.check(&data, std::slice::from_ref(&pin));
        assert_eq!(layers.ready(std::slice::from_ref(&pin)), [&pin]);
        // One file twice in one archive is the last of the two.
        let (again, mut one) = packed(&at, &[("package/./vendor/bin/agent", "an older one"), ("package/vendor/bin/agent", "a program"), ("package/vendor/tools/rg", "another")]);
        one.archives[0].url = serve(std::fs::read(&again).unwrap()).await;
        fetch(&at.join("again"), &one).await.unwrap();
        // Two that would be one file: refused, not written over.
        let mut twice = pin.clone();
        twice.archives[2].take = take("", "tools/rg");
        let fresh = at.join("fresh");
        assert!(fetch(&fresh, &twice).await.unwrap_err().contains("tools/rg"));
        assert_eq!(std::fs::read_dir(root(&fresh)).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&at);
    }

    /// A zip's links, special files and folders that hold bytes are refused
    /// whatever made it says it runs on, and nothing of them is written.
    #[test]
    fn a_zips_entry_is_a_plain_file_or_an_empty_folder() {
        use crate::node_runtime::odd_zips;
        let at = scratch();
        let (archive, to) = (at.join("lib.zip"), at.join("to"));
        std::fs::create_dir_all(&to).unwrap();
        let of = GuestArchive { url: String::new(), sha256: String::new(), kind: GuestArchiveKind::Zip, take: BTreeMap::from([("lib/".to_owned(), String::new())]), leave: vec![] };
        let unpacked = |zip: Vec<u8>| {
            std::fs::write(&archive, zip).unwrap();
            unpack(&archive, &to, &of, &mut 1024)
        };
        let nothing_there = || std::fs::read_dir(&to).unwrap().next().is_none();
        for made_by in odd_zips::MADE_BY {
            for (what, ending, attributes, body, says) in odd_zips::REFUSED {
                let err = unpacked(odd_zips::zip_of(&format!("lib/odd{ending}"), made_by, attributes, body)).expect_err(what);
                assert!(err.contains(says), "{what}, made by {made_by}: {err}");
                assert!(nothing_there(), "{what}, made by {made_by}: something was written");
            }
            for attributes in odd_zips::FILES {
                unpacked(odd_zips::zip_of("lib/a.js", made_by, attributes, b"a")).unwrap();
                assert_eq!(std::fs::read(to.join("a.js")).unwrap(), b"a", "{attributes:#x}, made by {made_by}");
                std::fs::remove_file(to.join("a.js")).unwrap();
            }
            for (ending, attributes) in odd_zips::FOLDERS {
                unpacked(odd_zips::zip_of(&format!("lib/more{ending}"), made_by, attributes, b"")).unwrap();
                assert!(nothing_there(), "a folder is only passed over: {attributes:#x}, made by {made_by}");
            }
        }
        let _ = std::fs::remove_dir_all(&at);
    }

    /// Each way a build on the disk can stop being the one fetched: seen by
    /// the node that runs, and by the next.
    #[tokio::test]
    async fn a_build_changed_on_the_disk_is_no_longer_ready_and_goes() {
        let at = scratch();
        let (archive, mut pin) = packed(&at, PACKED);
        pin.archives[0].url = serve(std::fs::read(&archive).unwrap()).await;
        let pins = [pin.clone()];
        type Change = fn(&Path);
        let changes: [(&str, Change); 4] = [
            ("gone", |folder| std::fs::remove_dir_all(folder).unwrap()),
            ("changed", |folder| {
                let agent = folder.join("bin").join("agent");
                std::fs::remove_file(&agent).unwrap();
                std::fs::write(agent, "another program").unwrap();
            }),
            ("more", |folder| std::fs::write(folder.join("bin").join("more"), "x").unwrap()),
            ("less", |folder| std::fs::remove_file(folder.join("tools").join("rg")).unwrap()),
        ];
        for (n, (what, change)) in changes.into_iter().enumerate() {
            let data = at.join(format!("data-{n}"));
            fetch(&data, &pin).await.unwrap();
            let layers = Layers::default();
            layers.check(&data, &pins);
            assert_eq!(layers.ready(&pins), [&pin]);
            let folder = root(&data).join(folder_name(&pin));
            assert_eq!(layers.check(&data, &pins), 0, "{what}");
            change(&folder);
            // Lost, once: what a fetch waits for.
            assert_eq!((layers.check(&data, &pins), layers.check(&data, &pins)), (1, 0), "{what}");
            assert!(layers.ready(&pins).is_empty(), "{what}");
            assert!(!folder.exists(), "{what}");
        }
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn an_archive_puts_nothing_outside_its_folder() {
        let at = scratch();
        for (n, bad) in ["package/vendor/../../out", "package/vendor/", "package/vendor/a\\b", "package/vendor/c:d", "package/./vendor/../../out"].into_iter().enumerate() {
            let (archive, pin) = packed(&at, &[(bad, "x")]);
            let to = at.join(format!("to-{n}"));
            std::fs::create_dir(&to).unwrap();
            assert!(unpack(&archive, &to, &pin.archives[0], &mut UNPACKED_CAP.clone()).is_err() || files(&to).unwrap().is_empty(), "{bad}");
        }
        assert!(!at.join("out").exists());
        let _ = std::fs::remove_dir_all(&at);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_no_build_and_is_not_shared() {
        let at = scratch();
        let (elsewhere, data) = (at.join("elsewhere"), at.join("data"));
        std::fs::create_dir_all(elsewhere.join("bin")).unwrap();
        std::fs::create_dir_all(data.join("vm")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root(&data)).unwrap();
        assert!(shared(&data).is_none());
        std::os::unix::fs::symlink("/etc/passwd", elsewhere.join("bin").join("agent")).unwrap();
        assert!(files(&elsewhere).is_err() && files(&root(&data)).is_err());
        std::fs::remove_file(root(&data)).unwrap();
        assert_eq!(shared(&data).unwrap(), super::super::paths::resolved(&root(&data)));
        let _ = std::fs::remove_dir_all(&at);
    }

    /// No file of a build is its owner's to write: one an earlier node left so is
    /// made as they are now as this one starts, and is the same build. It is still
    /// replaced by a new fetch, and swept.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_builds_files_are_nobodys_to_write_and_it_is_still_replaced_and_swept() {
        use std::os::unix::fs::PermissionsExt;
        let at = scratch();
        let data = at.join("data");
        let (archive, mut pin) = packed(&at, PACKED);
        pin.archives[0].url = serve(std::fs::read(&archive).unwrap()).await;
        let pins = [pin.clone()];
        fetch(&data, &pin).await.unwrap();
        let folder = root(&data).join(folder_name(&pin));
        let modes = || files(&folder).unwrap().into_iter().map(|(_, _, meta)| meta.permissions().mode() & 0o777).collect::<Vec<_>>();
        assert_eq!(modes(), [0o555, 0o555]);
        for (_, file, _) in files(&folder).unwrap() {
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let layers = Layers::default();
        assert_eq!(layers.check(&data, &pins), 0);
        assert_eq!((layers.ready(&pins), modes()), (vec![&pin], vec![0o555, 0o555]));
        // Seen as the same after, and not read through again.
        assert_eq!(layers.ready.lock().unwrap()[&folder_name(&pin)], seen(&folder).unwrap());
        fetch(&data, &pin).await.unwrap();
        assert_eq!(modes(), [0o555, 0o555]);
        assert_eq!(std::fs::read_dir(staging(&data)).unwrap().count(), 0, "the one before it is gone");
        sweep(&data, &[]);
        assert!(!folder.exists());
        let _ = std::fs::remove_dir_all(&at);
    }

    /// The shared folder a link to one with things in it: none of them is read,
    /// shared or removed.
    #[test]
    fn nothing_behind_a_linked_folder_is_touched() {
        let at = scratch();
        let (_, pin) = packed(&at, PACKED);
        let (data, elsewhere) = (at.join("data"), at.join("elsewhere"));
        let theirs = elsewhere.join(folder_name(&pin)).join("bin");
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::create_dir_all(elsewhere.join("photos")).unwrap();
        std::fs::write(theirs.join("agent"), "not as pinned").unwrap();
        std::fs::create_dir_all(data.join("vm")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, root(&data)).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(root(&data)).arg(&elsewhere).output().unwrap().status.success());
        let pins = [pin];
        sweep(&data, &pins);
        assert_eq!(Layers::default().check(&data, &pins), 0);
        assert!(shared(&data).is_none());
        assert!(theirs.join("agent").is_file() && elsewhere.join("photos").is_dir());
        let _ = remove(&root(&data));
        let _ = std::fs::remove_dir_all(&at);
    }

    /// As an earlier node left it, this user's alone: the guest's own user could
    /// not enter it.
    #[cfg(unix)]
    #[test]
    fn a_shared_folder_an_earlier_node_kept_to_itself_is_opened_to_the_guest() {
        use std::os::unix::fs::PermissionsExt;
        let at = scratch();
        let mode = || std::fs::metadata(root(&at)).unwrap().permissions().mode() & 0o777;
        std::fs::create_dir_all(root(&at)).unwrap();
        std::fs::set_permissions(root(&at), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((shared(&at).is_some(), mode()), (true, 0o755));
        // And one it makes itself.
        std::fs::remove_dir(root(&at)).unwrap();
        assert_eq!((shared(&at).is_some(), mode()), (true, 0o755));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn a_build_that_cannot_be_put_in_place_leaves_the_one_there() {
        let at = scratch();
        let (folder, old) = (at.join("build"), at.join("old"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("x"), "before").unwrap();
        assert!(swap_in(&at.join("missing"), &folder, &old).is_err());
        assert_eq!(std::fs::read_to_string(folder.join("x")).unwrap(), "before");
        std::fs::create_dir_all(at.join("new")).unwrap();
        swap_in(&at.join("new"), &folder, &old).unwrap();
        assert!(folder.is_dir() && !folder.join("x").exists() && old.join("x").is_file());
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn older_builds_and_what_a_fetch_left_are_swept() {
        let at = scratch();
        let (_, pin) = packed(&at, PACKED);
        let (mine, old, left) = (root(&at).join(folder_name(&pin)), root(&at).join("agent-1.0.0-x"), staging(&at).join("x"));
        for dir in [&mine, &old, &left] {
            std::fs::create_dir_all(dir).unwrap();
        }
        sweep(&at, &[pin]);
        assert!(mine.exists() && !old.exists() && !left.exists());
        let _ = std::fs::remove_dir_all(&at);
    }
}
