//! A guest image from a release: `pill-node vm image install --release`.
//!
//! The release's manifest is fetched with its signature and checked against
//! the root this build pins for the node's channel (the self-update's check:
//! channel, expiry, the maintainers' YubiKeys for `stable`, the Redpill key
//! for `redpill`), the image for this machine's architecture
//! (`pill-vm-image-v<ver>-linux-<arch>.tar.gz`, kind `vm-image`) is fetched,
//! checked whole against the manifest's SHA-256 and size before a byte of it
//! is unpacked, and installed: its files are checked again against the
//! image's own manifest.
//!
//! A packed image on disk installs the same way with its sum named
//! (`pill-node vm image install <file> --sha256 <sum>`).
//!
//! The node fetches one by itself too, when its Isolated VM is on, its
//! hypervisor is there and no image is (`VmManager::set_auto_fetch`), and
//! [`refresh`]es one that is there and behind the node.

use std::path::{Path, PathBuf};

use pill_release::manifest::Manifest;
use pill_release::root::Root;
use pill_release::trust::{Check, TrustState};
use pill_release::version::Version;

use super::image::{self, Image};

/// What a release names a guest image's artifact.
pub const KIND: &str = "vm-image";

pub const DEFAULT_BASE: &str = "https://releases.pill.dev";

/// What the node says it is when it fetches a release: the release server
/// counts its own nodes' fetches apart from people's downloads.
const USER_AGENT: &str = concat!("pill-node/", env!("PILL_STAMPED_VERSION"));

/// Where releases are fetched from: `PILL_RELEASE_BASE_URL`, else
/// `PILL_RELEASE_URL` (the hub's own setting), else [`DEFAULT_BASE`].
pub fn base_url() -> String {
    base_url_from(|name| std::env::var(name).ok())
}

fn base_url_from(var: impl Fn(&str) -> Option<String>) -> String {
    ["PILL_RELEASE_BASE_URL", "PILL_RELEASE_URL"]
        .iter()
        .filter_map(|name| var(name))
        .map(|v| v.trim().to_owned())
        .find(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_BASE.to_owned())
}

/// The image artifact for `arch` in a release's manifest.
pub fn artifact_for<'a>(manifest: &'a Manifest, arch: &str) -> Option<&'a pill_release::manifest::Artifact> {
    manifest.artifacts.iter().find(|a| a.kind == KIND && a.os == "linux" && a.arch == arch)
}

async fn get(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let response = client.get(url).send().await.map_err(|err| format!("{url}: {err}"))?;
    if !response.status().is_success() {
        return Err(format!("{url}: {}", response.status()));
    }
    response.bytes().await.map(|b| b.to_vec()).map_err(|err| format!("{url}: {err}"))
}

/// Fetches, checks and installs the guest image of a release: `version`, or
/// the channel's current one. Never one older than the image installed now,
/// unless `allow_downgrade` (the member asked for that release by name): it is
/// pinned then, so that the node does not put a newer one back by itself.
/// Checked against the root this build pins for `channel`, so a node with
/// no trust state saved yet takes its own channel's releases (a `redpill`
/// node's are signed by the Redpill key, never the stable one).
pub async fn from_release(data: &Path, base: &str, channel: &str, version: Option<&str>, allow_downgrade: bool) -> Result<Image, String> {
    let pinned = pill_release::keys::pinned_root_for(channel).map_err(|err| err.to_string())?;
    from_release_trusting(data, base, channel, version, allow_downgrade, &pinned).await
}

/// [`from_release`] with `pinned` standing in for `channel`'s pinned root:
/// what the tests sign for.
pub async fn from_release_trusting(data: &Path, base: &str, channel: &str, version: Option<&str>, allow_downgrade: bool, pinned: &Root) -> Result<Image, String> {
    let client = client()?;
    let installed_now = image::find(data).ok().map(|image| image.manifest.version.trim_start_matches('v').to_owned());
    let manifest = checked_manifest(&client, data, base, channel, version, installed_now.as_deref(), allow_downgrade, pinned).await?;
    let artifact = artifact_for(&manifest, image::this_arch()).ok_or_else(|| format!("release {} has no guest image for {}", manifest.version, image::this_arch()))?;
    let put = if allow_downgrade && version.is_some() { Put::Pinned } else { Put::Plain };
    install_artifact(&client, data, &manifest.version, artifact, put).await
}

/// How a downloaded image is put in use.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Put {
    Plain,
    /// Kept until another is installed ([`Image::pinned`]).
    Pinned,
    /// In the place of one that works, by the node itself ([`may_replace`]).
    Replacing,
}

/// Whether the image unpacked in `dir`, release `release`'s, may take the place
/// of the one in use: this machine boots it, it is no step back, and the one in
/// use is still one to replace (another may have been installed by hand, or
/// pinned, while this one was downloaded).
fn may_replace(data: &Path, dir: &Path, release: &str) -> Result<(), String> {
    image::boots_here(dir).map_err(|why| format!("release {release}'s guest image is of no use here: {why}"))?;
    let installed = image::find(data)?;
    if installed.pinned() || !newer_than_installed(data, release)? {
        return Err(format!("another guest image was installed while release {release}'s was downloaded"));
    }
    let (its, now) = (image::at(dir)?.agent_protocol(), installed.agent_protocol());
    if its < now {
        return Err(format!("release {release}'s guest image has an older guest agent ({its}) than the one installed ({now})"));
    }
    Ok(())
}

/// What [`refresh`] came to.
#[derive(Debug)]
pub enum Refreshed {
    /// The channel's newer image is the one in use now.
    Installed(Image),
    /// The channel's release (its version) is no newer than the image in use.
    NotNewer(String),
    /// The channel's release (its version) is newer and ships no guest image
    /// for this machine (`pill-redpill-release --skip-vm-image`).
    NoImage(String),
}

/// Puts the channel's guest image in the place of the older one in use, if it
/// has a newer one: its manifest alone is asked for first, and nothing more is
/// downloaded otherwise. The image in use stays so until the newer one is
/// checked whole, is known to boot here and is in place; a failure anywhere
/// leaves it as it was. `pinned`: as [`from_release_trusting`]'s (None: the
/// root this build pins).
pub async fn refresh(data: &Path, base: &str, channel: &str, pinned: Option<&Root>) -> Result<Refreshed, String> {
    let own;
    let pinned = match pinned {
        Some(pinned) => pinned,
        None => {
            own = pill_release::keys::pinned_root_for(channel).map_err(|err| err.to_string())?;
            &own
        }
    };
    let client = client()?;
    // An older release than the image is no error here (the node may well be
    // ahead of its channel's image), so the two are compared below instead.
    let manifest = checked_manifest(&client, data, base, channel, None, None, false, pinned).await?;
    if !newer_than_installed(data, &manifest.version)? {
        return Ok(Refreshed::NotNewer(manifest.version));
    }
    let Some(artifact) = artifact_for(&manifest, image::this_arch()) else { return Ok(Refreshed::NoImage(manifest.version)) };
    install_artifact(&client, data, &manifest.version, artifact, Put::Replacing).await.map(Refreshed::Installed)
}

/// Whether `release` is newer than the image in use.
fn newer_than_installed(data: &Path, release: &str) -> Result<bool, String> {
    let read = |version: &str| Version::parse(version).map_err(|err| err.to_string());
    Ok(read(release)? > read(&image::find(data)?.manifest.version)?)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().user_agent(USER_AGENT).connect_timeout(std::time::Duration::from_secs(20)).timeout(std::time::Duration::from_secs(1800)).build().map_err(|err| err.to_string())
}

/// The manifest of release `version`, or of the channel's current one, once
/// its signature and what it says of itself check: never one older than
/// `current`, unless `allow_downgrade`.
#[allow(clippy::too_many_arguments)]
async fn checked_manifest(client: &reqwest::Client, data: &Path, base: &str, channel: &str, version: Option<&str>, current: Option<&str>, allow_downgrade: bool, pinned: &Root) -> Result<Manifest, String> {
    let base = base.trim_end_matches('/');
    let at = match version {
        Some(v) => format!("{base}/v{}/manifest.json", v.trim_start_matches('v')),
        None => format!("{base}/channels/{channel}.json"),
    };
    let bytes = get(client, &at).await?;
    let sig = get(client, &format!("{at}.sig")).await?;
    let sigs: Vec<String> = pill_release::split_signatures(&String::from_utf8_lossy(&sig)).into_iter().map(str::to_owned).collect();
    // The node's own trust state, read, never moved on by an image: its
    // channel's root reconciled with that channel's pin, as the
    // self-update's is.
    let trust = TrustState::load_channel_with(&data.join(crate::update::TRUST_FILE), channel, pinned).map_err(|err| err.to_string())?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    trust.verify(&bytes, &sigs, &Check { channel, now, current, allow_downgrade }).map_err(|err| format!("the release's manifest: {err}"))
}

/// Downloads release `version`'s guest image, checks it against its manifest
/// and installs it as `put` says.
async fn install_artifact(client: &reqwest::Client, data: &Path, version: &str, artifact: &pill_release::manifest::Artifact, put: Put) -> Result<Image, String> {
    let staging = image::images_dir(data).join(format!(".fetch-{}", std::process::id()));
    // What touches the disk at length (making the folder, the image's sum,
    // its unpacking and install, a GiB root among them) runs off the
    // runtime's workers: the node's heartbeats and streams go on meanwhile.
    {
        let staging = staging.clone();
        blocking(move || {
            let _ = std::fs::remove_dir_all(&staging);
            std::fs::create_dir_all(&staging).map_err(|err| err.to_string())
        })
        .await??;
    }
    let packed = staging.join(&artifact.name);
    let mut last = String::new();
    let mut fetched = false;
    for url in std::iter::once(&artifact.url).chain(artifact.mirrors.iter()) {
        match download(client, url, &packed, artifact.size).await {
            Ok(()) => {
                fetched = true;
                break;
            }
            Err(why) => last = why,
        }
    }
    let (data, release, artifact) = (data.to_path_buf(), version.to_owned(), artifact.clone());
    blocking(move || {
        let installed = if fetched {
            pill_release::verify_file(&packed, &artifact)
                .map_err(|err| err.to_string())
                .and_then(|()| unpack(&packed, &staging, Some(&release)))
                .and_then(|dir| {
                    if put == Put::Replacing {
                        may_replace(&data, &dir, &release)?;
                    }
                    if put == Put::Pinned { image::install_pinned(&data, &dir) } else { image::install_from(&data, &dir, true) }
                })
        } else {
            Err(format!("the guest image could not be fetched: {last}"))
        };
        let _ = std::fs::remove_dir_all(&staging);
        installed
    })
    .await?
}

/// `work` on a thread of its own, off the runtime's workers.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|err| format!("installing the guest image stopped: {err}"))
}

/// How long an install's `.<version>.part` may stand untouched before a
/// sweep takes it for one a stopped node left.
const PART_STALE: std::time::Duration = std::time::Duration::from_secs(3600);

/// Removes what an interrupted fetch or install left in the images folder:
/// a `.fetch-<pid>` or `.unpack-<pid>` folder whose process is gone (a
/// node restarted mid-download, a CLI stopped mid-unpack), and a
/// `.<version>.part` or `.current.part` untouched for an hour. A live
/// process's own staging (another `pill-node vm image install` now, or this
/// process's) is left alone. Run before each fetch and when the manager
/// starts.
pub fn sweep_staging(data: &Path) {
    sweep_staging_at(data, std::time::SystemTime::now(), process_alive);
}

fn sweep_staging_at(data: &Path, now: std::time::SystemTime, alive: impl Fn(u32) -> bool) {
    let root = image::images_dir(data);
    let Ok(entries) = std::fs::read_dir(&root) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
        let stale = if let Some(pid) = name.strip_prefix(".fetch-").or_else(|| name.strip_prefix(".unpack-")) {
            // A name that is no pid was never one of ours to keep.
            pid.parse::<u32>().ok().is_none_or(|pid| pid != std::process::id() && !alive(pid))
        } else if name.starts_with('.') && name.ends_with(".part") {
            meta.modified().ok().and_then(|at| now.duration_since(at).ok()).is_some_and(|age| age >= PART_STALE)
        } else {
            false
        };
        if !stale {
            continue;
        }
        let removed = if meta.is_dir() {
            // An install's part holds read-only files.
            image::make_writable(&entry.path());
            std::fs::remove_dir_all(entry.path())
        } else {
            std::fs::remove_file(entry.path())
        };
        match removed {
            Ok(()) => tracing::info!(left = name, "removed what an interrupted guest image fetch left"),
            Err(err) => tracing::debug!(left = name, error = %err, "what an interrupted guest image fetch left could not be removed"),
        }
    }
}

/// Whether process `pid` is running (on a system where that cannot be
/// asked, it is taken to be).
fn process_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
        if pid <= 0 {
            return false;
        }
        // SAFETY: signal 0 checks the process only; nothing is sent.
        unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        true
    }
}

async fn download(client: &reqwest::Client, url: &str, dest: &Path, most: u64) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let mut response = client.get(url).send().await.map_err(|err| format!("{url}: {err}"))?;
    if !response.status().is_success() {
        return Err(format!("{url}: {}", response.status()));
    }
    let mut file = tokio::fs::File::create(dest).await.map_err(|err| format!("{}: {err}", dest.display()))?;
    let mut total = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(|err| format!("{url}: {err}"))? {
        total += chunk.len() as u64;
        if total > most {
            return Err(format!("{url}: more than the manifest's {most} bytes"));
        }
        file.write_all(&chunk).await.map_err(|err| err.to_string())?;
    }
    file.sync_all().await.map_err(|err| err.to_string())
}

/// Installs a packed image (`.tar.gz`) whose sum is `sha256`.
pub fn install_file(data: &Path, packed: &Path, sha256: &str) -> Result<Image, String> {
    let got = image::sha256_of(packed).map_err(|err| format!("{}: {err}", packed.display()))?;
    if !got.eq_ignore_ascii_case(sha256.trim_start_matches("sha256:")) {
        return Err(format!("{} has sum {got}, not {sha256}", packed.display()));
    }
    let staging = image::images_dir(data).join(format!(".unpack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|err| err.to_string())?;
    let installed = install_packed(data, packed, &staging, None);
    let _ = std::fs::remove_dir_all(&staging);
    installed
}

/// The files a packed image holds, and nothing else.
const FILES: &[&str] = &["manifest.json", "vmlinux", "bzImage", "rootfs.img", "initrd.img", "kernel-source.json", "rootfs-source.json"];

/// Unpacks a checked image into `staging` ([`unpack`]) and installs it.
fn install_packed(data: &Path, packed: &Path, staging: &Path, release: Option<&str>) -> Result<Image, String> {
    image::install_from(data, &unpack(packed, staging, release)?, true)
}

/// Unpacks a checked image into a folder in `staging` (in the images folder,
/// so its files move rather than copy when it is installed): only if it says
/// it is `release`'s, when one is named.
fn unpack(packed: &Path, staging: &Path, release: Option<&str>) -> Result<PathBuf, String> {
    let dir = staging.join("image");
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let file = std::fs::File::open(packed).map_err(|err| err.to_string())?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in archive.entries().map_err(|err| format!("the image: {err}"))? {
        let mut entry = entry.map_err(|err| format!("the image: {err}"))?;
        let path: PathBuf = entry.path().map_err(|err| format!("the image: {err}"))?.into_owned();
        let name = path.to_string_lossy().trim_start_matches("./").to_owned();
        if name.is_empty() || name == "." {
            continue;
        }
        // Plain files of known names only: nothing is written outside.
        if !FILES.contains(&name.as_str()) || !entry.header().entry_type().is_file() && !entry.header().entry_type().is_gnu_sparse() {
            return Err(format!("the image holds {name:?}, which an image does not"));
        }
        write_sparse(&mut entry, &dir.join(&name)).map_err(|err| format!("unpacking {name}: {err}"))?;
    }
    if let Some(release) = release {
        let said: image::Manifest = std::fs::read(dir.join("manifest.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| "the image has no manifest".to_owned())?;
        if said.version.trim_start_matches('v') != release.trim_start_matches('v') {
            return Err(format!("the guest image says it is {}, not release {release}'s", said.version));
        }
    }
    Ok(dir)
}

/// Writes what `from` reads into a new file at `to`, every whole block of
/// zeros skipped rather than written: the file is sparse whatever the
/// archive was (a GNU sparse entry reads its holes as zeros; a plain ustar
/// one, as macOS's tar writes, holds them as bytes), so a 1 GiB root of a
/// few dozen MB in use takes that on disk. Its bytes, and so its sum, are
/// the same either way.
fn write_sparse(from: &mut impl std::io::Read, to: &Path) -> std::io::Result<u64> {
    use std::io::{Seek, SeekFrom, Write};
    const BLOCK: usize = 4096;
    let mut file = std::fs::File::create(to)?;
    let mut buf = vec![0u8; 64 * BLOCK];
    let mut len = 0u64;
    loop {
        // The buffer filled whole (but at the end): its blocks stay the
        // file's blocks.
        let mut n = 0;
        while n < buf.len() {
            match from.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(got) => n += got,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        if n == 0 {
            break;
        }
        for block in buf[..n].chunks(BLOCK) {
            if block.iter().all(|&b| b == 0) {
                file.seek(SeekFrom::Current(block.len() as i64))?;
            } else {
                file.write_all(block)?;
            }
        }
        len += n as u64;
        if n < buf.len() {
            break;
        }
    }
    // A file that ends in zeros ends where its bytes do.
    file.set_len(len)?;
    file.sync_all()?;
    Ok(len)
}

/// A release server for tests: signed manifests and packed images served
/// over HTTP on 127.0.0.1, never `releases.pill.dev`.
#[cfg(test)]
pub(crate) mod testing {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use pill_release::manifest::{Artifact, Manifest, ProtocolRange};

    use super::super::image;

    /// Each request's path and `User-Agent` (if it sent one), in order.
    type Agents = Arc<Mutex<Vec<(String, Option<String>)>>>;

    /// Files served by path, which may be put after the server started.
    #[derive(Clone)]
    pub struct Server {
        pub base: String,
        files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
        /// The paths asked for, in order.
        pub asked: Arc<Mutex<Vec<String>>>,
        agents: Agents,
    }

    impl Server {
        pub async fn start() -> Self {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let server = Server { base, files: Arc::default(), asked: Arc::default(), agents: Arc::default() };
            let (files, asked, agents) = (server.files.clone(), server.asked.clone(), server.agents.clone());
            tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = listener.accept().await else { return };
                    let (files, asked, agents) = (files.clone(), asked.clone(), agents.clone());
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 4096];
                        let n = stream.read(&mut buf).await.unwrap_or(0);
                        let head = String::from_utf8_lossy(&buf[..n]).to_string();
                        let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                        asked.lock().unwrap().push(path.clone());
                        let agent = head.lines().skip(1).take_while(|line| !line.is_empty()).find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.trim().eq_ignore_ascii_case("user-agent").then(|| value.trim().to_owned())
                        });
                        agents.lock().unwrap().push((path.clone(), agent));
                        let body = files.lock().unwrap().get(&path).cloned();
                        let reply = match body {
                            Some(body) => [format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).into_bytes(), body].concat(),
                            None => b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_vec(),
                        };
                        let _ = stream.write_all(&reply).await;
                    });
                }
            });
            server
        }

        pub fn put(&self, path: &str, body: Vec<u8>) {
            self.files.lock().unwrap().insert(path.to_owned(), body);
        }

        /// What is served at `path` (empty: nothing).
        pub fn files_at(&self, path: &str) -> Vec<u8> {
            self.files.lock().unwrap().get(path).cloned().unwrap_or_default()
        }

        pub fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }

        /// Each request's path and `User-Agent`, in order.
        pub fn agents(&self) -> Vec<(String, Option<String>)> {
            self.agents.lock().unwrap().clone()
        }
    }

    /// A packed image of `version` for this machine, made in `at`, with
    /// `extra` entries added.
    pub fn packed(at: &Path, version: &str, extra: impl FnOnce(&mut tar::Builder<flate2::write::GzEncoder<std::fs::File>>)) -> PathBuf {
        packed_for(at, version, image::this_arch(), extra)
    }

    /// [`packed`], its manifest saying it is built for `arch`.
    pub fn packed_for(at: &Path, version: &str, arch: &str, extra: impl FnOnce(&mut tar::Builder<flate2::write::GzEncoder<std::fs::File>>)) -> PathBuf {
        packed_with(at, version, arch, Some(image::REQUIRED_AGENT_PROTOCOL), extra)
    }

    /// [`packed_for`], its manifest naming the guest agent `agent` (None: as
    /// an image from before they named one).
    pub fn packed_with(at: &Path, version: &str, arch: &str, agent: Option<u32>, extra: impl FnOnce(&mut tar::Builder<flate2::write::GzEncoder<std::fs::File>>)) -> PathBuf {
        let built = at.join(format!("built-{version}"));
        std::fs::create_dir_all(&built).unwrap();
        std::fs::write(built.join("vmlinux"), b"kernel").unwrap();
        std::fs::write(built.join("rootfs.img"), b"rootfs").unwrap();
        let mut manifest = serde_json::json!({
            "version": version,
            "kernel_sha256": image::sha256_of(&built.join("vmlinux")).unwrap(),
            "rootfs_sha256": image::sha256_of(&built.join("rootfs.img")).unwrap(),
            "arch": arch,
            "cmdline": "console=hvc0",
            // What a launcher is made for: nothing is fetched beside it.
            "harnesses": ["claude", "codex"],
        });
        if let Some(agent) = agent {
            manifest["agent_protocol"] = agent.into();
        }
        let mut names = vec!["manifest.json", "vmlinux", "rootfs.img"];
        // What an Intel Mac boots: a bzImage, named in an x86_64 image's
        // manifest.
        if arch == "x86_64" {
            let mut bz = vec![0u8; 0x400];
            bz[0x202..0x206].copy_from_slice(b"HdrS");
            std::fs::write(built.join(image::BZIMAGE), &bz).unwrap();
            manifest["bzimage_sha256"] = serde_json::json!(image::sha256_of(&built.join(image::BZIMAGE)).unwrap());
            names.push(image::BZIMAGE);
        }
        std::fs::write(built.join("manifest.json"), manifest.to_string()).unwrap();
        let out = at.join(format!("image-{version}.tar.gz"));
        let file = std::fs::File::create(&out).unwrap();
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::fast()));
        for name in names {
            tar.append_path_with_name(built.join(name), name).unwrap();
        }
        extra(&mut tar);
        tar.into_inner().unwrap().finish().unwrap();
        out
    }

    /// Publishes release `version` of `channel` on `server`, its guest image
    /// for this machine made in `at`, its manifest signed by the test key
    /// `key` (`pill_release::keys::test::by_name`): as the channel's current
    /// release and under `/v<version>/`.
    pub fn publish(server: &Server, at: &Path, channel: &str, version: &str, key: &str) {
        publish_built_for(server, at, channel, version, key, image::this_arch());
    }

    /// [`publish`], the image in it built for `arch` (the release still
    /// names it this machine's): one that installs and is of no use here.
    pub fn publish_built_for(server: &Server, at: &Path, channel: &str, version: &str, key: &str, arch: &str) {
        let key = pill_release::keys::test::by_name(key).expect("a test key");
        publish_signed(server, at, channel, version, arch, |manifest| pill_release::sshsig::sign_ed25519(&key, manifest, pill_release::MANIFEST_NAMESPACE));
    }

    /// [`publish_built_for`], the manifest's `.sig` file whatever `sign`
    /// makes of its bytes.
    pub fn publish_signed(server: &Server, at: &Path, channel: &str, version: &str, arch: &str, sign: impl FnOnce(&[u8]) -> String) {
        publish_packed(server, channel, version, &packed_for(at, version, arch, |_| {}), sign);
    }

    /// [`publish`], the image's manifest naming the guest agent `agent`.
    #[cfg(unix)]
    pub fn publish_with_agent(server: &Server, at: &Path, channel: &str, version: &str, key: &str, agent: Option<u32>) {
        let key = pill_release::keys::test::by_name(key).expect("a test key");
        let packed = packed_with(at, version, image::this_arch(), agent, |_| {});
        publish_packed(server, channel, version, &packed, |manifest| pill_release::sshsig::sign_ed25519(&key, manifest, pill_release::MANIFEST_NAMESPACE));
    }

    fn publish_packed(server: &Server, channel: &str, version: &str, packed: &Path, sign: impl FnOnce(&[u8]) -> String) {
        let bytes = std::fs::read(packed).unwrap();
        let name = format!("pill-vm-image-v{version}-linux-{}.tar.gz", image::this_arch());
        let artifact = Artifact {
            name: name.clone(),
            os: "linux".into(),
            arch: image::this_arch().into(),
            kind: super::KIND.into(),
            sha256: image::sha256_of(packed).unwrap(),
            size: bytes.len() as u64,
            url: format!("{}/v{version}/{name}", server.base),
            mirrors: Vec::new(),
        };
        publish_manifest(server, channel, version, vec![artifact], sign);
        server.put(&format!("/v{version}/{name}"), bytes);
    }

    /// Publishes release `version` of `channel` with no guest image, as
    /// `pill-redpill-release --skip-vm-image` does, signed by test key `key`.
    #[cfg(unix)]
    pub fn publish_without_image(server: &Server, channel: &str, version: &str, key: &str) {
        let key = pill_release::keys::test::by_name(key).expect("a test key");
        let node = Artifact {
            name: format!("pill-node-v{version}"),
            os: "linux".into(),
            arch: image::this_arch().into(),
            kind: "node".into(),
            sha256: "0".repeat(64),
            size: 1,
            url: format!("{}/v{version}/pill-node", server.base),
            mirrors: Vec::new(),
        };
        publish_manifest(server, channel, version, vec![node], |manifest| pill_release::sshsig::sign_ed25519(&key, manifest, pill_release::MANIFEST_NAMESPACE));
    }

    fn publish_manifest(server: &Server, channel: &str, version: &str, artifacts: Vec<Artifact>, sign: impl FnOnce(&[u8]) -> String) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let manifest = Manifest {
            schema: 1,
            channel: channel.into(),
            version: version.into(),
            manifest_seq: 1,
            published_at: now,
            expires_at: now + 86_400,
            root_version: pill_release::keys::pinned_root_for(channel).unwrap().root_version,
            commit: "test".into(),
            protocol_range: ProtocolRange { min: 1, max: 1 },
            min_node_version: "0.1.0".into(),
            min_native_version: None,
            schema_version: 0,
            notes: String::new(),
            interrupts_threads: None,
            node_version: String::new(),
            artifacts,
        }
        .render();
        let sig = sign(manifest.as_bytes());
        for at in [format!("/channels/{channel}.json"), format!("/v{version}/manifest.json")] {
            server.put(&at, manifest.clone().into_bytes());
            server.put(&format!("{at}.sig"), sig.clone().into_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stable release signed on a YubiKey in a browser (WebAuthn): its
    /// image is taken as an `ssh-keygen` one's is, alone or beside another
    /// signature, and only as it was signed.
    #[tokio::test]
    async fn a_release_signed_in_a_browser_gives_its_image() {
        use pill_release::keys::test;
        use pill_release::webauthn::sign_webauthn_for_tests;
        const SITE: &str = "release-sign.pill.dev";
        let at = scratch();
        let mut root = test::root();
        root.test = false;
        root.keys = vec![pill_release::RootKey { id: "yubikey-ipad".into(), key: test::webauthn_line(&test::webauthn_primary(), SITE), require_uv: true }];
        let sign = |flags: u8, high_s: bool| move |manifest: &[u8]| sign_webauthn_for_tests(&test::webauthn_primary(), SITE, flags, manifest, pill_release::MANIFEST_NAMESPACE, high_s).to_armored();
        type Sign = Box<dyn FnOnce(&[u8]) -> String>;
        let cases: Vec<(&str, Sign, bool)> = vec![
            ("low", Box::new(sign(5, false)), true),
            ("high", Box::new(sign(5, true)), true),
            ("beside", Box::new(move |m| pill_release::sshsig::sign_ed25519(&test::primary(), m, pill_release::MANIFEST_NAMESPACE) + &sign(5, true)(m)), true),
            ("no-pin", Box::new(sign(1, false)), false),
            ("crlf", Box::new(move |m| sign(5, false)(m).replace('\n', "\r\n")), false),
            ("ssh-alone", Box::new(|m| pill_release::sshsig::sign_ed25519(&test::primary(), m, pill_release::MANIFEST_NAMESPACE)), false),
        ];
        for (name, sign, taken) in cases {
            let (server, data) = (Server::start().await, at.join(format!("data-{name}")));
            super::testing::publish_signed(&server, &at.join(name), "stable", "0.2.0", image::this_arch(), sign);
            let got = from_release_trusting(&data, &server.base, "stable", None, false, &root).await;
            match got {
                Ok(image) => assert!(taken && image.manifest.version == "0.2.0", "{name}"),
                Err(err) => assert!(!taken && err.starts_with("the release's manifest"), "{name}: {err}"),
            }
            assert_eq!(image::find_for(&data, false).is_ok(), taken, "{name}");
        }
        let _ = std::fs::remove_dir_all(&at);
    }

    /// Serves `files` (path, body) over HTTP on 127.0.0.1 until dropped.
    async fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let files = std::sync::Arc::new(files);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let files = files.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let reply = match files.iter().find(|(p, _)| *p == path) {
                        Some((_, body)) => [format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).into_bytes(), body.clone()].concat(),
                        None => b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_vec(),
                    };
                    let _ = stream.write_all(&reply).await;
                });
            }
        });
        at
    }

    fn scratch() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-fetch-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    use super::testing::{Server, packed, publish};

    #[tokio::test]
    async fn a_release_whose_signature_does_not_check_installs_nothing() {
        let data = scratch();
        let manifest = br#"{"version":"9.9.9","channel":"stable","artifacts":[]}"#.to_vec();
        let base = serve(vec![("/channels/stable.json", manifest), ("/channels/stable.json.sig", b"-----BEGIN SSH SIGNATURE-----\nAAAA\n-----END SSH SIGNATURE-----\n".to_vec())]).await;
        let err = from_release(&data, &base, "stable", None, false).await.unwrap_err();
        assert!(err.starts_with("the release's manifest"), "{err}");
        assert!(image::find(&data).is_err());
        // And a channel with no root of its own: refused before anything is
        // asked of the server.
        let err = from_release(&data, &base, "beta", None, false).await.unwrap_err();
        assert!(err.contains("no release root is pinned for the `beta` channel"), "{err}");
        // And no manifest at all.
        let empty = Server::start().await;
        let err = from_release(&data, &empty.base, "redpill", None, false).await.unwrap_err();
        assert!(err.contains("404"), "{err}");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_release_base_is_the_nodes_setting_else_the_default() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned());
        assert_eq!(base_url_from(vars(&[])), DEFAULT_BASE);
        assert_eq!(base_url_from(vars(&[("PILL_RELEASE_BASE_URL", " ")])), DEFAULT_BASE);
        assert_eq!(base_url_from(vars(&[("PILL_RELEASE_URL", "https://mirror.example")])), "https://mirror.example");
        assert_eq!(base_url_from(vars(&[("PILL_RELEASE_BASE_URL", "http://127.0.0.1:9"), ("PILL_RELEASE_URL", "https://mirror.example")])), "http://127.0.0.1:9");
    }

    /// A fresh `redpill` node (no trust state saved yet) takes its own
    /// channel's guest image, signed by the Redpill key; one signed by the
    /// stable keys, or of another channel, it refuses.
    #[tokio::test]
    async fn a_fresh_redpill_node_takes_its_channels_image_and_no_other_keys() {
        let at = scratch();
        let data = at.join("data");
        std::fs::create_dir_all(&data).unwrap();
        assert!(!data.join(crate::update::TRUST_FILE).exists());
        let redpill = pill_release::keys::test::fixture_root_for("redpill").unwrap();
        // Signed by the stable channel's keys: not the Redpill root's.
        let server = Server::start().await;
        publish(&server, &at.join("a"), "redpill", "0.2.0-redpill.1", "primary");
        let err = from_release_trusting(&data, &server.base, "redpill", None, false, &redpill).await.unwrap_err();
        assert!(err.starts_with("the release's manifest"), "{err}");
        assert!(image::find_for(&data, false).is_err());
        // A stable manifest served where the redpill one is: refused too.
        let server = Server::start().await;
        publish(&server, &at.join("b"), "stable", "0.2.0", "redpill-primary");
        server.put("/channels/redpill.json", server.files_at("/channels/stable.json"));
        server.put("/channels/redpill.json.sig", server.files_at("/channels/stable.json.sig"));
        let err = from_release_trusting(&data, &server.base, "redpill", None, false, &redpill).await.unwrap_err();
        assert!(err.contains("channel"), "{err}");
        // Its own: installed, with no trust state saved before or after.
        let server = Server::start().await;
        publish(&server, &at.join("c"), "redpill", "0.2.0-redpill.1", "redpill-primary");
        let image = from_release_trusting(&data, &server.base, "redpill", None, false, &redpill).await.unwrap();
        assert_eq!(image.manifest.version, "0.2.0-redpill.1");
        assert_eq!(image::find_for(&data, false).unwrap().manifest.version, "0.2.0-redpill.1");
        assert!(!data.join(crate::update::TRUST_FILE).exists(), "reading the trust state never writes it");
        // By version too.
        let data = at.join("data-2");
        let image = from_release_trusting(&data, &server.base, "redpill", Some("v0.2.0-redpill.1"), false, &redpill).await.unwrap();
        assert_eq!(image.manifest.version, "0.2.0-redpill.1");
        assert!(server.asked().contains(&"/v0.2.0-redpill.1/manifest.json".to_owned()));
        let _ = std::fs::remove_dir_all(&at);
    }

    /// Every fetch of a release (its manifest, the manifest's signature, the
    /// guest image) says it is `pill-node/<version>`, so the release server
    /// counts it as the node's own, never a person's download.
    #[tokio::test]
    async fn a_release_fetch_says_it_is_the_node() {
        let at = scratch();
        let data = at.join("data");
        let redpill = pill_release::keys::test::fixture_root_for("redpill").unwrap();
        let server = Server::start().await;
        publish(&server, &at.join("a"), "redpill", "0.2.0-redpill.1", "redpill-primary");
        from_release_trusting(&data, &server.base, "redpill", None, false, &redpill).await.unwrap();
        let tarball = format!("/v0.2.0-redpill.1/pill-vm-image-v0.2.0-redpill.1-linux-{}.tar.gz", image::this_arch());
        let want = format!("pill-node/{}", env!("PILL_STAMPED_VERSION"));
        let agents = server.agents();
        for path in ["/channels/redpill.json", "/channels/redpill.json.sig", tarball.as_str()] {
            let (_, agent) = agents.iter().find(|(asked, _)| asked == path).unwrap_or_else(|| panic!("{path} was never asked for: {agents:?}"));
            assert_eq!(agent.as_deref(), Some(want.as_str()), "{path}");
        }
        assert!(agents.iter().all(|(_, agent)| agent.as_deref() == Some(want.as_str())), "{agents:?}");
        let _ = std::fs::remove_dir_all(&at);
    }

    /// The node's build pins the real Redpill root: a manifest signed by a
    /// test key is refused for its key, not for a channel with no root, on
    /// a node that has no trust state yet.
    #[tokio::test]
    async fn the_pinned_redpill_root_is_the_one_checked_on_a_fresh_node() {
        let at = scratch();
        let data = at.join("data");
        let server = Server::start().await;
        publish(&server, &at.join("a"), "redpill", "0.2.0-redpill.1", "stranger");
        let err = from_release(&data, &server.base, "redpill", None, false).await.unwrap_err();
        assert!(err.contains("signed by a key the release root does not name"), "{err}");
        let _ = std::fs::remove_dir_all(&at);
    }

    #[tokio::test]
    async fn a_download_over_the_manifests_size_stops() {
        let at = scratch();
        let base = serve(vec![("/big", vec![7u8; 100_000])]).await;
        let client = reqwest::Client::new();
        let err = download(&client, &format!("{base}/big"), &at.join("big"), 10_000).await.unwrap_err();
        assert!(err.contains("more than the manifest's 10000 bytes"), "{err}");
        download(&client, &format!("{base}/big"), &at.join("big"), 100_000).await.unwrap();
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn an_image_whose_sum_or_entries_are_wrong_installs_nothing() {
        let at = scratch();
        let data = at.join("data");
        // Its sum is not the one given.
        let good = packed(&at, "1.0.0", |_| {});
        let err = install_file(&data, &good, &"0".repeat(64)).unwrap_err();
        assert!(err.contains("has sum"), "{err}");
        assert!(image::find(&data).is_err());
        // A file an image does not have, a link, a path that climbs out.
        type Case<'a> = (&'a str, Box<dyn FnOnce(&mut tar::Builder<flate2::write::GzEncoder<std::fs::File>>)>);
        let cases: Vec<Case> = vec![
            ("extra", Box::new(|t| {
                let mut h = tar::Header::new_gnu();
                h.set_size(1);
                h.set_cksum();
                t.append_data(&mut h, "authorized_keys", &b"x"[..]).unwrap();
            })),
            ("link", Box::new(|t| {
                let mut h = tar::Header::new_gnu();
                h.set_entry_type(tar::EntryType::Symlink);
                h.set_size(0);
                t.append_link(&mut h, "initrd.img", "/etc/passwd").unwrap();
            })),
            ("climbs", Box::new(|t| {
                let mut h = tar::Header::new_gnu();
                h.set_size(1);
                let name = b"../../escape";
                h.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name);
                h.set_cksum();
                t.append(&h, &b"x"[..]).unwrap();
            })),
        ];
        for (what, add) in cases {
            let dir = at.join(what);
            std::fs::create_dir_all(&dir).unwrap();
            let bad = packed(&dir, "1.0.0", add);
            let sum = image::sha256_of(&bad).unwrap();
            let err = install_file(&data, &bad, &sum).unwrap_err();
            assert!(err.contains("which an image does not"), "{what}: {err}");
            assert!(image::find(&data).is_err(), "{what}");
        }
        assert!(!at.join("escape").exists());
        // An image that names another release than the one it came with.
        let staging = image::images_dir(&data).join(".t");
        std::fs::create_dir_all(&staging).unwrap();
        let err = install_packed(&data, &good, &staging, Some("2.0.0")).unwrap_err();
        assert!(err.contains("not release 2.0.0's"), "{err}");
        assert!(image::find(&data).is_err());
        // The same, as itself: installed.
        let staging = image::images_dir(&data).join(".u");
        std::fs::create_dir_all(&staging).unwrap();
        install_packed(&data, &good, &staging, Some("v1.0.0")).unwrap();
        assert_eq!(image::find_for(&data, false).unwrap().manifest.version, "1.0.0");
        let _ = std::fs::remove_dir_all(&at);
    }

    /// A packed x86_64 image as build.sh makes one: `vmlinux` and a `bzImage`
    /// named in its manifest, the bzImage packed under `bzimage_name`.
    fn packed_x86_64(at: &Path, bzimage_name: &str) -> std::path::PathBuf {
        let built = at.join("built");
        std::fs::create_dir_all(&built).unwrap();
        std::fs::write(built.join("vmlinux"), b"\x7fELF kernel").unwrap();
        std::fs::write(built.join("rootfs.img"), b"rootfs").unwrap();
        let mut bz = vec![0u8; 0x400];
        bz[0x202..0x206].copy_from_slice(b"HdrS");
        std::fs::write(built.join(image::BZIMAGE), &bz).unwrap();
        let manifest = serde_json::json!({
            "version": "1.1.0",
            "kernel_sha256": image::sha256_of(&built.join("vmlinux")).unwrap(),
            "bzimage_sha256": image::sha256_of(&built.join(image::BZIMAGE)).unwrap(),
            "rootfs_sha256": image::sha256_of(&built.join("rootfs.img")).unwrap(),
            "arch": "x86_64",
            "kernel_format": "elf",
            "cmdline": "console=hvc0",
        });
        std::fs::write(built.join("manifest.json"), manifest.to_string()).unwrap();
        let out = at.join("image-1.1.0-linux-x86_64.tar.gz");
        let file = std::fs::File::create(&out).unwrap();
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::fast()));
        for name in ["manifest.json", "vmlinux", "rootfs.img"] {
            tar.append_path_with_name(built.join(name), name).unwrap();
        }
        tar.append_path_with_name(built.join(image::BZIMAGE), bzimage_name).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        out
    }

    #[test]
    fn a_packed_x86_64_image_brings_its_bzimage_and_no_other_name_for_it() {
        let at = scratch();
        let data = at.join("data");
        let good = packed_x86_64(&at.join("good"), image::BZIMAGE);
        let installed = install_file(&data, &good, &image::sha256_of(&good).unwrap()).unwrap();
        let bzimage = installed.bzimage().expect("the installed image names its bzImage");
        assert_eq!(bzimage, image::images_dir(&data).join("1.1.0").join(image::BZIMAGE));
        assert!(image::is_bzimage(&bzimage));
        // The same file under another case is a name an image does not have.
        let data = at.join("data-2");
        let bad = packed_x86_64(&at.join("bad"), "bzimage");
        let err = install_file(&data, &bad, &image::sha256_of(&bad).unwrap()).unwrap_err();
        assert!(err.contains("which an image does not"), "{err}");
        assert!(image::find_for(&data, false).is_err());
        let _ = std::fs::remove_dir_all(&at);
    }

    /// A root of mostly zeros, packed as a plain (not sparse) entry as
    /// macOS's tar packs it, is unpacked sparse: the same bytes and sum,
    /// a fraction of it on disk.
    #[test]
    fn a_root_packed_whole_is_installed_sparse_with_the_same_sum() {
        let at = scratch();
        let built = at.join("built");
        std::fs::create_dir_all(&built).unwrap();
        // 8 MiB: data at its start, in a block in its middle and in its
        // last bytes, zeros between.
        let mut root = vec![0u8; 8 << 20];
        root[..5].copy_from_slice(b"ext4!");
        root[(4 << 20) + 100] = 7;
        let end = root.len() - 1;
        root[end] = 1;
        std::fs::write(built.join("rootfs.img"), &root).unwrap();
        std::fs::write(built.join("vmlinux"), b"kernel").unwrap();
        let manifest = serde_json::json!({
            "version": "1.2.0",
            "kernel_sha256": image::sha256_of(&built.join("vmlinux")).unwrap(),
            "rootfs_sha256": image::sha256_of(&built.join("rootfs.img")).unwrap(),
            "arch": image::this_arch(),
            "cmdline": "console=hvc0",
        });
        std::fs::write(built.join("manifest.json"), manifest.to_string()).unwrap();
        let packed = at.join("image.tar.gz");
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(std::fs::File::create(&packed).unwrap(), flate2::Compression::fast()));
        for name in ["manifest.json", "vmlinux", "rootfs.img"] {
            let mut header = tar::Header::new_ustar();
            let bytes = std::fs::read(built.join(name)).unwrap();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, name, bytes.as_slice()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
        let data = at.join("data");
        let installed = install_file(&data, &packed, &image::sha256_of(&packed).unwrap()).unwrap();
        let rootfs = installed.rootfs();
        assert_eq!(std::fs::read(&rootfs).unwrap(), root, "the same bytes");
        assert_eq!(image::sha256_of(&rootfs).unwrap(), image::sha256_of(&built.join("rootfs.img")).unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::metadata(&rootfs).unwrap();
            assert_eq!(meta.len(), 8 << 20);
            assert!(meta.blocks() * 512 < (1 << 20), "sparse: {} bytes on disk of {}", meta.blocks() * 512, meta.len());
        }
        // Nothing of the unpack is left beside the image.
        let left: Vec<String> = std::fs::read_dir(image::images_dir(&data)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn a_sparse_write_keeps_every_byte_however_the_reads_fall() {
        let at = scratch();
        // Reads of odd sizes, so blocks straddle them; a tail of zeros.
        struct Dribble(std::io::Cursor<Vec<u8>>);
        impl std::io::Read for Dribble {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = buf.len().min(1000);
                self.0.read(&mut buf[..n])
            }
        }
        let mut bytes = vec![0u8; 300_000];
        bytes[4095] = 1;
        bytes[4096] = 2;
        bytes[150_001] = 3;
        let to = at.join("out");
        let n = write_sparse(&mut Dribble(std::io::Cursor::new(bytes.clone())), &to).unwrap();
        assert_eq!(n, bytes.len() as u64);
        assert_eq!(std::fs::read(&to).unwrap(), bytes);
        let empty = at.join("empty");
        assert_eq!(write_sparse(&mut std::io::empty(), &empty).unwrap(), 0);
        assert_eq!(std::fs::metadata(&empty).unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&at);
    }

    /// A fetch or unpack whose process is gone, and an install's part an
    /// hour old, are swept; a live process's staging and a fresh part are
    /// not, nor is an installed image.
    #[test]
    fn what_an_interrupted_fetch_left_is_swept_and_a_live_ones_is_not() {
        let at = scratch();
        let data = at.join("data");
        let images = image::images_dir(&data);
        let me = std::process::id();
        for dir in [".fetch-111".to_owned(), ".unpack-112".into(), ".fetch-222".into(), ".unpack-223".into(), format!(".fetch-{me}"), ".fetch-junk".into(), ".1.0.0.part".into(), "1.0.0".into()] {
            std::fs::create_dir_all(images.join(&dir).join("image")).unwrap();
            std::fs::write(images.join(&dir).join("image").join("rootfs.img"), b"partial").unwrap();
        }
        // An install's part holds read-only files.
        let ro = images.join(".1.0.0.part").join("vmlinux");
        std::fs::write(&ro, b"k").unwrap();
        let mut perms = std::fs::metadata(&ro).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&ro, perms).unwrap();
        std::fs::write(images.join(".current.part"), b"1.0.0").unwrap();
        std::fs::write(images.join("current"), b"1.0.0").unwrap();
        let alive = |pid: u32| pid == 222 || pid == 223;
        let names = || {
            let mut names: Vec<String> = std::fs::read_dir(&images).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        // Now: the parts are fresh.
        sweep_staging_at(&data, std::time::SystemTime::now(), alive);
        let mut want = vec![".1.0.0.part".to_owned(), ".current.part".into(), ".fetch-222".into(), format!(".fetch-{me}"), ".unpack-223".into(), "1.0.0".into(), "current".into()];
        want.sort();
        assert_eq!(names(), want);
        // An hour on: the parts too.
        sweep_staging_at(&data, std::time::SystemTime::now() + PART_STALE + std::time::Duration::from_secs(1), alive);
        let mut want = vec![".fetch-222".to_owned(), format!(".fetch-{me}"), ".unpack-223".into(), "1.0.0".into(), "current".into()];
        want.sort();
        assert_eq!(names(), want);
        // No images folder at all: nothing to do.
        sweep_staging(&at.join("none"));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn this_process_is_alive_and_a_waited_child_is_not() {
        assert!(process_alive(std::process::id()));
        #[cfg(unix)]
        {
            let mut child = std::process::Command::new("true").spawn().unwrap();
            let pid = child.id();
            child.wait().unwrap();
            assert!(!process_alive(pid));
            assert!(!process_alive(0));
            assert!(!process_alive(u32::MAX));
        }
    }
}
