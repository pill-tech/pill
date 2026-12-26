//! The guest image every VM boots, and each VM's own folder.
//!
//! `<node data>/vm/images/<version>/` holds `vmlinux`, `rootfs.img`, an
//! optional `initrd.img`, on x86_64 an optional `bzImage` (the same kernel,
//! for Virtualization.framework on an Intel Mac) and `manifest.json`; the
//! image is read only and
//! shared by every VM. `<node data>/vm/images/current` names the version in
//! use, and `.pinned` one that a release's newer image never replaces by itself
//! ([`Image::pinned`]). Each VM has `<node data>/vm/instances/<id>/` with its sparse
//! copy-on-write `overlay.img` (blank, or formatted ahead in the warm pool,
//! `pool.rs`), its saved `state/` and its console log.

use std::io::Read;
use std::path::{Path, PathBuf};

use pill_platform::sealed_root::at;
use pill_release::version::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub kernel_sha256: String,
    pub rootfs_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initrd_sha256: Option<String>,
    /// `aarch64` or `x86_64`.
    pub arch: String,
    /// How `vmlinux` is packed: `raw` (an arm64 `Image`) or `elf` (an x86_64
    /// ELF `vmlinux`). Unnamed, it is what the architecture's kernels are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel_format: Option<String>,
    /// The kernel's command line, before what the node adds.
    #[serde(default)]
    pub cmdline: String,
}

/// What a manifest names beyond [`Manifest`]: the kernels some machines boot
/// instead of `vmlinux`. Read from the same `manifest.json`; kept apart so a
/// manifest made in code stays what it was, and an image without them still
/// loads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kernels {
    /// `bzImage`: the x86_64 kernel compressed and with its boot header,
    /// which Virtualization.framework's Linux boot loader takes on an Intel
    /// Mac (it does not take an ELF `vmlinux`). Nothing else boots it: libkrun
    /// (Windows, Linux) and cloud-hypervisor take `vmlinux`.
    ///
    /// `build.sh` names one in every x86_64 manifest and packs it, whichever
    /// system the image is for: one image serves them all. An *installed*
    /// manifest names one exactly when it is there and matched its sum
    /// ([`install_from`]), so [`find`] never has to guess.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bzimage_sha256: Option<String>,
    /// The harnesses installed in the image, by their programs' names
    /// (`claude`, `codex`). Where a harness may run nowhere but in its
    /// thread's VM (Windows), a VM is given only for one of these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub harnesses: Vec<String>,
    /// What the image's guest agent speaks ([`REQUIRED_AGENT_PROTOCOL`]).
    /// Unnamed by an image built before manifests said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_protocol: Option<u32>,
}

/// The guest agent this node's harnesses need, as `build.sh` names the one it
/// packs (`agent_protocol`; the two move together). 2: it opens a harness its
/// own way to the egress proxy (`wire::EGRESS_READY`,
/// `LaunchVia::loopback_egress`). An older one still boots and runs what asks
/// for nothing newer.
pub const REQUIRED_AGENT_PROTOCOL: u32 = 2;

/// The guest agent of an image whose manifest names none.
const UNNAMED_AGENT_PROTOCOL: u32 = 1;

/// The file beside `current` that names the version pinned ([`Image::pinned`]).
/// One naming a version not in use pins nothing.
const PINNED: &str = ".pinned";

/// The file a [`Kernels::bzimage_sha256`] names.
pub const BZIMAGE: &str = "bzImage";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub manifest: Manifest,
    pub dir: PathBuf,
}

impl Image {
    pub fn kernel(&self) -> PathBuf {
        self.dir.join("vmlinux")
    }
    pub fn rootfs(&self) -> PathBuf {
        self.dir.join("rootfs.img")
    }
    pub fn initrd(&self) -> Option<PathBuf> {
        self.manifest.initrd_sha256.as_ref().map(|_| self.dir.join("initrd.img"))
    }
    /// The harnesses the image's manifest says it carries.
    pub fn harnesses(&self) -> Vec<String> {
        read_kernels(&self.dir).map(|kernels| kernels.harnesses).unwrap_or_default()
    }
    /// What its guest agent speaks ([`REQUIRED_AGENT_PROTOCOL`]).
    pub fn agent_protocol(&self) -> u32 {
        read_kernels(&self.dir).ok().and_then(|kernels| kernels.agent_protocol).unwrap_or(UNNAMED_AGENT_PROTOCOL)
    }
    /// Whether a release's newer image is worth asking for, on a node of
    /// release `node` (None: a build of no release, which is newer than
    /// nothing): its guest agent is older than this node's harnesses need, or
    /// it is of an older release than the node. Never for an image whose
    /// version is no release's: one built by hand, which nothing replaces. Nor
    /// for one [`Image::pinned`].
    pub fn outdated(&self, node: Option<&Version>) -> bool {
        Version::parse(&self.manifest.version).is_ok_and(|own| self.agent_protocol() < REQUIRED_AGENT_PROTOCOL || node.is_some_and(|node| *node > own)) && !self.pinned()
    }
    /// Whether the member asked for this very release, older or not
    /// (`pill-node vm image install --release <version> --allow-downgrade`):
    /// the way back from a bad image, kept until another is installed.
    pub fn pinned(&self) -> bool {
        self.dir.parent().and_then(|root| std::fs::read_to_string(root.join(PINNED)).ok()).is_some_and(|version| version.trim() == self.manifest.version)
    }
    /// The `bzImage` beside `vmlinux`, when the image's manifest names one.
    pub fn bzimage(&self) -> Option<PathBuf> {
        read_kernels(&self.dir).ok()?.bzimage_sha256.map(|_| self.dir.join(BZIMAGE))
    }
}

/// The image's `bzImage`, for the kernel `vmlinux` an image's folder holds
/// (what a [`super::driver::BootSpec`] is given), or why there is none, in
/// plain words: an image built before bzImages were, or for arm64.
pub fn bzimage_beside(vmlinux: &Path) -> Result<PathBuf, String> {
    let dir = vmlinux.parent().unwrap_or(Path::new("."));
    let named = read_kernels(dir).map_err(|why| {
        tracing::info!(why, "the guest image's manifest could not be read");
        INCOMPLETE.to_owned()
    })?;
    if named.bzimage_sha256.is_none() {
        tracing::info!(image = %dir.display(), "the guest image has no bzImage: install a newer one (`pill-node vm image install --release`)");
        return Err(NO_BZIMAGE.into());
    }
    let file = dir.join(BZIMAGE);
    if !file.is_file() {
        tracing::info!(file = %file.display(), "the guest image is missing a file");
        return Err(INCOMPLETE.into());
    }
    Ok(file)
}

/// The image installed in `dir`, by its manifest: whether its files are there
/// is not looked at ([`find`]).
pub fn at(dir: &Path) -> Result<Image, String> {
    Ok(Image { manifest: read_manifest(dir)?, dir: dir.to_owned() })
}

pub fn images_dir(data: &Path) -> PathBuf {
    data.join("vm").join("images")
}

pub fn instances_dir(data: &Path) -> PathBuf {
    data.join("vm").join("instances")
}

/// This machine's architecture, as an image names it.
pub fn this_arch() -> &'static str {
    std::env::consts::ARCH
}

fn read_json<T: serde::de::DeserializeOwned>(dir: &Path) -> Result<T, String> {
    let at = dir.join("manifest.json");
    let text = std::fs::read_to_string(&at).map_err(|err| format!("{}: {err}", at.display()))?;
    serde_json::from_str(&text).map_err(|err| format!("{}: {err}", at.display()))
}

fn read_manifest(dir: &Path) -> Result<Manifest, String> {
    read_json(dir)
}

fn read_kernels(dir: &Path) -> Result<Kernels, String> {
    read_json(dir)
}

/// A manifest as `install` writes it: [`Manifest`] and [`Kernels`] in one.
#[derive(Serialize)]
struct Written<'a> {
    #[serde(flatten)]
    manifest: &'a Manifest,
    #[serde(flatten)]
    kernels: &'a Kernels,
}

/// Why there is no image to use, as a screen says it.
pub const NOT_INSTALLED: &str = "Guest image is not installed on this machine yet";
pub const OTHER_ARCH: &str = "The guest image on this machine is built for another kind of processor";
pub const INCOMPLETE: &str = "The guest image on this machine is incomplete";
pub const NO_BZIMAGE: &str = "The guest image on this machine has no kernel an Intel Mac can boot: install a newer one";

/// Whether this machine boots the image's `bzImage` rather than `vmlinux`:
/// an Intel Mac, whose Virtualization.framework takes no ELF kernel.
pub const NEEDS_BZIMAGE: bool = cfg!(all(target_os = "macos", target_arch = "x86_64"));

/// The image in use, or why there is none, in plain words; what to do
/// about it, for whoever runs the machine, goes to the node's log.
pub fn find(data: &Path) -> Result<Image, String> {
    find_for(data, NEEDS_BZIMAGE)
}

/// As [`find`]; with `needs_bzimage` an image without a `bzImage` is none
/// at all here (an Intel Mac says so up front rather than failing every
/// boot).
pub fn find_for(data: &Path, needs_bzimage: bool) -> Result<Image, String> {
    let root = images_dir(data);
    let version = std::fs::read_to_string(root.join("current")).map(|v| v.trim().to_owned()).ok().filter(|v| !v.is_empty());
    let Some(version) = version else {
        tracing::debug!("no guest image is installed: run `pill-node vm image install <dir>`");
        return Err(NOT_INSTALLED.into());
    };
    let dir = root.join(&version);
    let manifest = read_manifest(&dir).map_err(|why| {
        tracing::info!(why, "the guest image's manifest could not be read");
        INCOMPLETE.to_owned()
    })?;
    if manifest.arch != this_arch() {
        tracing::info!(image = manifest.arch, machine = this_arch(), "the guest image is for another architecture");
        return Err(OTHER_ARCH.into());
    }
    let image = Image { manifest, dir };
    let bzimage = image.bzimage();
    if needs_bzimage && bzimage.is_none() {
        tracing::info!(image = %image.dir.display(), "the guest image has no bzImage, which this Mac boots: install a newer one (`pill-node vm image install --release`)");
        return Err(NO_BZIMAGE.into());
    }
    for file in [Some(image.kernel()), Some(image.rootfs()), image.initrd(), bzimage].into_iter().flatten() {
        if !file.is_file() {
            tracing::info!(file = %file.display(), "the guest image is missing a file");
            return Err(INCOMPLETE.into());
        }
    }
    Ok(image)
}

/// Whether the image unpacked in `dir` is one this machine boots, by its
/// manifest: what [`find`] would say of it once installed, asked before it
/// takes the place of one that works.
pub(super) fn boots_here(dir: &Path) -> Result<(), String> {
    if read_manifest(dir)?.arch != this_arch() {
        return Err(OTHER_ARCH.into());
    }
    if NEEDS_BZIMAGE && read_kernels(dir)?.bzimage_sha256.is_none() {
        return Err(NO_BZIMAGE.into());
    }
    Ok(())
}

pub fn sha256_of(path: &Path) -> std::io::Result<String> {
    sha256_of_file(&mut std::fs::File::open(path)?)
}

/// As [`sha256_of`], of a file open already, from where it is read next.
pub fn sha256_of_file(file: &mut std::fs::File) -> std::io::Result<String> {
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Offset of a Linux x86 boot header's magic (`HdrS`): Documentation/arch/
/// x86/boot.rst. An ELF `vmlinux` has none.
const BOOT_MAGIC_AT: usize = 0x202;

/// Whether `path` is a Linux x86 bzImage: what VZ's boot loader takes on an
/// Intel Mac.
pub fn is_bzimage(path: &Path) -> bool {
    let mut head = [0u8; BOOT_MAGIC_AT + 4];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head[BOOT_MAGIC_AT..] == b"HdrS"
}

fn safe_version(version: &str) -> bool {
    !version.is_empty() && version.len() <= 64 && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) && !version.starts_with('.')
}

/// Installs the image built in `from` (`crates/node/vm/image/build.sh`),
/// once its sums are checked, and makes it the one in use.
pub fn install(data: &Path, from: &Path) -> Result<Image, String> {
    install_from(data, from, false)
}

/// The harnesses the image in use says it carries; none without an image.
pub fn carried(data: &Path) -> Vec<String> {
    find(data).map(|image| image.harnesses()).unwrap_or_default()
}

/// The files beside an image that say where its source is (GPL-2.0 kernel,
/// Debian's packages, Node.js): kept with it when there.
const SOURCES: &[&str] = &["kernel-source.json", "rootfs-source.json"];

/// As [`install`]; with `consume` the files are moved out of `from` (on the
/// same disk: a sparse root stays sparse) rather than copied.
///
/// Every file the manifest names is checked against its sum, on every system.
/// One may be missing: a `bzImage` on a machine that never boots it (all but
/// an Intel Mac, [`NEEDS_BZIMAGE`]). The image is installed without it then,
/// and the installed manifest does not name it. One that is there and does not
/// match is refused everywhere.
pub fn install_from(data: &Path, from: &Path, consume: bool) -> Result<Image, String> {
    install_for(data, from, consume, NEEDS_BZIMAGE)
}

/// As [`install_from`], moving the files out of `from`, and pinned
/// ([`Image::pinned`]). Any install but this one takes a pin back.
pub(super) fn install_pinned(data: &Path, from: &Path) -> Result<Image, String> {
    put_in_use(data, from, true, NEEDS_BZIMAGE, true)
}

/// As [`install_from`], for a machine that boots the `bzImage` or not.
fn install_for(data: &Path, from: &Path, consume: bool, needs_bzimage: bool) -> Result<Image, String> {
    put_in_use(data, from, consume, needs_bzimage, false)
}

fn put_in_use(data: &Path, from: &Path, consume: bool, needs_bzimage: bool, pin: bool) -> Result<Image, String> {
    let manifest = read_manifest(from)?;
    let mut kernels = read_kernels(from)?;
    if !safe_version(&manifest.version) {
        return Err(format!("the image's version {:?} is not a plain name", manifest.version));
    }
    let mut files = vec![("vmlinux", manifest.kernel_sha256.clone()), ("rootfs.img", manifest.rootfs_sha256.clone())];
    if let Some(sum) = &manifest.initrd_sha256 {
        files.push(("initrd.img", sum.clone()));
    }
    if let Some(sum) = &kernels.bzimage_sha256 {
        if manifest.arch != "x86_64" {
            return Err(format!("the image names a {BZIMAGE}, which only an x86_64 image has"));
        }
        // Not there at all, a link to nothing included as being there.
        let missing = std::fs::symlink_metadata(from.join(BZIMAGE)).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
        if missing && !needs_bzimage {
            tracing::info!(image = %from.display(), "the image names a bzImage that is not beside it: installed without, as only an Intel Mac boots one");
            kernels.bzimage_sha256 = None;
        } else {
            files.push((BZIMAGE, sum.clone()));
        }
    }
    for (name, want) in &files {
        let got = sha256_of(&from.join(name)).map_err(|err| format!("{}: {err}", from.join(name).display()))?;
        if !got.eq_ignore_ascii_case(want.trim_start_matches("sha256:")) {
            return Err(format!("{name} does not match its sum in the manifest"));
        }
    }
    // Present and as named: now whether it is what VZ's boot loader takes.
    if kernels.bzimage_sha256.is_some() && !is_bzimage(&from.join(BZIMAGE)) {
        return Err(format!("{BZIMAGE} is not a Linux bzImage"));
    }
    let root = images_dir(data);
    let dir = root.join(&manifest.version);
    let part = root.join(format!(".{}.part", manifest.version));
    let _ = at::remove_tree(&part);
    std::fs::create_dir_all(&part).map_err(|err| err.to_string())?;
    let take = |name: &str| -> Result<(), String> {
        if consume && std::fs::rename(from.join(name), part.join(name)).is_ok() {
            return Ok(());
        }
        std::fs::copy(from.join(name), part.join(name)).map(|_| ()).map_err(|err| format!("copying {name}: {err}"))
    };
    for name in SOURCES {
        if from.join(name).is_file() {
            take(name)?;
        }
    }
    for (name, _) in &files {
        take(name)?;
        let mut perms = std::fs::metadata(part.join(name)).map_err(|err| err.to_string())?.permissions();
        perms.set_readonly(true);
        let _ = std::fs::set_permissions(part.join(name), perms);
    }
    let written = Written { manifest: &manifest, kernels: &kernels };
    std::fs::write(part.join("manifest.json"), serde_json::to_vec_pretty(&written).map_err(|err| err.to_string())?).map_err(|err| err.to_string())?;
    if dir.exists() {
        make_writable(&dir);
        at::remove_tree(&dir).map_err(|err| err.to_string())?;
    }
    std::fs::rename(&part, &dir).map_err(|err| err.to_string())?;
    let name_in = |file: &str, part: &str| {
        std::fs::write(root.join(part), &manifest.version).and_then(|()| std::fs::rename(root.join(part), root.join(file))).map_err(|err| err.to_string())
    };
    // The pin before the image it is of is in use, and taken back after another
    // is: a node that looks in between never sees the one asked for unpinned.
    if pin {
        name_in(PINNED, ".pinned.part")?;
    }
    name_in("current", ".current.part")?;
    if !pin
        && let Err(err) = std::fs::remove_file(root.join(PINNED))
        && err.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = %err, "an earlier guest image's pin could not be removed");
    }
    Ok(Image { manifest, dir })
}

/// How long an image's folder has stood unchanged before [`prune`] may remove
/// it: one being installed (by `pill-node vm image install`, another process) is
/// in its place a moment before `current` names it.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(60);

/// Removes the images installed that nothing uses any more: all but the one
/// `current` names and those in `keep` (versions). What is no image of ours is
/// left alone. The versions removed.
pub fn prune(data: &Path, keep: &[String]) -> Vec<String> {
    prune_at(data, keep, std::time::SystemTime::now())
}

fn prune_at(data: &Path, keep: &[String], now: std::time::SystemTime) -> Vec<String> {
    let root = images_dir(data);
    let mut removed = Vec::new();
    let Ok(current) = std::fs::read_to_string(root.join("current")) else { return removed };
    let Ok(entries) = std::fs::read_dir(&root) else { return removed };
    for entry in entries.flatten() {
        let version = entry.file_name().to_string_lossy().into_owned();
        if !safe_version(&version) || version == current.trim() || keep.contains(&version) {
            continue;
        }
        let dir = entry.path();
        // A folder itself, never a link to one.
        let settled = std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir() && meta.modified().is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age >= SETTLED)));
        if !settled || !dir.join("manifest.json").is_file() {
            continue;
        }
        // Out of the way whole first: one that cannot go at once is no image any
        // more, and goes with what an interrupted install left
        // (`fetch::sweep_staging`).
        let gone = root.join(format!(".old-{version}.part"));
        let _ = at::remove_tree(&gone);
        if let Err(err) = std::fs::rename(&dir, &gone) {
            tracing::debug!(version, error = %err, "an older guest image could not be removed yet");
            continue;
        }
        make_writable(&gone);
        if let Err(err) = at::remove_tree(&gone) {
            tracing::debug!(version, error = %err, "an older guest image is not all gone yet");
        }
        removed.push(version);
    }
    removed
}

pub(super) fn make_writable(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                let mut perms = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                let _ = std::fs::set_permissions(entry.path(), perms);
            }
        }
    }
}

/// How large a VM's overlay may grow. It is sparse: it takes on disk only
/// what the guest writes.
pub const OVERLAY_BYTES: u64 = 16 << 30;

/// A VM's folder, with its overlay made if it has none yet.
pub fn prepare_instance(data: &Path, id: &str) -> std::io::Result<PathBuf> {
    prepare_instance_from(data, id, None).map(|(dir, _)| dir)
}

/// As [`prepare_instance`]; a new overlay is taken from `pool` (formatted
/// already, so the guest skips formatting it) when one is ready there, else
/// made blank and sparse. Whether it came from the pool.
///
/// The folder is this user's alone: what a run is given is in its `tmp`, whose
/// own files the guest's user must read, whoever that is there.
pub fn prepare_instance_from(data: &Path, id: &str, pool: Option<&super::pool::OverlayPool>) -> std::io::Result<(PathBuf, bool)> {
    let dir = instances_dir(data).join(id);
    // (On Windows it takes the access list of the folder it is in, which is so
    // already, and to which a running VM's helper is let in.)
    #[cfg(unix)]
    super::af_unix::private_dir(&dir)?;
    std::fs::create_dir_all(dir.join("state"))?;
    std::fs::create_dir_all(dir.join("tmp"))?;
    let overlay = dir.join("overlay.img");
    if std::fs::symlink_metadata(&overlay).is_ok() {
        return Ok((dir, false));
    }
    if pool.is_some_and(|pool| pool.take_into(&overlay)) {
        return Ok((dir, true));
    }
    let file = new_sparse_file(&overlay)?;
    if let Err(err) = file.set_len(OVERLAY_BYTES) {
        // Never left there short, to be taken for one made whole.
        drop(file);
        let _ = std::fs::remove_file(&overlay);
        return Err(err);
    }
    Ok((dir, false))
}

/// A new file at `path` for a disk's blocks, before its length is set: owner
/// only, never over or through what is there, and taking on disk only what is
/// written of it (an error, and no file, where the disk cannot keep one so).
pub(super) fn new_sparse_file(path: &Path) -> std::io::Result<std::fs::File> {
    use pill_platform::storage::{OsStorage, PrivateStorage, keep_sparse};
    let file = OsStorage.create_file_private(path)?;
    if let Err(err) = keep_sparse(&file) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(err);
    }
    Ok(file)
}

/// Removes a VM's folder: its overlay and its state. What says whose
/// it is goes first, so one that cannot go whole now (a VMM just ended may
/// still hold a file for a moment on Windows) is no VM's any more, whoever
/// looks at it next.
pub fn remove_instance(data: &Path, id: &str) -> std::io::Result<()> {
    let dir = instances_dir(data).join(id);
    let _ = std::fs::remove_file(dir.join("vm.json"));
    at::remove_tree(&dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built(dir: &Path, version: &str) -> Manifest {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("vmlinux"), b"a kernel").unwrap();
        std::fs::write(dir.join("rootfs.img"), b"a root filesystem").unwrap();
        let manifest = Manifest {
            version: version.into(),
            kernel_sha256: sha256_of(&dir.join("vmlinux")).unwrap(),
            rootfs_sha256: sha256_of(&dir.join("rootfs.img")).unwrap(),
            initrd_sha256: None,
            arch: this_arch().into(),
            kernel_format: None,
            cmdline: "console=hvc0".into(),
        };
        std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
        manifest
    }

    #[test]
    fn an_image_is_installed_once_its_sums_match_and_is_found() {
        let scratch = std::env::temp_dir().join(format!("pill-vm-image-{}", uuid::Uuid::new_v4().simple()));
        let data = scratch.join("data");
        assert_eq!(find(&data).unwrap_err(), NOT_INSTALLED);
        let manifest = built(&scratch.join("built"), "2026.11.1");
        let image = install(&data, &scratch.join("built")).unwrap();
        assert_eq!(image.manifest, manifest);
        assert_eq!(find_for(&data, false).unwrap().dir, images_dir(&data).join("2026.11.1"));
        // A file that does not match its sum is not installed.
        std::fs::write(scratch.join("built").join("rootfs.img"), b"changed").unwrap();
        assert!(install(&data, &scratch.join("built")).unwrap_err().contains("does not match"));
        // Installed again, the same version replaces itself.
        built(&scratch.join("built"), "2026.11.1");
        install(&data, &scratch.join("built")).unwrap();
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// A bzImage's first bytes: the boot header's magic where a loader looks.
    fn fake_bzimage() -> Vec<u8> {
        let mut bytes = vec![0u8; 0x400];
        bytes[0x202..0x206].copy_from_slice(b"HdrS");
        bytes
    }

    /// As [`built`], for x86_64, with a `bzImage` beside `vmlinux` named in the
    /// manifest.
    fn built_with_bzimage(dir: &Path, version: &str, bzimage: &[u8]) -> (Manifest, Kernels) {
        let mut manifest = built(dir, version);
        manifest.arch = "x86_64".into();
        manifest.kernel_format = Some("elf".into());
        std::fs::write(dir.join(BZIMAGE), bzimage).unwrap();
        let kernels = Kernels { bzimage_sha256: Some(sha256_of(&dir.join(BZIMAGE)).unwrap()), ..Kernels::default() };
        std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&Written { manifest: &manifest, kernels: &kernels }).unwrap()).unwrap();
        (manifest, kernels)
    }

    fn scratch(what: &str) -> PathBuf {
        std::env::temp_dir().join(format!("pill-vm-{what}-{}", uuid::Uuid::new_v4().simple()))
    }

    #[test]
    fn a_bzimage_is_checked_installed_and_named_beside_vmlinux() {
        let scratch = scratch("bzimage");
        let data = scratch.join("data");
        let (manifest, kernels) = built_with_bzimage(&scratch.join("built"), "2026.12.1", &fake_bzimage());
        let image = install(&data, &scratch.join("built")).unwrap();
        assert_eq!(image.manifest, manifest);
        let dir = images_dir(&data).join("2026.12.1");
        assert_eq!(image.bzimage(), Some(dir.join(BZIMAGE)));
        assert_eq!(sha256_of(&dir.join(BZIMAGE)).unwrap(), kernels.bzimage_sha256.clone().unwrap());
        // The installed manifest still names it, and reads as a plain Manifest too.
        assert_eq!(read_kernels(&dir).unwrap(), kernels);
        assert_eq!(read_manifest(&dir).unwrap(), manifest);
        assert_eq!(bzimage_beside(&image.kernel()).unwrap(), dir.join(BZIMAGE));
        // A bzImage that does not match its sum is not installed.
        std::fs::write(scratch.join("built").join(BZIMAGE), [fake_bzimage(), b"more".to_vec()].concat()).unwrap();
        assert_eq!(install(&data, &scratch.join("built")).unwrap_err(), "bzImage does not match its sum in the manifest");
        // Nor an ELF vmlinux passed off as one, whatever its sum.
        built_with_bzimage(&scratch.join("built"), "2026.12.1", b"\x7fELF an x86_64 vmlinux");
        assert_eq!(install(&data, &scratch.join("built")).unwrap_err(), "bzImage is not a Linux bzImage");
        // Named but not there, where it is what boots: the missing file is
        // what is said.
        std::fs::remove_file(scratch.join("built").join(BZIMAGE)).unwrap();
        let missing = install_for(&data, &scratch.join("built"), false, true).unwrap_err();
        assert!(missing.starts_with(&format!("{}: ", scratch.join("built").join(BZIMAGE).display())), "{missing}");
        // Nor one in an arm64 image.
        let (mut arm, kernels) = built_with_bzimage(&scratch.join("built"), "2026.12.1", &fake_bzimage());
        arm.arch = "aarch64".into();
        std::fs::write(scratch.join("built").join("manifest.json"), serde_json::to_vec(&Written { manifest: &arm, kernels: &kernels }).unwrap()).unwrap();
        assert!(install(&data, &scratch.join("built")).unwrap_err().contains("only an x86_64 image"));
        // A bzImage gone from an installed image leaves it incomplete.
        make_writable(&dir);
        std::fs::remove_file(dir.join(BZIMAGE)).unwrap();
        assert_eq!(bzimage_beside(&dir.join("vmlinux")).unwrap_err(), INCOMPLETE);
        if this_arch() == "x86_64" {
            assert_eq!(find(&data).unwrap_err(), INCOMPLETE);
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// An x86_64 image's folder without the `bzImage` its manifest names (a
    /// copy made by hand for a machine that boots `vmlinux`): installed there,
    /// always the same way, and what is installed says what is there.
    #[test]
    fn a_missing_bzimage_is_left_out_only_where_nothing_boots_it() {
        let scratch = scratch("no-bzimage");
        let (data, from) = (scratch.join("data"), scratch.join("built"));
        let (manifest, _) = built_with_bzimage(&from, "2026.12.1", &fake_bzimage());
        std::fs::remove_file(from.join(BZIMAGE)).unwrap();
        // An Intel Mac boots nothing else: nothing is installed.
        assert!(install_for(&data, &from, false, true).is_err());
        assert!(!images_dir(&data).join("current").exists());
        for _ in 0..2 {
            let image = install_for(&data, &from, false, false).unwrap();
            assert_eq!((&image.manifest, image.bzimage()), (&manifest, None));
            let written = read_kernels(&image.dir).unwrap();
            assert_eq!(written, Kernels::default(), "what is not there is not named");
            if this_arch() == "x86_64" {
                assert_eq!(find_for(&data, false).unwrap(), image);
                assert_eq!(find_for(&data, true).unwrap_err(), NO_BZIMAGE);
            }
        }
        // There and wrong is refused all the same, whoever boots it.
        std::fs::write(from.join(BZIMAGE), b"not the one named").unwrap();
        for needs in [false, true] {
            assert_eq!(install_for(&data, &from, false, needs).unwrap_err(), "bzImage does not match its sum in the manifest");
        }
        // So is a file every machine needs that is not there.
        std::fs::remove_file(from.join(BZIMAGE)).unwrap();
        std::fs::remove_file(from.join("vmlinux")).unwrap();
        assert!(install_for(&data, &from, false, false).is_err());
        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn an_image_from_before_bzimages_still_installs_and_says_it_has_none() {
        let scratch = scratch("old");
        let data = scratch.join("data");
        let built_dir = scratch.join("built");
        built(&built_dir, "2026.11.1");
        // A manifest exactly as build.sh wrote it before bzImages, and one
        // naming a field no node knows yet: both read.
        let old = format!(
            r#"{{"version":"2026.11.1","kernel_sha256":"{}","rootfs_sha256":"{}","arch":"{}","kernel_format":"elf","cmdline":"console=hvc0","later":1}}"#,
            sha256_of(&built_dir.join("vmlinux")).unwrap(),
            sha256_of(&built_dir.join("rootfs.img")).unwrap(),
            this_arch()
        );
        std::fs::write(built_dir.join("manifest.json"), old).unwrap();
        let image = install(&data, &built_dir).unwrap();
        assert_eq!(image.bzimage(), None);
        assert_eq!(find_for(&data, false).unwrap().dir, image.dir);
        assert_eq!(bzimage_beside(&image.kernel()).unwrap_err(), NO_BZIMAGE);
        // What install writes for it names no bzImage either.
        let written: serde_json::Value = serde_json::from_slice(&std::fs::read(image.dir.join("manifest.json")).unwrap()).unwrap();
        assert!(written.get("bzimage_sha256").is_none(), "{written}");
        // A machine that boots no ELF kernel (an Intel Mac) has no image in
        // it; any other machine uses it as ever.
        assert_eq!(find_for(&data, false).unwrap().dir, image.dir);
        assert_eq!(find_for(&data, true).unwrap_err(), NO_BZIMAGE);
        // Once the installed image names a bzImage that is there, both do.
        make_writable(&image.dir);
        std::fs::write(image.dir.join(BZIMAGE), fake_bzimage()).unwrap();
        let kernels = Kernels { bzimage_sha256: Some(sha256_of(&image.dir.join(BZIMAGE)).unwrap()), ..Kernels::default() };
        std::fs::write(image.dir.join("manifest.json"), serde_json::to_vec(&Written { manifest: &image.manifest, kernels: &kernels }).unwrap()).unwrap();
        assert_eq!(find_for(&data, true).unwrap().bzimage(), Some(image.dir.join(BZIMAGE)));
        assert_eq!(find_for(&data, false).unwrap().bzimage(), Some(image.dir.join(BZIMAGE)));
        // Named but gone: incomplete on either.
        std::fs::remove_file(image.dir.join(BZIMAGE)).unwrap();
        assert_eq!(find_for(&data, true).unwrap_err(), INCOMPLETE);
        assert_eq!(find_for(&data, false).unwrap_err(), INCOMPLETE);
        // No manifest at all: incomplete, not a missing bzImage.
        assert_eq!(bzimage_beside(&scratch.join("nowhere").join("vmlinux")).unwrap_err(), INCOMPLETE);
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// A manifest from before `agent_protocol` still loads, and installed again
    /// names none; one that names it keeps it. Which of them a node asks a
    /// newer image for hangs on the agent, and on the node's own release.
    #[test]
    fn the_guest_agent_an_image_names_is_kept_and_an_image_naming_none_still_loads() {
        let scratch = scratch("agent");
        let install_with = |version: &str, agent: Option<u32>| {
            let (data, from) = (scratch.join("data"), scratch.join("built"));
            let manifest = built(&from, version);
            let kernels = Kernels { agent_protocol: agent, ..Kernels::default() };
            std::fs::write(from.join("manifest.json"), serde_json::to_vec(&Written { manifest: &manifest, kernels: &kernels }).unwrap()).unwrap();
            install_for(&data, &from, false, false).unwrap()
        };
        let node = Version::parse("0.3.0-redpill.2").unwrap();
        let older = Version::parse("0.3.0-redpill.1").unwrap();

        let legacy = install_with("0.3.0-redpill.2", None);
        assert!(!std::fs::read_to_string(legacy.dir.join("manifest.json")).unwrap().contains("agent_protocol"));
        assert_eq!(find_for(&scratch.join("data"), false).unwrap(), legacy);
        assert_eq!(legacy.agent_protocol(), 1);
        assert!(legacy.outdated(None) && legacy.outdated(Some(&node)), "its agent is too old whatever the node is");

        let now = install_with("0.3.0-redpill.2", Some(REQUIRED_AGENT_PROTOCOL));
        assert_eq!(read_kernels(&now.dir).unwrap().agent_protocol, Some(REQUIRED_AGENT_PROTOCOL));
        assert!(!now.outdated(None) && !now.outdated(Some(&node)) && !now.outdated(Some(&older)));
        assert!(now.outdated(Some(&Version::parse("0.3.0-redpill.10").unwrap())), "10 is after 2");

        // Built by hand, under a name no release has: never.
        assert!(!install_with("mine", None).outdated(Some(&node)));
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// An image installed pinned is never outdated, however old it and its agent
    /// are; any other install, of that very version too, takes the pin back.
    #[test]
    fn a_pinned_image_is_never_outdated_until_another_is_installed() {
        let scratch = scratch("pin");
        let (data, from) = (scratch.join("data"), scratch.join("built"));
        let node = Version::parse("0.3.0").unwrap();
        let install = |version: &str, pin: bool| {
            built(&from, version);
            put_in_use(&data, &from, false, false, pin).unwrap()
        };
        assert!(install("0.2.0", false).outdated(Some(&node)));
        assert!(!install("0.1.0", true).outdated(Some(&node)));
        // Kept on disk: as a node started again finds it.
        assert!(!find_for(&data, false).unwrap().outdated(Some(&node)));
        // One refused takes nothing back.
        std::fs::write(from.join("rootfs.img"), b"changed").unwrap();
        assert!(install_for(&data, &from, false, false).is_err());
        assert!(find_for(&data, false).unwrap().pinned());
        assert!(install("0.1.0", false).outdated(Some(&node)));
        install("0.1.0", true);
        assert!(install("0.2.0", false).outdated(Some(&node)));
        assert!(!images_dir(&data).join(PINNED).exists());
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// Only images go, whole: never the one in use, one kept, one just put in
    /// place, nor what is no image.
    #[test]
    fn images_nothing_uses_are_removed_and_nothing_else() {
        let scratch = scratch("prune");
        let (data, from) = (scratch.join("data"), scratch.join("built"));
        for version in ["0.1.0", "0.2.0", "0.3.0"] {
            built(&from, version);
            install_for(&data, &from, false, false).unwrap();
        }
        let root = images_dir(&data);
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::create_dir_all(root.join(".fetch-1")).unwrap();
        let names = || {
            let mut names: Vec<String> = std::fs::read_dir(&root).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        let now = std::time::SystemTime::now();
        assert!(prune_at(&data, &[], now).is_empty(), "each was put in place a moment ago");
        let later = now + SETTLED + std::time::Duration::from_secs(5);
        assert_eq!(prune_at(&data, &["0.2.0".into()], later), ["0.1.0"]);
        assert_eq!(names(), [".fetch-1", "0.2.0", "0.3.0", "current", "notes"]);
        // None in use: nothing says which may go.
        std::fs::rename(root.join("current"), root.join("aside")).unwrap();
        assert!(prune_at(&data, &[], later).is_empty());
        std::fs::rename(root.join("aside"), root.join("current")).unwrap();
        assert_eq!(prune_at(&data, &[], later), ["0.2.0"]);
        assert_eq!(find_for(&data, false).unwrap().manifest.version, "0.3.0");
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// `build.sh` names the agent this node needs: one moved without the other
    /// would leave every image it builds outdated, or an old one taken for good.
    #[test]
    fn the_image_built_names_the_guest_agent_this_node_needs() {
        let script = include_str!("../../vm/image/build.sh");
        assert!(script.contains(&format!("\n  \"agent_protocol\": {REQUIRED_AGENT_PROTOCOL},\n")), "build.sh's manifest names another");
    }

    #[test]
    fn a_bzimage_is_told_from_an_elf_vmlinux() {
        let scratch = scratch("magic");
        std::fs::create_dir_all(&scratch).unwrap();
        std::fs::write(scratch.join("bz"), fake_bzimage()).unwrap();
        std::fs::write(scratch.join("elf"), [b"\x7fELF".to_vec(), vec![0u8; 0x400]].concat()).unwrap();
        std::fs::write(scratch.join("short"), b"HdrS").unwrap();
        assert!(is_bzimage(&scratch.join("bz")));
        assert!(!is_bzimage(&scratch.join("elf")));
        assert!(!is_bzimage(&scratch.join("short")));
        assert!(!is_bzimage(&scratch.join("missing")));
        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn a_vms_folder_has_a_sparse_overlay_and_goes_whole() {
        let data = std::env::temp_dir().join(format!("pill-vm-inst-{}", uuid::Uuid::new_v4().simple()));
        let dir = prepare_instance(&data, "vm-1").unwrap();
        let overlay = std::fs::File::open(dir.join("overlay.img")).unwrap();
        assert_eq!(overlay.metadata().unwrap().len(), OVERLAY_BYTES);
        let taken = pill_platform::storage::allocated_bytes(&overlay).unwrap();
        assert!(taken < 1 << 20, "the overlay takes almost nothing on disk: {taken} bytes");
        drop(overlay);
        {
            use pill_platform::storage::{OsStorage, PrivateStorage};
            OsStorage.check_private(&dir.join("overlay.img")).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = || std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(), 0o700);
            // One there already is made so too.
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            prepare_instance(&data, "vm-1").unwrap();
            assert_eq!(mode(), 0o700);
        }
        remove_instance(&data, "vm-1").unwrap();
        assert!(!dir.exists());
        remove_instance(&data, "vm-1").unwrap();
        let _ = std::fs::remove_dir_all(&data);
    }
}
