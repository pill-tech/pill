//! The guest image every VM boots, and each VM's own folder.
//!
//! `<node data>/vm/images/<version>/` holds `vmlinux`, `rootfs.img`, an
//! optional `initrd.img`, on x86_64 an optional `bzImage` (the same kernel,
//! for Virtualization.framework on an Intel Mac) and `manifest.json`; the
//! image is read only and
//! shared by every VM. `<node data>/vm/images/current` names the version in
//! use, and `.pinned` one that a release's newer image never replaces by itself
//! ([`Image::pinned`]). Each VM has `<node data>/vm/instances/<id>/` with its sparse
//! copy-on-write `overlay.img` (formatted ahead in the warm pool or from the
//! image, `pool.rs`, else blank), its saved `state/` and its console log.
//!
//! What a VM is (whose, which folder it is given, its network) is not in there:
//! its VMM, confined as it is by whichever driver runs it, may write that folder. It is in `<node data>/vm/meta/<id>.json`,
//! which no VMM is let at ([`write_meta`], [`read_meta`]), and is read from nowhere
//! else.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use pill_platform::sealed_root::at::{self, Kind, OpenFile};
use pill_platform::storage::{OsStorage, PrivateStorage};
use pill_release::version::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::sockets::only_a_name;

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
    /// A VM's overlay, formatted and never booted, packed
    /// ([`super::pool::write_packed`]): for a machine that cannot format one
    /// itself. In the manifest rather than a file beside it, as a node from
    /// before it refuses an image with a file it does not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay_template: Option<String>,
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
    /// The formatted overlay it carries ([`Kernels::overlay_template`]).
    pub fn overlay_template(&self) -> Option<String> {
        read_kernels(&self.dir).ok()?.overlay_template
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

/// The folder in `<data>/vm/` of the VMs' own folders.
pub(super) const INSTANCES: &str = "instances";

pub fn instances_dir(data: &Path) -> PathBuf {
    data.join("vm").join(INSTANCES)
}

/// The folder in `<data>/vm/` of what each VM is.
pub(super) const META: &str = "meta";

/// Where what each VM is is kept: beside the VMs' own folders and in none of
/// them, out of reach of every VMM.
pub fn meta_dir(data: &Path) -> PathBuf {
    data.join("vm").join(META)
}

/// Where what VM `id` is is kept ([`super::Meta`]).
pub fn meta_path(data: &Path, id: &str) -> PathBuf {
    meta_dir(data).join(meta_name(id))
}

fn meta_name(id: &str) -> String {
    format!("{id}.json")
}

/// Where it is kept which processes VM `id`'s are (`pids`): beside what it is.
pub fn pids_path(data: &Path, id: &str) -> PathBuf {
    meta_dir(data).join(pids_name(id))
}

fn pids_name(id: &str) -> String {
    format!("{id}{PIDS}")
}

/// How the name of what [`pids_path`] says ends.
const PIDS: &str = ".pids";

/// `<data>/vm` held open: `None` where there is none. It may be a link: a person may keep it
/// on another disk. While that is away this is an error, for it says nothing of any VM, and
/// so it is where the disk is back a moment later: what is asked of the folder held open is
/// asked of that one disk, wherever it goes meanwhile.
pub(super) fn open_vm_dir(data: &Path) -> std::io::Result<Option<at::Dir>> {
    open_disk(&data.join("vm"))
}

/// [`open_vm_dir`], by where that folder is.
pub(super) fn open_disk(vm: &Path) -> std::io::Result<Option<at::Dir>> {
    match at::open_path(vm) {
        Err(err) if super::is_missing(&err) && super::is_a_link(vm) => Err(disk_away()),
        Err(err) if super::is_missing(&err) => Ok(None),
        opened => opened.map(Some),
    }
}

/// [`meta_dir`] held open, never through a link in its place: `None` where there
/// is none, and [`InvalidData`](std::io::ErrorKind::InvalidData) where it is a link
/// or no folder. An error too while the disk it is on is away ([`open_vm_dir`]), and no VM
/// is taken for gone.
fn open_meta_dir(data: &Path) -> std::io::Result<Option<at::Dir>> {
    let Some(vm) = open_vm_dir(data)? else { return Ok(None) };
    match at::open_dir(&vm, META.as_ref()) {
        Ok(dir) => Ok(Some(dir)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) if is_other_than(&vm, META, Kind::Dir) => Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "where what the VMs are is kept is a link, or no folder")),
        Err(err) => Err(err),
    }
}

fn disk_away() -> std::io::Error {
    std::io::Error::other("the disk the VMs are kept on is not there now")
}

/// Whether `name` in `dir` is there and is no `kind`. One that cannot be looked at
/// may well be.
fn is_other_than(dir: &at::Dir, name: &str, kind: Kind) -> bool {
    at::stat(dir, name.as_ref()).is_ok_and(|there| there.kind != kind)
}

fn no_plain_file(id: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, format!("what is kept of VM {id} is no plain file"))
}

/// What is kept of what VM `id` is. Never through a link, at the file or at its
/// folder: [`InvalidData`](std::io::ErrorKind::InvalidData) says one is there, or
/// something else that is no file, and `NotFound` that nothing is. Any other error
/// says nothing of the VM: it could not be read now.
pub fn read_meta(data: &Path, id: &str) -> std::io::Result<Vec<u8>> {
    only_a_name(id)?;
    let dir = open_meta_dir(data)?.ok_or(std::io::ErrorKind::NotFound)?;
    let name = meta_name(id);
    let mut file = match at::open_file(&dir, name.as_ref(), OpenFile::read().nonblocking()) {
        Err(_) if is_other_than(&dir, &name, Kind::File) => return Err(no_plain_file(id)),
        file => file?,
    };
    if at::fstat(&file)?.kind != Kind::File {
        return Err(no_plain_file(id));
    }
    let mut kept = Vec::new();
    file.read_to_end(&mut kept)?;
    Ok(kept)
}

/// Keeps `bytes` as what VM `id` is, whole or not at all: this user's alone, and
/// never through or over a link.
pub fn write_meta(data: &Path, id: &str, bytes: &[u8]) -> std::io::Result<()> {
    only_a_name(id)?;
    let dir = meta_dir(data);
    super::af_unix::private_dir(&dir)?;
    let held = open_meta_dir(data)?.ok_or(std::io::ErrorKind::NotFound)?;
    match at::stat(&held, meta_name(id).as_ref()) {
        Ok(there) if there.kind != Kind::File => return Err(no_plain_file(id)),
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    drop(held);
    let part = dir.join(format!(".{id}-{}{PART}", uuid::Uuid::new_v4().simple()));
    let written = OsStorage.create_file_private(&part).and_then(|mut file| file.write_all(bytes)).and_then(|()| OsStorage.replace_atomic(&part, &dir.join(meta_name(id))));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

/// How a file [`write_meta`] has yet to put in place ends.
const PART: &str = ".part";

/// Forgets what VM `id` is: it is no VM's from then on. Whatever is in its place
/// goes itself, a link too. Nothing there is fine.
fn remove_meta(data: &Path, id: &str) -> std::io::Result<()> {
    only_a_name(id)?;
    match open_meta_dir(data)? {
        Some(dir) => at::remove_tree_in(&dir, meta_name(id).as_ref()).and(at::remove_tree_in(&dir, pids_name(id).as_ref())),
        None => Ok(()),
    }
}

/// Whether nothing is kept of VM `id`: never told by where a link leads. One that
/// cannot be looked at may well be there.
pub(super) fn is_forgotten(data: &Path, id: &str) -> bool {
    match open_meta_dir(data) {
        Ok(Some(dir)) => at::stat(&dir, meta_name(id).as_ref()).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound),
        Ok(None) => true,
        Err(_) => false,
    }
}

/// The VMs it is kept of what they are, whether or not they have a folder.
pub(super) fn kept_ids(data: &Path) -> std::io::Result<Vec<String>> {
    let Some(dir) = open_meta_dir(data)? else { return Ok(Vec::new()) };
    let names = at::names(&dir)?;
    Ok(names.iter().filter_map(|name| name.to_str()?.strip_suffix(".json")).filter(|id| only_a_name(id).is_ok()).map(str::to_owned).collect())
}

/// Forgets what was kept of VMs with no folder any more, and what a write cut
/// short left. As a node starts, before it makes a VM, and only where the VMs'
/// folders could be listed: on a disk that is not there now, none would seem to be.
/// What is not named as either is left as it is.
pub(super) fn sweep_meta(data: &Path) {
    // Held throughout: what goes is in the folder looked through, and in no other.
    let listed = open_meta_dir(data).and_then(|dir| dir.map(|dir| at::names(&dir).map(|names| (names, dir))).transpose());
    let (names, dir) = match listed {
        Ok(Some(listed)) => listed,
        Ok(None) => return,
        Err(err) => return tracing::warn!(error = %err, "what is kept of the VMs could not be looked through"),
    };
    // One that cannot be looked at may well be there.
    let has_none = |id: &str| std::fs::symlink_metadata(instances_dir(data).join(id)).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
    for name in names.iter().filter_map(|name| name.to_str()) {
        let goes = if let Some(id) = name.strip_suffix(".json").filter(|id| only_a_name(id).is_ok()) {
            has_none(id)
        } else if let Some(id) = name.strip_suffix(PIDS).filter(|id| only_a_name(id).is_ok()) {
            // Whoever took its folder away need not have ended what ran there.
            has_none(id) && super::linux::reap_stale(data, id).is_some_and(|reaped| reaped.left == 0)
        } else {
            name.strip_prefix('.').and_then(|name| name.strip_suffix(PART)).is_some_and(|name| only_a_name(name).is_ok())
        };
        if goes && let Err(err) = at::remove_tree_in(&dir, name.as_ref()) {
            tracing::warn!(name, error = %err, "what was kept of a VM that is no more could not be removed");
        }
    }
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

/// How the name of each manifest field that is a file's sum ends
/// (`rootfs_sha256`). A new one must too: it is all that tells an older node
/// that the field names a file ([`manifest_to_install`]).
const SUM_FIELD: &str = "_sha256";

/// The manifest to install for the image in `from`: `known`, what this node
/// reads of it, and every other field as it is there, for the node to find once
/// it is updated to a release that reads it. Except the sum of a file this node
/// does not know: that file is not installed, and an installed manifest names
/// only what is.
fn manifest_to_install(from: &Path, known: &Written) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let as_map = |value| match value {
        serde_json::Value::Object(map) => Ok(map),
        _ => Err("the image's manifest is no JSON object".to_owned()),
    };
    let mut manifest = as_map(serde_json::to_value(known).map_err(|err| err.to_string())?)?;
    for (name, value) in as_map(read_json(from)?)? {
        if !name.ends_with(SUM_FIELD) {
            manifest.entry(name).or_insert(value);
        }
    }
    Ok(manifest)
}

/// A manifest as this node knows it: [`Manifest`] and [`Kernels`] in one.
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
    let written = manifest_to_install(from, &Written { manifest: &manifest, kernels: &kernels })?;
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

/// Where the overlay of a VM's folder came from ([`prepare_instance_from`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    /// Formatted ahead on this machine, from the warm pool.
    Pool,
    /// Formatted in the guest image ([`Image::overlay_template`]).
    Image,
    /// Made blank: the guest formats it.
    Blank,
    /// It was there already.
    Kept,
}

/// A VM's folder, with its overlay made if it has none yet.
pub fn prepare_instance(data: &Path, id: &str) -> std::io::Result<PathBuf> {
    prepare_instance_from(data, id, None).map(|(dir, _)| dir)
}

/// As [`prepare_instance`]; a new overlay is taken from `pool` when one is
/// ready there, else written from the one the image in use carries (formatted
/// already either way, so the guest skips formatting it), else made blank and
/// sparse. Which of them it was.
///
/// The folder is this user's alone: what a run is given is in its `tmp`, whose
/// own files the guest's user must read, whoever that is there.
pub fn prepare_instance_from(data: &Path, id: &str, pool: Option<&super::pool::OverlayPool>) -> std::io::Result<(PathBuf, Overlay)> {
    let dir = instances_dir(data).join(id);
    // (On Windows it takes the access list of the folder it is in, which is so
    // already, and to which a running VM's helper is let in.)
    #[cfg(unix)]
    super::af_unix::private_dir(&dir)?;
    std::fs::create_dir_all(dir.join("state"))?;
    std::fs::create_dir_all(dir.join("tmp"))?;
    let overlay = dir.join("overlay.img");
    if std::fs::symlink_metadata(&overlay).is_ok() {
        return Ok((dir, Overlay::Kept));
    }
    if pool.is_some_and(|pool| pool.take_into(&overlay)) {
        return Ok((dir, Overlay::Pool));
    }
    if let Some(packed) = find(data).ok().and_then(|image| image.overlay_template()) {
        match super::pool::write_packed(&packed, &overlay) {
            Ok(()) => return Ok((dir, Overlay::Image)),
            Err(why) => tracing::info!(why, "the guest image's formatted overlay could not be used: the VM formats its own"),
        }
    }
    let file = new_sparse_file(&overlay)?;
    if let Err(err) = file.set_len(OVERLAY_BYTES) {
        // Never left there short, to be taken for one made whole.
        drop(file);
        let _ = std::fs::remove_file(&overlay);
        return Err(err);
    }
    Ok((dir, Overlay::Blank))
}

/// A new file at `path` for a disk's blocks, before its length is set: owner
/// only, never over or through what is there, and taking on disk only what is
/// written of it (an error, and no file, where the disk cannot keep one so).
pub(super) fn new_sparse_file(path: &Path) -> std::io::Result<std::fs::File> {
    use pill_platform::storage::keep_sparse;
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
/// looks at it next. Nothing of one is gone while the disk it is on is away.
pub fn remove_instance(data: &Path, id: &str) -> std::io::Result<()> {
    only_a_name(id)?;
    let disowned = remove_meta(data, id);
    let dir = instances_dir(data).join(id);
    // A node from before `meta` kept it in here, and believes one it finds.
    let _ = std::fs::remove_file(dir.join("vm.json"));
    disowned.and(at::remove_tree(&dir))?;
    // (It may have gone since.)
    if super::is_away(&data.join("vm")) { Err(disk_away()) } else { Ok(()) }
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

    /// A node updated later finds all that the image it was given before said, but
    /// for a file it did not take; and what this node dropped stays dropped.
    #[test]
    fn what_a_newer_manifest_says_is_kept_as_an_older_node_installs_it() {
        let scratch = scratch("newer");
        let (data, from) = (scratch.join("data"), scratch.join("built"));
        let (manifest, _) = built_with_bzimage(&from, "2027.1.1", &fake_bzimage());
        std::fs::remove_file(from.join(BZIMAGE)).unwrap();
        let mut newer: serde_json::Value = read_json(&from).unwrap();
        newer["later"] = serde_json::json!({ "deep": [1, null, "two"] });
        newer["later_sha256"] = "00".into();
        std::fs::write(from.join("manifest.json"), serde_json::to_vec(&newer).unwrap()).unwrap();
        let image = install_for(&data, &from, false, false).unwrap();
        assert_eq!(image.manifest, manifest);
        for gone in ["later_sha256", "bzimage_sha256"] {
            newer.as_object_mut().unwrap().remove(gone).unwrap();
        }
        assert_eq!(read_json::<serde_json::Value>(&image.dir).unwrap(), newer);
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

    /// The formatted overlay an image carries is kept as it is installed and
    /// given to each new VM; one that cannot be used, or none, leaves it blank.
    #[test]
    fn a_new_vm_is_given_the_formatted_overlay_its_image_carries() {
        let scratch = scratch("template");
        let (data, from) = (scratch.join("data"), scratch.join("built"));
        let install_with = |overlay: Option<String>| {
            let manifest = built(&from, "1");
            let kernels = Kernels { overlay_template: overlay, ..Kernels::default() };
            std::fs::write(from.join("manifest.json"), serde_json::to_vec(&Written { manifest: &manifest, kernels: &kernels }).unwrap()).unwrap();
            install_for(&data, &from, false, false).unwrap()
        };
        let starts_with = |id: &str, most: usize| {
            let mut head = vec![0u8; most];
            std::fs::File::open(instances_dir(&data).join(id).join("overlay.img")).unwrap().read_exact(&mut head).unwrap();
            head
        };
        assert_eq!(install_with(None).overlay_template(), None);
        assert_eq!(prepare_instance_from(&data, "vm-none", None).unwrap().1, Overlay::Blank);
        let packed = super::super::pool::packed_for_tests();
        assert_eq!(install_with(Some(packed.clone())).overlay_template(), Some(packed));
        assert_eq!(prepare_instance_from(&data, "vm-formatted", None).unwrap().1, Overlay::Image);
        assert_eq!(starts_with("vm-formatted", 2048)[1024 + 0x38..][..2], [0x53, 0xEF]);
        // A VM that has its overlay keeps it.
        assert_eq!(prepare_instance_from(&data, "vm-none", None).unwrap().1, Overlay::Kept);
        assert_eq!(starts_with("vm-none", 2048), vec![0; 2048]);
        install_with(Some("not one".into()));
        assert_eq!(prepare_instance_from(&data, "vm-blank", None).unwrap().1, Overlay::Blank);
        assert_eq!(starts_with("vm-blank", 2048), vec![0; 2048]);
        let _ = std::fs::remove_dir_all(&scratch);
    }

    /// `build.sh` formats an overlay as large as this node makes one: any other
    /// would be refused, and every VM format its own.
    #[test]
    fn the_image_built_carries_an_overlay_of_this_nodes_size() {
        let script = include_str!("../../vm/image/build.sh");
        assert!(script.contains(&format!("\noverlay_gb={}\n", OVERLAY_BYTES >> 30)), "build.sh formats another size");
        assert!(script.contains("\n  \"overlay_template\": \"$overlay_template\",\n"), "build.sh's manifest does not carry it");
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
        OsStorage.check_private(&dir.join("overlay.img")).unwrap();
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
        write_meta(&data, "vm-1", b"{}").unwrap();
        std::fs::write(pids_path(&data, "vm-1"), "{}").unwrap();
        remove_instance(&data, "vm-1").unwrap();
        assert!(!dir.exists() && !meta_path(&data, "vm-1").exists() && !pids_path(&data, "vm-1").exists());
        remove_instance(&data, "vm-1").unwrap();
        let _ = std::fs::remove_dir_all(&data);
    }

    /// What a VM is is kept whole, owner only, with nothing left beside it, and
    /// under no name that leads out of its folder.
    #[test]
    fn what_a_vm_is_is_kept_whole_and_for_this_user_alone() {
        let data = scratch("meta");
        std::fs::create_dir_all(&data).unwrap();
        assert_eq!(read_meta(&data, "vm-1").unwrap_err().kind(), std::io::ErrorKind::NotFound);
        for bytes in [&b"first, and longer"[..], b"then"] {
            write_meta(&data, "vm-1", bytes).unwrap();
            assert_eq!(read_meta(&data, "vm-1").unwrap(), bytes);
        }
        OsStorage.check_private(&meta_dir(&data)).unwrap();
        OsStorage.check_private(&meta_path(&data, "vm-1")).unwrap();
        assert_eq!(std::fs::read_dir(meta_dir(&data)).unwrap().count(), 1);
        std::fs::write(data.join("vm").join("out.json"), b"kept").unwrap();
        for id in ["", ".", "..", "../out", "a/b", "a\\b", "vm.1"] {
            for refused in [read_meta(&data, id).map(drop), write_meta(&data, id, b"x"), remove_instance(&data, id)] {
                assert_eq!(refused.unwrap_err().kind(), std::io::ErrorKind::InvalidInput, "{id:?}");
            }
        }
        assert_eq!(std::fs::read(data.join("vm").join("out.json")).unwrap(), b"kept");
        // A folder in its place is neither read nor written over, and goes with the VM.
        std::fs::create_dir_all(meta_path(&data, "vm-2").join("in")).unwrap();
        assert_eq!(read_meta(&data, "vm-2").unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        assert!(write_meta(&data, "vm-2", b"x").is_err());
        remove_instance(&data, "vm-2").unwrap();
        assert!(!meta_path(&data, "vm-2").exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A link in the place of what is kept of a VM, or of the folder it is in, is
    /// neither read, written nor removed through.
    #[cfg(unix)]
    #[test]
    fn what_a_vm_is_is_never_reached_through_a_link() {
        use std::os::unix::fs::symlink;
        let data = scratch("meta-link");
        let elsewhere = data.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let theirs = elsewhere.join("vm-1.json");
        std::fs::write(&theirs, b"theirs").unwrap();
        std::fs::create_dir_all(meta_dir(&data)).unwrap();
        symlink(&theirs, meta_path(&data, "vm-1")).unwrap();
        assert_eq!(read_meta(&data, "vm-1").unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        assert!(!is_forgotten(&data, "vm-1") && write_meta(&data, "vm-1", b"x").is_err());
        remove_instance(&data, "vm-1").unwrap();
        assert!(std::fs::symlink_metadata(meta_path(&data, "vm-1")).is_err(), "the link itself goes");
        std::fs::remove_dir(meta_dir(&data)).unwrap();
        symlink(&elsewhere, meta_dir(&data)).unwrap();
        assert_eq!(read_meta(&data, "vm-1").unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        // Nor is it said that nothing is kept, of one the link leads to nothing of.
        assert!(!is_forgotten(&data, "vm-1") && !is_forgotten(&data, "vm-2") && write_meta(&data, "vm-1", b"x").is_err() && remove_instance(&data, "vm-1").is_err());
        sweep_meta(&data);
        assert_eq!(std::fs::read(&theirs).unwrap(), b"theirs");
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Which processes a VM's are is forgotten once it has no folder, and not before what
    /// still runs of it was ended.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_vm_with_no_folder_has_no_process_left() {
        use super::super::pids::{Proc, Record};
        let data = scratch("pids-sweep");
        std::fs::create_dir_all(instances_dir(&data).join("vm-here")).unwrap();
        let mut left = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let mut runs = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        for (id, of) in [("vm-gone", &left), ("vm-here", &runs)] {
            Record::naming(&pids_path(&data, id), &[Proc::of(of.id()).unwrap()], &[]);
        }
        sweep_meta(&data);
        let untouched = runs.try_wait().unwrap().is_none();
        let _ = runs.kill();
        let _ = runs.wait();
        assert!(left.wait().unwrap().code().is_none(), "killed");
        assert!(untouched && !pids_path(&data, "vm-gone").exists() && pids_path(&data, "vm-here").exists());
        let _ = std::fs::remove_dir_all(&data);
    }
}
