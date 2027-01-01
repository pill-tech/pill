//! Runners the hub installs itself for local dictation models.
//!
//! A local model is run by a program on the hub's machine
//! (`sherpa-onnx-offline` for Parakeet, `whisper-cli` for Whisper). Where
//! there is none, and an official release is pinned for the hub's platform
//! ([`pill_proto::dictation::runner_catalog`]), the hub installs it into
//! `<hub_data>/dictation/runners/<runtime>/`:
//!
//! 1. the archive is fetched to `<runtime>.<n>.partial` (`n` the install's
//!    own number), its SHA-256 and size checked against the pin;
//! 2. only the files the pin names (the runner and the libraries it loads)
//!    are taken out of it, each a plain file at the exact path named, into
//!    a staging folder: any other entry (a `..` path, an absolute one, a
//!    link) is never written, and a named file that is a link is refused;
//! 3. the runner is made executable, `runner.json` written beside it, and
//!    the staging folder renamed into place.
//!
//! Any failure or stop removes the partial archive and the staging folder:
//! a runner is either whole and checked, or not there.
//!
//! The same way, the hub keeps Parakeet's resident library (sherpa-onnx's
//! C library and the ONNX Runtime it loads, pinned in
//! [`pill_proto::dictation::resident_runner_catalog`]) in
//! `<hub_data>/dictation/runners/parakeet_onnx_resident/`, checked by
//! loading it in the worker (`--check-lib`) before it is kept
//! ([`crate::dictation_worker`]). Whisper's pins carry `whisper-server`
//! beside `whisper-cli` ([`installed_extra_binary`]).
//!
//! And `ffmpeg` (with `ffprobe`), which makes a recording that is not a WAV
//! one (a channel's voice note) a WAV, where the machine has none on its
//! `PATH`: a static build pinned in [`pill_proto::dictation::ffmpeg_catalog`]
//! installed the same way into `<hub_data>/dictation/runners/ffmpeg/`
//! ([`install_ffmpeg`]), its `.tar.gz` or `.zip` ([`extract_zip`]) read as
//! strictly. [`resolve_ffmpeg`] finds the one to run: the `PATH`'s first.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use pill_proto::dictation::{ffmpeg_catalog, resident_runner_catalog, runner_catalog, runner_path_ok, ArchiveFormat, FfmpegArchive, LocalRuntime, RunnerArchive};
use pill_proto::Millis;
use sha2::{Digest, Sha256};

use crate::decisions::Https;

/// Where tests point the pinned runners elsewhere: a JSON list of runners
/// that replaces the pinned list whole (`[]`: none is installed).
pub const RUNNERS_ENV: &str = "PILL_HUB_DICTATION_RUNNERS";

/// Where tests point Parakeet's pinned resident libraries elsewhere: a
/// JSON list that replaces the pinned list whole. Unset while
/// [`RUNNERS_ENV`] is set, none is pinned: a test that stood in for the
/// runners never fetches a library from the internet.
pub const RESIDENT_LIBS_ENV: &str = "PILL_HUB_DICTATION_RESIDENT_LIBS";

/// Where tests point the pinned `ffmpeg` builds elsewhere: a JSON list that
/// replaces the pinned list whole. Unset while [`RUNNERS_ENV`] is set, none
/// is pinned: a test that stood in for the runners never fetches `ffmpeg`
/// from the internet.
pub const FFMPEG_CATALOG_ENV: &str = "PILL_HUB_FFMPEG_CATALOG";

/// The folder the hub's own `ffmpeg` is kept in, under the runners'.
pub const FFMPEG_KEY: &str = "ffmpeg";

/// What a runner's manifest is called, in its folder.
pub const MANIFEST: &str = "runner.json";

/// The folder Parakeet's resident library is kept in, under the runners'.
pub const RESIDENT_KEY: &str = "parakeet_onnx_resident";

/// How long a library may take to load in `--check-lib`.
pub const CHECK_LIB_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// The largest file taken out of a runner's archive.
const FILE_MOST: u64 = 1 << 30;

/// The folder the hub's own runners are kept in.
pub fn runners_dir(data: &Path) -> PathBuf {
    data.join("dictation").join("runners")
}

/// The folder a runtime's runner is kept in.
pub fn runner_dir(data: &Path, runtime: LocalRuntime) -> PathBuf {
    runners_dir(data).join(runtime.key())
}

/// The folder Parakeet's resident library is kept in.
pub fn resident_dir(data: &Path) -> PathBuf {
    runners_dir(data).join(RESIDENT_KEY)
}

/// The folder the hub's own `ffmpeg` and `ffprobe` are kept in.
pub fn ffmpeg_dir(data: &Path) -> PathBuf {
    runners_dir(data).join(FFMPEG_KEY)
}

/// The folder the hub's resident runners' sockets are made in (`0700`).
pub fn run_dir(data: &Path) -> PathBuf {
    data.join("dictation").join("run")
}

/// The hub's platform, as the pins name it.
pub fn platform() -> (&'static str, &'static str) {
    (std::env::consts::OS, std::env::consts::ARCH)
}

/// The pinned runners, or those `PILL_HUB_DICTATION_RUNNERS` names in
/// their place. A file that cannot be read pins none: never the internet's
/// in a test that meant a stand-in.
pub fn runners_of_env() -> Vec<RunnerArchive> {
    let Some(path) = std::env::var_os(RUNNERS_ENV) else { return runner_catalog() };
    match std::fs::read(&path).map_err(|err| err.to_string()).and_then(|text| serde_json::from_slice(&text).map_err(|err| err.to_string())) {
        Ok(given) => given,
        Err(why) => {
            eprintln!("pill-hub: {RUNNERS_ENV}: {why}");
            Vec::new()
        }
    }
}

/// Parakeet's pinned resident libraries, or those
/// `PILL_HUB_DICTATION_RESIDENT_LIBS` names in their place. With it unset
/// and `PILL_HUB_DICTATION_RUNNERS` set (a test standing in for the
/// runners), none. A file that cannot be read pins none.
pub fn resident_runners_of_env() -> Vec<RunnerArchive> {
    resident_runners_of(std::env::var_os(RESIDENT_LIBS_ENV), std::env::var_os(RUNNERS_ENV).is_some())
}

/// [`resident_runners_of_env`] for these settings.
pub fn resident_runners_of(given: Option<std::ffi::OsString>, runners_given: bool) -> Vec<RunnerArchive> {
    let Some(path) = given else {
        return if runners_given { Vec::new() } else { resident_runner_catalog() };
    };
    match std::fs::read(&path).map_err(|err| err.to_string()).and_then(|text| serde_json::from_slice(&text).map_err(|err| err.to_string())) {
        Ok(given) => given,
        Err(why) => {
            eprintln!("pill-hub: {RESIDENT_LIBS_ENV}: {why}");
            Vec::new()
        }
    }
}

/// The pinned `ffmpeg` builds, or those `PILL_HUB_FFMPEG_CATALOG` names in
/// their place. With it unset and `PILL_HUB_DICTATION_RUNNERS` set (a test
/// standing in for the runners), none. A file that cannot be read pins
/// none.
pub fn ffmpeg_of_env() -> Vec<FfmpegArchive> {
    ffmpeg_of(std::env::var_os(FFMPEG_CATALOG_ENV), std::env::var_os(RUNNERS_ENV).is_some())
}

/// [`ffmpeg_of_env`] for these settings.
pub fn ffmpeg_of(given: Option<std::ffi::OsString>, runners_given: bool) -> Vec<FfmpegArchive> {
    let Some(path) = given else {
        return if runners_given { Vec::new() } else { ffmpeg_catalog() };
    };
    match std::fs::read(&path).map_err(|err| err.to_string()).and_then(|text| serde_json::from_slice(&text).map_err(|err| err.to_string())) {
        Ok(given) => given,
        Err(why) => {
            eprintln!("pill-hub: {FFMPEG_CATALOG_ENV}: {why}");
            Vec::new()
        }
    }
}

/// What `runner.json` says of an installed runner.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RunnerManifest {
    /// The runtime's key: `parakeet_onnx`, `whisper_ggml`; or the folder's
    /// (`parakeet_onnx_resident`, `ffmpeg`).
    pub id: String,
    /// The runtime it runs models of; none for `ffmpeg`, which runs none
    /// (left out of its manifest).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<LocalRuntime>,
    pub version: String,
    pub os: String,
    pub arch: String,
    /// The runner, relative to its folder.
    pub binary: String,
    /// The archive it came from: its SHA-256 and size.
    pub sha256: String,
    pub bytes: u64,
    /// Every file taken out of it, the runner first.
    pub files: Vec<RunnerFile>,
    pub installed_at: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RunnerFile {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}

/// The runner the hub installed for a runtime, if it is whole: its
/// `runner.json` says this platform, and every file it names is there at
/// its size, the runner executable. Its path.
pub fn installed_runner(data: &Path, runtime: LocalRuntime) -> Option<PathBuf> {
    installed_runner_version(data, runtime).map(|(binary, _)| binary)
}

/// [`installed_runner`], and the version its `runner.json` says it is.
pub fn installed_runner_version(data: &Path, runtime: LocalRuntime) -> Option<(PathBuf, String)> {
    let dir = runner_dir(data, runtime);
    let manifest = whole_manifest(&dir, Some(runtime))?;
    let binary = dir.join(&manifest.binary);
    executable(&binary).then_some((binary, manifest.version))
}

/// The manifest in `dir`, if the runner there is whole: for this runtime
/// (none: `ffmpeg`'s or a read-aloud runner's) and platform, every file it names there at its size,
/// a plain file.
pub(crate) fn whole_manifest(dir: &Path, runtime: Option<LocalRuntime>) -> Option<RunnerManifest> {
    let manifest: RunnerManifest = serde_json::from_slice(&std::fs::read(dir.join(MANIFEST)).ok()?).ok()?;
    let (os, arch) = platform();
    if manifest.runtime != runtime || manifest.os != os || manifest.arch != arch || !runner_path_ok(&manifest.binary) {
        return None;
    }
    if !manifest.files.iter().all(|f| runner_path_ok(&f.path) && std::fs::symlink_metadata(dir.join(&f.path)).is_ok_and(|meta| meta.is_file() && meta.len() == f.bytes)) {
        return None;
    }
    Some(manifest)
}

/// Another program the hub installed with a runtime's runner
/// (`whisper-server` beside `whisper-cli`), if the runner is whole and its
/// manifest names it: its path, executable. None for a runner installed
/// before such programs were kept.
pub fn installed_extra_binary(data: &Path, runtime: LocalRuntime, name: &str) -> Option<PathBuf> {
    let dir = runner_dir(data, runtime);
    let manifest = whole_manifest(&dir, Some(runtime))?;
    let file = manifest.files.iter().find(|f| f.path != manifest.binary && (f.path == name || f.path.rsplit('/').next() == Some(name)))?;
    let path = dir.join(&file.path);
    executable(&path).then_some(path)
}

/// Parakeet's resident library the hub installed, if it is whole: the C
/// library's path (`lib/libsherpa-onnx-c-api.so` or `.dylib`).
pub fn installed_resident_lib(data: &Path) -> Option<PathBuf> {
    let dir = resident_dir(data);
    let manifest = whole_manifest(&dir, Some(LocalRuntime::ParakeetOnnx))?;
    (manifest.id == RESIDENT_KEY).then(|| dir.join(&manifest.binary))
}

/// The `ffmpeg` the hub installed, if it is whole (its `runner.json` says
/// this platform, every file it names there at its size): its path,
/// executable.
pub fn installed_ffmpeg(data: &Path) -> Option<PathBuf> {
    installed_ffmpeg_program(data, "ffmpeg")
}

/// The `ffprobe` the hub installed beside its `ffmpeg`, if it is whole.
pub fn installed_ffprobe(data: &Path) -> Option<PathBuf> {
    installed_ffmpeg_program(data, "ffprobe")
}

fn installed_ffmpeg_program(data: &Path, name: &str) -> Option<PathBuf> {
    let dir = ffmpeg_dir(data);
    let manifest = whole_manifest(&dir, None).filter(|manifest| manifest.id == FFMPEG_KEY)?;
    let file = manifest.files.iter().find(|f| f.path == name || f.path.rsplit('/').next() == Some(name))?;
    let path = dir.join(&file.path);
    executable(&path).then_some(path)
}

/// Whether the `ffmpeg` the hub installed is whole and the very build
/// `pin` names (its archive's SHA-256): one from an older pin is not, and
/// is replaced in the background, kept working until then.
pub fn ffmpeg_matches_pin(data: &Path, pin: &FfmpegArchive) -> bool {
    installed_ffmpeg(data).is_some() && whole_manifest(&ffmpeg_dir(data), None).is_some_and(|manifest| manifest.id == FFMPEG_KEY && manifest.sha256.eq_ignore_ascii_case(&pin.sha256))
}

/// The `ffmpeg` to run: the machine's own on the `PATH` first (the
/// member's choice, kept up to date by their package manager), else the
/// one the hub installed under `data`.
pub fn resolve_ffmpeg(data: &Path) -> Option<PathBuf> {
    resolve_ffmpeg_with(crate::dictation::on_path, data)
}

/// [`resolve_ffmpeg`], the machine's programs found by `find`.
pub fn resolve_ffmpeg_with(find: impl Fn(&str) -> Option<PathBuf>, data: &Path) -> Option<PathBuf> {
    find("ffmpeg").or_else(|| installed_ffmpeg(data))
}

/// The `ffprobe` to run: the machine's own on the `PATH` first, else the
/// one the hub installed beside its `ffmpeg`.
pub fn resolve_ffprobe(data: &Path) -> Option<PathBuf> {
    resolve_ffprobe_with(crate::dictation::on_path, data)
}

/// [`resolve_ffprobe`], the machine's programs found by `find`.
pub fn resolve_ffprobe_with(find: impl Fn(&str) -> Option<PathBuf>, data: &Path) -> Option<PathBuf> {
    find("ffprobe").or_else(|| installed_ffprobe(data))
}

/// Whether a whole runner's manifest names every program its pin keeps:
/// one from before `whisper-server` was kept says not.
pub fn has_every_binary(data: &Path, pin: &RunnerArchive) -> bool {
    let dir = runner_dir(data, pin.runtime);
    whole_manifest(&dir, Some(pin.runtime)).is_some_and(|manifest| pin.extra_binaries.iter().all(|name| manifest.files.iter().any(|f| &f.path == name)))
}

/// Whether a path is a plain file this user may run (on Windows, a plain
/// file: what may run is not in its mode).
#[cfg(windows)]
pub fn executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

/// Whether a path is a plain file this user may run.
#[cfg(unix)]
pub fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// What an install reads of a pin: a runner's, a resident library's,
/// `ffmpeg`'s or a read-aloud runner's ([`crate::tts_runners`]), alike.
pub(crate) struct Pin<'a> {
    /// The dictation runtime it runs models of; none for `ffmpeg` and a
    /// read-aloud runner.
    pub(crate) runtime: Option<LocalRuntime>,
    /// How its failures name it: `the parakeet_onnx runner`, `ffmpeg`.
    pub(crate) label: String,
    pub(crate) version: &'a str,
    pub(crate) os: &'a str,
    pub(crate) arch: &'a str,
    pub(crate) url: &'a str,
    pub(crate) sha256: &'a str,
    pub(crate) bytes: u64,
    pub(crate) format: ArchiveFormat,
    pub(crate) root: &'a str,
    pub(crate) binary: &'a str,
    // Read to make them executable, which Windows needs not.
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) extra_binaries: &'a [String],
    /// `(where it is, where it is kept)`, the program (or library) first.
    pub(crate) files: Vec<(&'a str, &'a str)>,
}

impl<'a> Pin<'a> {
    fn of_runner(pin: &'a RunnerArchive) -> Pin<'a> {
        Pin {
            runtime: Some(pin.runtime),
            label: format!("the {} runner", pin.runtime.key()),
            version: &pin.version,
            os: &pin.os,
            arch: &pin.arch,
            url: &pin.url,
            sha256: &pin.sha256,
            bytes: pin.bytes,
            format: pin.format,
            root: &pin.root,
            binary: &pin.binary,
            extra_binaries: &pin.extra_binaries,
            files: pin.files(),
        }
    }

    fn of_ffmpeg(pin: &'a FfmpegArchive) -> Pin<'a> {
        Pin {
            runtime: None,
            label: "ffmpeg".into(),
            version: &pin.version,
            os: &pin.os,
            arch: &pin.arch,
            url: &pin.url,
            sha256: &pin.sha256,
            bytes: pin.bytes,
            format: pin.format,
            root: &pin.root,
            binary: &pin.binary,
            extra_binaries: &pin.extra_binaries,
            files: pin.files(),
        }
    }
}

/// Whether a pin may be installed: its paths plain, its sum a SHA-256.
pub fn pin_ok(pin: &RunnerArchive) -> Result<(), String> {
    pin_view_ok(&Pin::of_runner(pin))
}

/// Whether an `ffmpeg` pin may be installed: its paths plain, its sum a
/// SHA-256.
pub fn ffmpeg_pin_ok(pin: &FfmpegArchive) -> Result<(), String> {
    pin_view_ok(&Pin::of_ffmpeg(pin))
}

pub(crate) fn pin_view_ok(pin: &Pin<'_>) -> Result<(), String> {
    if !(pin.root.is_empty() || runner_path_ok(pin.root)) {
        return Err(format!("`{}` is not a folder a runner may be in", pin.root));
    }
    for &(from, to) in &pin.files {
        for path in [from, to] {
            if !runner_path_ok(path) || path == MANIFEST {
                return Err(format!("`{path}` is not a file a runner may have"));
            }
        }
    }
    let files = &pin.files;
    let (froms, tos): (HashSet<&str>, HashSet<&str>) = (files.iter().map(|f| f.0).collect(), files.iter().map(|f| f.1).collect());
    if froms.len() != files.len() || tos.len() != files.len() {
        return Err("a runner's pin names a file twice".into());
    }
    if pin.sha256.len() != 64 || !pin.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("a runner's pin has no SHA-256".into());
    }
    Ok(())
}

/// How an installed runner is checked before it is kept.
pub(crate) enum Check<'a> {
    /// The runner starts on this machine ([`starts`]).
    Starts,
    /// The library loads in the worker ([`check_lib`]), run by this program.
    Lib(&'a Path),
}

/// Installs a runner: fetched, checked, the files it names taken out,
/// renamed into place with its manifest. Its path. On any failure, or
/// `stop`, nothing of it is left.
pub async fn install(client: &Https, data: &Path, pin: &RunnerArchive, generation: u64, stop: &AtomicBool, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    install_as(client, &runners_dir(data), &Pin::of_runner(pin), pin.runtime.key(), Check::Starts, generation, stop, progress).await
}

/// Installs `ffmpeg` (and `ffprobe` beside it) as [`install`] installs a
/// runner, into [`ffmpeg_dir`]: fetched, its SHA-256 and size checked
/// before the archive is opened, only the plain files the pin names taken
/// out, both made executable, `ffmpeg` checked to start here, then renamed
/// into place with its manifest. Its path. On any failure, or `stop`,
/// nothing of it is left.
pub async fn install_ffmpeg(client: &Https, data: &Path, pin: &FfmpegArchive, generation: u64, stop: &AtomicBool, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    install_as(client, &runners_dir(data), &Pin::of_ffmpeg(pin), FFMPEG_KEY, Check::Starts, generation, stop, progress).await
}

/// Installs Parakeet's resident library as [`install`] installs a runner,
/// into [`resident_dir`], checked by loading it in `worker`'s
/// `dictation-worker --check-lib` before it is kept. The C library's path.
pub async fn install_resident(client: &Https, data: &Path, pin: &RunnerArchive, worker: &Path, generation: u64, stop: &AtomicBool, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    install_as(client, &runners_dir(data), &Pin::of_runner(pin), RESIDENT_KEY, Check::Lib(worker), generation, stop, progress).await
}

/// Installs what `pin` names into `dir`'s folder `key`, as [`install`] says.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn install_as(client: &Https, dir: &Path, pin: &Pin<'_>, key: &str, check: Check<'_>, generation: u64, stop: &AtomicBool, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    pin_view_ok(pin)?;
    std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let partial = dir.join(format!("{key}.{generation}.partial"));
    let staging = dir.join(format!(".{key}.{generation}.staging"));
    let done = install_into(client, dir, pin, key, &check, &partial, &staging, generation, stop, progress).await;
    let _ = std::fs::remove_file(&partial);
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    done
}

#[allow(clippy::too_many_arguments)]
async fn install_into(client: &Https, dir: &Path, pin: &Pin<'_>, key: &str, check: &Check<'_>, partial: &Path, staging: &Path, generation: u64, stop: &AtomicBool, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    let (sum, size) = crate::dictation::fetch_to(client, pin.url, partial, pin.bytes, stop, progress).await?;
    // Checked before the archive is ever opened: nothing of an archive
    // that is not the one pinned is read, whatever its format.
    if size != pin.bytes || !sum.eq_ignore_ascii_case(pin.sha256) {
        return Err(format!("{} did not match its pinned checksum ({size} bytes, sha256 {sum}); nothing was kept", pin.label));
    }
    if stop.load(Ordering::Relaxed) {
        return Err("stopped".into());
    }
    let _ = std::fs::remove_dir_all(staging);
    std::fs::create_dir_all(staging).map_err(|err| format!("{}: {err}", staging.display()))?;
    let wanted: Vec<(String, String)> = pin.files.iter().map(|&(from, to)| (from.to_owned(), to.to_owned())).collect();
    let (archive, into, format, root) = (partial.to_path_buf(), staging.to_path_buf(), pin.format, pin.root.to_owned());
    let files = tokio::task::spawn_blocking(move || extract(&archive, format, &root, &wanted, &into)).await.map_err(|err| err.to_string())??;
    if stop.load(Ordering::Relaxed) {
        return Err("stopped".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // Programs executable; libraries (a resident library's C library
        // included: it is loaded, never run) plain.
        let programs = matches!(check, Check::Starts);
        for &(_, path) in &pin.files {
            let program = programs && (path == pin.binary || pin.extra_binaries.iter().any(|extra| extra == path));
            let mode = if program { 0o755 } else { 0o644 };
            std::fs::set_permissions(staging.join(path), std::fs::Permissions::from_mode(mode)).map_err(|err| err.to_string())?;
        }
    }
    match check {
        Check::Starts => starts(&staging.join(pin.binary)).await?,
        Check::Lib(worker) => check_lib(worker, &staging.join(pin.binary)).await?,
    }
    let manifest = RunnerManifest {
        id: key.to_owned(),
        runtime: pin.runtime,
        version: pin.version.to_owned(),
        os: pin.os.to_owned(),
        arch: pin.arch.to_owned(),
        binary: pin.binary.to_owned(),
        sha256: sum,
        bytes: size,
        files,
        installed_at: crate::now_ms(),
    };
    std::fs::write(staging.join(MANIFEST), serde_json::to_vec_pretty(&manifest).map_err(|err| err.to_string())?).map_err(|err| err.to_string())?;
    // Into place: a runner there before (another version, or one cut short)
    // is moved aside first, then removed.
    // Stopped while it was checked: never put in place.
    if stop.load(Ordering::Relaxed) {
        return Err("stopped".into());
    }
    let target = dir.join(key);
    let aside = dir.join(format!(".{key}.{generation}.old"));
    if std::fs::symlink_metadata(&target).is_ok() {
        std::fs::rename(&target, &aside).map_err(|err| format!("{}: {err}", target.display()))?;
    }
    if let Err(err) = std::fs::rename(staging, &target) {
        let _ = std::fs::rename(&aside, &target);
        return Err(format!("{}: {err}", target.display()));
    }
    let _ = std::fs::remove_dir_all(&aside);
    Ok(target.join(pin.binary))
}

/// The files `wanted` taken out of an archive into `into`: each
/// `(path under root, path kept at)` a plain file, written at the path it
/// is kept at and nowhere else. Every other entry is passed over unread; a
/// wanted one that is a link, a folder or there twice is refused, as is an
/// archive missing one. A zip archive is read by [`extract_zip`].
pub fn extract(archive: &Path, format: ArchiveFormat, root: &str, wanted: &[(String, String)], into: &Path) -> Result<Vec<RunnerFile>, String> {
    wanted_ok(wanted)?;
    let file = std::fs::File::open(archive).map_err(|err| format!("{}: {err}", archive.display()))?;
    let reader: Box<dyn std::io::Read> = match format {
        ArchiveFormat::TarBz2 => Box::new(bzip2::read::MultiBzDecoder::new(std::io::BufReader::new(file))),
        ArchiveFormat::TarGz => Box::new(flate2::read::MultiGzDecoder::new(std::io::BufReader::new(file))),
        ArchiveFormat::Zip => return extract_zip(archive, root, wanted, into),
    };
    let mut tar = tar::Archive::new(reader);
    let mut taken: Vec<Option<RunnerFile>> = vec![None; wanted.len()];
    for entry in tar.entries().map_err(|err| format!("the runner's archive could not be read: {err}"))? {
        let mut entry = entry.map_err(|err| format!("the runner's archive could not be read: {err}"))?;
        let raw = entry.path_bytes().into_owned();
        let Some(at) = wanted_at(&raw, root, wanted) else { continue };
        let path = &wanted[at].0;
        if !entry.header().entry_type().is_file() {
            return Err(format!("`{path}` in the runner's archive is not a plain file"));
        }
        if taken[at].is_some() {
            return Err(format!("`{path}` is in the runner's archive twice"));
        }
        if entry.size() > FILE_MOST {
            return Err(format!("`{path}` in the runner's archive is too large"));
        }
        taken[at] = Some(take(&mut entry, path, &wanted[at].1, into, FILE_MOST)?);
    }
    all_taken(wanted, taken)
}

/// [`extract`] for a zip archive, as strictly as a tar one: only the
/// entries `wanted` names are read, each a plain file (never a link, a
/// folder or any other kind its Unix mode says), there once, at most
/// [`FILE_MOST`] as it says and as it is read (whatever its header
/// claimed), its CRC checked as it ends; an entry whose name reaches
/// outside (`..`, an absolute path, a backslash) is never named, so never
/// written. Its SHA-256 and size are checked against its pin before it is
/// opened ([`install_ffmpeg`]).
pub fn extract_zip(archive: &Path, root: &str, wanted: &[(String, String)], into: &Path) -> Result<Vec<RunnerFile>, String> {
    extract_zip_within(archive, root, wanted, into, FILE_MOST)
}

/// [`extract_zip`], each file at most `most` bytes.
fn extract_zip_within(archive: &Path, root: &str, wanted: &[(String, String)], into: &Path, most: u64) -> Result<Vec<RunnerFile>, String> {
    wanted_ok(wanted)?;
    let file = std::fs::File::open(archive).map_err(|err| format!("{}: {err}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|err| format!("the runner's archive could not be read: {err}"))?;
    // Entries with byte-identical names are kept once by the reader, so
    // never seen twice below: refused here, as a plugin's archive is.
    if zip.has_duplicate_names() {
        return Err("the runner's archive holds an entry twice".into());
    }
    let mut taken: Vec<Option<RunnerFile>> = vec![None; wanted.len()];
    // Every entry's name from the central directory first: an entry not
    // named is never opened (nor decompressed, nor decrypted), as a tar's
    // is passed over unread.
    let named: Vec<(usize, usize)> = zip.file_names_raw().enumerate().filter_map(|(index, raw)| wanted_at(raw, root, wanted).map(|at| (index, at))).collect();
    for (index, at) in named {
        let mut entry = zip.by_index(index).map_err(|err| format!("the runner's archive could not be read: {err}"))?;
        let path = &wanted[at].0;
        // A link, a folder, or any other kind than a plain file (a FIFO, a
        // device) its Unix mode says: as the reader gives it, and as the
        // attributes themselves hold it, which the reader leaves out of an
        // archive that says MS-DOS made it.
        let modes = [entry.unix_mode().unwrap_or(0), entry.external_attributes() >> 16];
        if !entry.is_file() || modes.iter().any(|mode| !matches!(mode & 0o170_000, 0 | 0o100_000)) {
            return Err(format!("`{path}` in the runner's archive is not a plain file"));
        }
        if taken[at].is_some() {
            return Err(format!("`{path}` is in the runner's archive twice"));
        }
        if entry.size() > most {
            return Err(format!("`{path}` in the runner's archive is too large"));
        }
        taken[at] = Some(take(&mut entry, path, &wanted[at].1, into, most)?);
    }
    all_taken(wanted, taken)
}

/// Whether every file wanted is named by plain paths.
fn wanted_ok(wanted: &[(String, String)]) -> Result<(), String> {
    for (from, to) in wanted {
        if !runner_path_ok(from) || !runner_path_ok(to) {
            return Err(format!("`{from}` is not a file a runner may have"));
        }
    }
    Ok(())
}

/// Which file wanted an entry named `raw` in an archive is, under `root`
/// (a leading `./` passed over): one only at exactly the path named.
fn wanted_at(raw: &[u8], root: &str, wanted: &[(String, String)]) -> Option<usize> {
    let name = String::from_utf8_lossy(raw);
    let name = name.trim_start_matches("./");
    let rel = if root.is_empty() { Some(name) } else { name.strip_prefix(root).and_then(|rest| rest.strip_prefix('/')) };
    rel.and_then(|rel| wanted.iter().position(|(from, _)| from == rel))
}

/// An entry's bytes written to a new file at `to` under `into` (never one
/// there before), at most `most` of them however many its header said,
/// synced: what was written.
fn take(entry: &mut impl std::io::Read, path: &str, to: &str, into: &Path, most: u64) -> Result<RunnerFile, String> {
    let target = into.join(to);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|err| format!("{}: {err}", target.display()))?;
    let mut sum = Sha256::new();
    let mut bytes = 0u64;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = entry.read(&mut buf).map_err(|err| format!("the runner's archive could not be read: {err}"))?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > most {
            return Err(format!("`{path}` in the runner's archive is too large"));
        }
        sum.update(&buf[..n]);
        std::io::Write::write_all(&mut out, &buf[..n]).map_err(|err| err.to_string())?;
    }
    out.sync_all().map_err(|err| err.to_string())?;
    Ok(RunnerFile { path: to.to_owned(), sha256: sum.finalize().iter().map(|b| format!("{b:02x}")).collect(), bytes })
}

/// Every file wanted, as taken; an archive missing one is refused.
fn all_taken(wanted: &[(String, String)], taken: Vec<Option<RunnerFile>>) -> Result<Vec<RunnerFile>, String> {
    wanted.iter().zip(taken).map(|((path, _), file)| file.ok_or_else(|| format!("the runner's archive holds no `{path}`"))).collect()
}

/// How often, and how long apart, a spawn refused with `ETXTBSY` is tried
/// again (at most 1 s of backoff sleeps, never past the run's deadline).
#[cfg(unix)]
const BUSY_RETRIES: u32 = 50;
#[cfg(unix)]
const BUSY_BACKOFF: std::time::Duration = std::time::Duration::from_millis(20);

/// Starts `cmd`. A program just written (a runner just installed) can be
/// busy (`ETXTBSY`) for a moment on Linux, while another thread's forked
/// child still holds it open for writing until it execs: that refusal alone
/// is tried again, a bounded number of times and never past `deadline`. Any
/// other error is returned at once, as is the refusal once out of tries.
pub(crate) async fn spawn_retrying_busy(cmd: &mut tokio::process::Command, deadline: Option<tokio::time::Instant>) -> std::io::Result<tokio::process::Child> {
    retrying_busy(|| cmd.spawn(), deadline).await
}

/// [`spawn_retrying_busy`], each try made by `spawn`.
pub(crate) async fn retrying_busy(mut spawn: impl FnMut() -> std::io::Result<tokio::process::Child>, deadline: Option<tokio::time::Instant>) -> std::io::Result<tokio::process::Child> {
    #[cfg(unix)]
    {
        let busy = |err: &std::io::Error| err.kind() == std::io::ErrorKind::ExecutableFileBusy || err.raw_os_error() == Some(libc::ETXTBSY);
        let left = || deadline.map_or(BUSY_BACKOFF, |at| at.saturating_duration_since(tokio::time::Instant::now()));
        let mut retries = 0;
        loop {
            match spawn() {
                Err(err) if busy(&err) => {
                    if retries >= BUSY_RETRIES || left().is_zero() {
                        return Err(err);
                    }
                    retries += 1;
                    tokio::time::sleep(BUSY_BACKOFF.min(left())).await;
                    // The sleep may have reached the deadline: never spawn
                    // at or past it.
                    if left().is_zero() {
                        return Err(err);
                    }
                }
                spawned => return spawned,
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = deadline;
        spawn()
    }
}

/// How long a runner may take to say how it is used.
const STARTS_WITHIN: std::time::Duration = std::time::Duration::from_secs(20);
/// How long it may take while a recording waits on it: a release's own answers
/// in milliseconds, one wrapped in a script within a second or two.
const TAKES_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// What a loader says when a program cannot start: a library missing, one
/// too old (glibc, libstdc++), a symbol not found, or a file not for this
/// machine.
const LOADER_SAYS: &[&str] = &[
    "error while loading shared libraries",
    "not found (required by",
    "symbol lookup error",
    "Library not loaded",
    "Symbol not found",
    "cannot execute binary file",
    "Exec format error",
];

/// Whether a runner starts on this machine: run with `--help`, it loads
/// (its libraries are all there, new enough) and is not killed (a macOS
/// code signature refused, an instruction this CPU lacks). How it answers
/// is not read otherwise.
pub async fn starts(binary: &Path) -> Result<(), String> {
    let mut command = help_command(binary);
    // Spawned before the wait below begins: a runner that never started is
    // an error, never taken for one still running when its time is up.
    let child = spawn_retrying_busy(&mut command, None).await.map_err(|err| format!("the runner does not start on this machine: {err}"))?;
    let ran = match tokio::time::timeout(STARTS_WITHIN, child.wait_with_output()).await {
        Err(_) => return Ok(()),
        Ok(Err(err)) => return Err(format!("the runner does not start on this machine: {err}")),
        Ok(Ok(ran)) => ran,
    };
    let said = format!("{}\n{}", String::from_utf8_lossy(&ran.stderr), String::from_utf8_lossy(&ran.stdout));
    if let Some(line) = said.lines().find(|line| LOADER_SAYS.iter().any(|says| line.contains(says))) {
        return Err(format!("the runner does not start on this machine: {}", line.trim()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;
        if let Some(signal) = ran.status.signal() {
            return Err(format!("the runner does not start on this machine: it was stopped by signal {signal}"));
        }
    }
    Ok(())
}

/// `binary --help`, what it says read, stopped once no longer waited on.
fn help_command(binary: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(binary);
    command.arg("--help").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    command
}

/// Whether the runner `binary` names every one of `options` in its `--help`:
/// one that does not know an option it is given writes nothing down. A no
/// where it does not say so in time ([`TAKES_WITHIN`], and by `deadline`).
pub async fn takes(binary: &Path, options: &[&str], deadline: tokio::time::Instant) -> bool {
    let deadline = deadline.min(tokio::time::Instant::now() + TAKES_WITHIN);
    let mut command = help_command(binary);
    let run = async { spawn_retrying_busy(&mut command, Some(deadline)).await?.wait_with_output().await };
    let Ok(Ok(ran)) = tokio::time::timeout_at(deadline, run).await else { return false };
    let said = format!("{}\n{}", String::from_utf8_lossy(&ran.stderr), String::from_utf8_lossy(&ran.stdout));
    let named: std::collections::HashSet<&str> = said.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).collect();
    options.iter().all(|option| named.contains(option))
}

/// Whether Parakeet's resident library at `lib` loads in `worker`
/// ([`crate::dictation::own_worker`]): `dictation-worker --check-lib`, given
/// [`CHECK_LIB_WITHIN`], answers that it is sherpa-onnx's pinned version
/// with every symbol the worker calls.
pub async fn check_lib(worker: &Path, lib: &Path) -> Result<(), String> {
    let mut command = worker_command(worker, "--check-lib", lib);
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    let deadline = tokio::time::Instant::now() + CHECK_LIB_WITHIN;
    let run = async { spawn_retrying_busy(&mut command, Some(deadline)).await?.wait_with_output().await };
    let ran = match tokio::time::timeout_at(deadline, run).await {
        Err(_) => return Err(format!("the resident library did not load within {} s", CHECK_LIB_WITHIN.as_secs())),
        Ok(Err(err)) => return Err(format!("the dictation worker did not start: {err}")),
        Ok(Ok(ran)) => ran,
    };
    let said: Option<serde_json::Value> = String::from_utf8_lossy(&ran.stdout).lines().rev().find_map(|line| serde_json::from_str(line).ok());
    match said {
        Some(said) if ran.status.success() && said["ok"] == true => Ok(()),
        Some(said) => Err(format!("the resident library does not load on this machine: {}", said["error"].as_str().unwrap_or("it said no"))),
        None => {
            let err = String::from_utf8_lossy(&ran.stderr);
            Err(format!("the resident library does not load on this machine: {}", err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no answer").trim()))
        }
    }
}

/// Parakeet's `worker`, started to check (`--check-lib`) or serve (`--lib`)
/// the library at `lib`. It runs code that is not Pill's, so it inherits
/// nothing of the hub's environment, where keys and client secrets may be:
/// it is given the one variable its loader needs, and on macOS not even that
/// (the library names the one beside it, and the worker loads both by their
/// whole paths).
pub fn worker_command(worker: &Path, flag: &str, lib: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(worker);
    command.arg(crate::dictation_worker::SUBCOMMAND).arg(flag).arg(lib).env_clear();
    #[cfg(not(target_os = "macos"))]
    if let Some(dir) = lib.parent() {
        command.env(LIBRARY_PATH_ENV, library_path(dir));
    }
    // Windows' own libraries are found by it.
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    command
}

/// [`LIBRARY_PATH_ENV`] with `dir` first, before whatever the hub's own
/// environment has there.
#[cfg(not(target_os = "macos"))]
pub fn library_path(dir: &Path) -> std::ffi::OsString {
    library_path_of(dir, std::env::var_os(LIBRARY_PATH_ENV))
}

/// The loader's path with `dir` first, given what the environment has.
pub fn library_path_of(dir: &Path, was: Option<std::ffi::OsString>) -> std::ffi::OsString {
    let mut paths = vec![dir.to_path_buf()];
    paths.extend(was.iter().flat_map(std::env::split_paths).filter(|p| !p.as_os_str().is_empty()));
    std::env::join_paths(paths).unwrap_or_else(|_| dir.as_os_str().to_owned())
}

/// What macOS's loader says when a signed program with the hardened
/// runtime may not load a library signed by another team (or not at all):
/// library validation, which no retry gets past.
const SIGNING_REFUSALS: &[&str] = &["different team id", "library validation", "not valid for use in process", "disallowed by system policy", "code signature invalid", "code signing blocked"];

/// Whether a resident library was refused for how it is signed (macOS
/// library validation): never loadable by this build of the worker.
pub fn signing_refused(why: &str) -> bool {
    let why = why.to_ascii_lowercase();
    SIGNING_REFUSALS.iter().any(|said| why.contains(said))
}

/// The marker kept when this hub's worker may never load Parakeet's
/// resident library (macOS library validation): beside the runners.
pub fn unsupported_marker(data: &Path) -> PathBuf {
    runners_dir(data).join(format!("{RESIDENT_KEY}.unsupported.json"))
}

/// What the marker is kept for: this worker (its program's size and when it
/// was written) and this pin. Another of either is tried again.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Unsupported {
    pub worker_len: u64,
    pub worker_mtime_ms: u64,
    pub pin_version: String,
    pub pin_sha256: String,
    /// Why, as the loader said it.
    #[serde(default)]
    pub why: String,
}

impl Unsupported {
    /// The marker for `worker` and `pin`, if it can be read.
    pub fn of(worker: &Path, pin: &RunnerArchive, why: &str) -> Option<Unsupported> {
        let meta = std::fs::metadata(worker).ok()?;
        let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(Unsupported {
            worker_len: meta.len(),
            worker_mtime_ms: u64::try_from(mtime.as_millis()).unwrap_or(u64::MAX),
            pin_version: pin.version.clone(),
            pin_sha256: pin.sha256.clone(),
            why: why.chars().take(400).collect(),
        })
    }

    fn same(&self, other: &Unsupported) -> bool {
        (self.worker_len, self.worker_mtime_ms, &self.pin_version, &self.pin_sha256) == (other.worker_len, other.worker_mtime_ms, &other.pin_version, &other.pin_sha256)
    }
}

/// Keeps the marker: this program may not load this pin's library.
pub fn mark_unsupported(data: &Path, worker: &Path, pin: &RunnerArchive, why: &str) {
    let Some(marker) = Unsupported::of(worker, pin, why) else { return };
    let path = unsupported_marker(data);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_vec_pretty(&marker) {
        let _ = std::fs::write(path, text);
    }
}

/// Takes the marker away: the library was loaded after all.
pub fn clear_unsupported(data: &Path) {
    let _ = std::fs::remove_file(unsupported_marker(data));
}

/// Whether the marker says this worker may not load this pin's library:
/// kept for this very program and pin. A marker for another (the worker
/// updated, or `pill-dictation-worker` there now where the hub ran it
/// itself; the pin moved) is passed over, and the library tried again.
pub fn resident_unsupported(data: &Path, worker: &Path, pin: &RunnerArchive) -> bool {
    let Some(kept) = std::fs::read(unsupported_marker(data)).ok().and_then(|text| serde_json::from_slice::<Unsupported>(&text).ok()) else { return false };
    Unsupported::of(worker, pin, "").is_some_and(|now| kept.same(&now))
}

/// The variable the loader searches libraries by, set on the worker to its
/// library's folder. None on macOS ([`worker_command`]).
#[cfg(all(unix, not(target_os = "macos")))]
pub const LIBRARY_PATH_ENV: &str = "LD_LIBRARY_PATH";
/// Windows finds a program's libraries on its `PATH`.
#[cfg(windows)]
pub const LIBRARY_PATH_ENV: &str = "PATH";

/// What an install stopped or cut short left in the runners' folder (an
/// archive's `.partial`, a `.staging` or `.old` folder): removed, while no
/// install runs (as the hub's dictation starts, before it serves anything).
/// Whole runners are kept. What a resident runner left behind when a hub
/// was stopped without reaping it goes too: in [`run_dir`] (and the
/// temporary folders a hub of this user's no longer running made for
/// sockets), each `w-<n>.pid`'s `whisper-server`, if it still runs, is
/// ended (`SIGTERM`), and its pid file and socket removed.
pub fn sweep(data: &Path) {
    sweep_installs(&runners_dir(data));
    // No `whisper-server` socket is made on Windows.
    #[cfg(unix)]
    {
        let uid = my_uid();
        sweep_sockets(&run_dir(data), uid);
        for base in [std::env::temp_dir(), PathBuf::from("/tmp")] {
            sweep_temp_in(&base, uid);
        }
    }
}

/// This process's user.
#[cfg(unix)]
fn my_uid() -> u32 {
    // SAFETY: getuid cannot fail.
    unsafe { libc::getuid() }
}

/// Whether a folder's own metadata (never a link's target's) makes it one
/// the hub may sweep in a shared temporary folder: a folder, not a link,
/// owned by `uid`, closed to its group and everyone else. Anyone may make
/// `pill-stt-<uid>-<pid>` in `/tmp`; only the hub's own counts.
#[cfg(unix)]
pub fn is_private_owned_dir_meta(is_dir: bool, owner: u32, mode: u32, uid: u32) -> bool {
    is_dir && owner == uid && mode & 0o077 == 0
}

/// The socket folders left in `base` by hubs of `uid`'s that no longer run
/// (`pill-stt-<uid>-<pid>`, the pid a real one, not this process's, not
/// running): each swept ([`sweep_sockets`]) and removed once empty. An
/// entry that is not a private folder of `uid`'s own
/// ([`is_private_owned_dir_meta`]: a link, another user's, open to others)
/// is never entered.
#[cfg(unix)]
pub fn sweep_temp_in(base: &Path, uid: u32) {
    use std::os::unix::fs::MetadataExt as _;
    let prefix = format!("pill-stt-{uid}-");
    let Ok(entries) = std::fs::read_dir(base) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_prefix(&prefix).and_then(|pid| pid.parse::<i32>().ok()) else { continue };
        if pid <= 1 || pid == std::process::id() as i32 || process_alive(pid) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if !is_private_owned_dir_meta(meta.file_type().is_dir(), meta.uid(), meta.mode(), uid) {
            continue;
        }
        sweep_sockets(&path, uid);
        let _ = std::fs::remove_dir(&path);
    }
}

/// The resident runners' leftovers in one socket folder (a folder of
/// `uid`'s, never a link): each regular `w-<n>.pid`'s `whisper-server`
/// ended, that pid file and its socket removed, then any socket left. A pid
/// file that is not a regular file (a FIFO, a link) is never opened nor
/// removed.
#[cfg(unix)]
fn sweep_sockets(dir: &Path, uid: u32) {
    use std::os::unix::fs::MetadataExt as _;
    let Ok(meta) = std::fs::symlink_metadata(dir) else { return };
    if !meta.file_type().is_dir() || meta.uid() != uid {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<std::fs::DirEntry> = entries.flatten().collect();
    // Pid files first: a server is ended before its socket goes.
    entries.sort_by_key(|entry| !entry.file_name().to_string_lossy().ends_with(".pid"));
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        // The entry's own type: a link is a link, never what it points at.
        let Ok(kind) = entry.file_type() else { continue };
        if !name.starts_with("w-") || kind.is_dir() {
            continue;
        }
        if name.ends_with(".pid") {
            if !kind.is_file() {
                continue;
            }
            if let Some(pid) = read_pid_file(&entry.path(), uid) {
                if process_name(pid).is_some_and(|comm| comm.rsplit('/').next() == Some("whisper-server")) {
                    // SAFETY: a signal to a process checked to be ours to end.
                    unsafe { libc::kill(pid, libc::SIGTERM) };
                    eprintln!("pill-hub: dictation: ended whisper-server {pid}, left by a hub stopped before it could reap it");
                }
            }
            let _ = std::fs::remove_file(entry.path());
            let _ = std::fs::remove_file(entry.path().with_extension("sock"));
        } else if name.ends_with(".sock") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The pid in a pid file, read safely whatever was put in its place: never
/// through a link (`O_NOFOLLOW`), never waiting on a FIFO (`O_NONBLOCK`),
/// only a regular file of `uid`'s (checked on what was opened), and at
/// most 32 bytes of it.
#[cfg(unix)]
fn read_pid_file(path: &Path, uid: u32) -> Option<i32> {
    use std::io::Read as _;
    use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.uid() != uid {
        return None;
    }
    let mut text = String::new();
    file.take(32).read_to_string(&mut text).ok()?;
    text.trim().parse::<i32>().ok().filter(|pid| *pid > 1)
}

/// Whether a process runs.
#[cfg(windows)]
pub fn process_alive(pid: i32) -> bool {
    u32::try_from(pid).is_ok_and(crate::win_os::is_alive)
}

/// Whether a process runs (a zombie does not count).
#[cfg(unix)]
pub fn process_alive(pid: i32) -> bool {
    #[cfg(target_os = "linux")]
    {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            // The state follows the name, which is in parentheses.
            Ok(stat) => stat.rsplit(')').next().and_then(|rest| rest.split_whitespace().next()).is_some_and(|state| state != "Z" && state != "X"),
            Err(_) => false,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        // SAFETY: signal 0 only asks whether the process is there.
        unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
    }
}

/// A running process's name: its program's file name.
#[cfg(windows)]
pub fn process_name(pid: i32) -> Option<String> {
    let image = crate::win_os::process_image_path(u32::try_from(pid).ok()?)?;
    Some(image.file_name()?.to_string_lossy().into_owned())
}

/// A running process's name: `/proc/<pid>/comm` on Linux, `ps` elsewhere.
#[cfg(unix)]
pub fn process_name(pid: i32) -> Option<String> {
    if !process_alive(pid) {
        return None;
    }
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    #[cfg(not(target_os = "linux"))]
    let name = String::from_utf8(std::process::Command::new("ps").args(["-p", &pid.to_string(), "-o", "comm="]).stdin(std::process::Stdio::null()).output().ok()?.stdout).ok()?;
    Some(name.trim().to_owned()).filter(|name| !name.is_empty())
}

/// What an install stopped or cut short left (an archive's `.partial`, a
/// `.staging` or `.old` folder): removed. Whole runners are kept.
pub(crate) fn sweep_installs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let left = name.ends_with(".partial") || (name.starts_with('.') && (name.ends_with(".staging") || name.ends_with(".old")));
        if !left {
            continue;
        }
        let path = entry.path();
        let gone = if entry.file_type().is_ok_and(|kind| kind.is_dir()) { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        if let Err(err) = gone {
            eprintln!("pill-hub: dictation: {}: {err}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    // Some helpers serve Unix-only tests alone (a `/bin/sh` stand-in, modes,
    // signals): unused on other systems.
    #![cfg_attr(not(unix), allow(dead_code, unused_imports))]
    use super::*;

    /// A tar entry written as given, its name never checked: how an archive
    /// made to reach outside its folder is made.
    fn raw(builder: &mut tar::Builder<Vec<u8>>, name: &str, kind: tar::EntryType, link: Option<&str>, data: &[u8]) {
        let mut header = tar::Header::new_gnu();
        let gnu = header.as_gnu_mut().unwrap();
        gnu.name[..name.len()].copy_from_slice(name.as_bytes());
        if let Some(link) = link {
            gnu.linkname[..link.len()].copy_from_slice(link.as_bytes());
        }
        header.set_entry_type(kind);
        header.set_mode(0o755);
        header.set_size(data.len() as u64);
        header.set_cksum();
        builder.append(&header, data).unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-runner-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn gz(tar: Vec<u8>) -> Vec<u8> {
        let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut out, &tar).unwrap();
        out.finish().unwrap()
    }

    fn bz2(tar: Vec<u8>) -> Vec<u8> {
        let mut out = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        std::io::Write::write_all(&mut out, &tar).unwrap();
        out.finish().unwrap()
    }

    fn wanted(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
    }

    /// Only the files named are taken out, under their own names; entries
    /// reaching outside (`..`, an absolute path), links and every other
    /// file are passed over and never written, in tar.bz2 and tar.gz alike.
    #[test]
    fn only_the_named_plain_files_are_taken_and_nothing_reaches_outside() {
        let dir = scratch("extract");
        let outside = dir.join("outside");
        let mut b = tar::Builder::new(Vec::new());
        raw(&mut b, "pkg/", tar::EntryType::Directory, None, b"");
        raw(&mut b, "pkg/bin/sherpa-onnx-offline", tar::EntryType::Regular, None, b"#!/bin/sh\necho hi\n");
        raw(&mut b, "pkg/../outside", tar::EntryType::Regular, None, b"evil");
        raw(&mut b, "../outside", tar::EntryType::Regular, None, b"evil");
        raw(&mut b, &format!("{}", outside.display()), tar::EntryType::Regular, None, b"evil");
        raw(&mut b, "pkg/lib/libx.so.1", tar::EntryType::Symlink, Some("libx.so.1.2"), b"");
        raw(&mut b, "pkg/lib/libx.so.1.2", tar::EntryType::Regular, None, b"ELF lib");
        raw(&mut b, "pkg/bin/other-tool", tar::EntryType::Regular, None, b"not wanted");
        let tar = b.into_inner().unwrap();
        for (format, packed, ext) in [(ArchiveFormat::TarGz, gz(tar.clone()), "tar.gz"), (ArchiveFormat::TarBz2, bz2(tar.clone()), "tar.bz2")] {
            let archive = dir.join(format!("a.{ext}"));
            std::fs::write(&archive, packed).unwrap();
            let into = dir.join(format!("into-{ext}"));
            std::fs::create_dir_all(&into).unwrap();
            let files = extract(&archive, format, "pkg", &wanted(&[("bin/sherpa-onnx-offline", "bin/sherpa-onnx-offline"), ("lib/libx.so.1.2", "lib/libx.so.1")]), &into).unwrap();
            assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["bin/sherpa-onnx-offline", "lib/libx.so.1"], "{ext}");
            assert_eq!(std::fs::read(into.join("lib/libx.so.1")).unwrap(), b"ELF lib", "kept under the name the runner asks for");
            assert!(!std::fs::symlink_metadata(into.join("lib/libx.so.1")).unwrap().file_type().is_symlink());
            assert_eq!(files[0].bytes, 18);
            assert!(!outside.exists() && !dir.parent().unwrap().join("outside").exists(), "{ext}: an entry reached outside");
            assert!(!into.join("bin/other-tool").exists() && !into.join("lib/libx.so.1.2").exists(), "{ext}: only what is named");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A named file that is a link, one there twice, or one missing is
    /// refused; a name reaching outside is never asked for.
    #[test]
    fn a_named_link_a_twice_named_or_a_missing_file_is_refused() {
        let dir = scratch("refuse");
        let into = dir.join("into");
        std::fs::create_dir_all(&into).unwrap();
        let archive = dir.join("a.tar.gz");
        let pack = |entries: &[(&str, tar::EntryType, Option<&str>)]| {
            let mut b = tar::Builder::new(Vec::new());
            for (name, kind, link) in entries {
                raw(&mut b, name, *kind, *link, if *kind == tar::EntryType::Regular { b"x" } else { b"" });
            }
            std::fs::write(&archive, gz(b.into_inner().unwrap())).unwrap();
        };
        let one = wanted(&[("bin/run", "bin/run")]);
        pack(&[("bin/run", tar::EntryType::Symlink, Some("/etc/passwd"))]);
        assert!(extract(&archive, ArchiveFormat::TarGz, "", &one, &into).unwrap_err().contains("not a plain file"));
        pack(&[("bin/run", tar::EntryType::Link, Some("/etc/passwd"))]);
        assert!(extract(&archive, ArchiveFormat::TarGz, "", &one, &into).unwrap_err().contains("not a plain file"));
        let _ = std::fs::remove_dir_all(&into);
        std::fs::create_dir_all(&into).unwrap();
        pack(&[("bin/run", tar::EntryType::Regular, None), ("./bin/run", tar::EntryType::Regular, None)]);
        assert!(extract(&archive, ArchiveFormat::TarGz, "", &one, &into).unwrap_err().contains("twice"));
        let _ = std::fs::remove_dir_all(&into);
        std::fs::create_dir_all(&into).unwrap();
        pack(&[("bin/other", tar::EntryType::Regular, None)]);
        assert!(extract(&archive, ArchiveFormat::TarGz, "", &one, &into).unwrap_err().contains("holds no `bin/run`"));
        for bad in ["../run", "/etc/run", "bin/../../run"] {
            assert!(extract(&archive, ArchiveFormat::TarGz, "", &wanted(&[(bad, "run")]), &into).is_err(), "{bad}");
            assert!(extract(&archive, ArchiveFormat::TarGz, "", &wanted(&[("bin/other", bad)]), &into).is_err(), "{bad}");
        }
        std::fs::write(&archive, b"not an archive at all").unwrap();
        assert!(extract(&archive, ArchiveFormat::TarGz, "", &one, &into).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a zip entry is, as a test packs it.
    enum Zipped<'a> {
        File(&'a [u8]),
        Link(&'a str),
        Dir,
        /// A file whose Unix mode says it is another kind (a FIFO, a folder).
        Mode(u32, &'a [u8]),
    }

    /// A zip archive of these entries, their names written as given.
    fn zip_of(entries: &[(&str, Zipped<'_>)]) -> Vec<u8> {
        use zip::write::SimpleFileOptions;
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let deflated = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).unix_permissions(0o755);
        for (name, kind) in entries {
            match kind {
                Zipped::File(data) => {
                    out.start_file(*name, deflated).unwrap();
                    std::io::Write::write_all(&mut out, data).unwrap();
                }
                Zipped::Link(target) => out.add_symlink(*name, *target, SimpleFileOptions::default()).unwrap(),
                Zipped::Dir => out.add_directory(*name, SimpleFileOptions::default()).unwrap(),
                Zipped::Mode(mode, data) => {
                    out.start_file(*name, SimpleFileOptions::default().external_attributes(mode << 16)).unwrap();
                    std::io::Write::write_all(&mut out, data).unwrap();
                }
            }
        }
        out.finish().unwrap().into_inner()
    }

    /// A zip is read as strictly as a tar: only the files named, under
    /// their own names, are taken out, each a plain file; entries reaching
    /// outside (`..`, an absolute path, a backslash), links and every other
    /// file are passed over and never written, at the archive's root or
    /// under a folder.
    #[test]
    fn a_zip_gives_only_the_named_plain_files_and_nothing_reaches_outside() {
        let dir = scratch("zip-extract");
        let outside = dir.join("outside");
        for root in ["", "ffmpeg-9"] {
            let at = |name: &str| if root.is_empty() { name.to_owned() } else { format!("{root}/{name}") };
            let packed = zip_of(&[
                (at("ffmpeg").as_str(), Zipped::File(b"#!/bin/sh\necho ffmpeg\n")),
                (at("ffprobe").as_str(), Zipped::File(b"#!/bin/sh\necho ffprobe\n")),
                ("../outside", Zipped::File(b"evil")),
                (format!("{}/../outside", if root.is_empty() { "x" } else { root }).as_str(), Zipped::File(b"evil")),
                (outside.display().to_string().as_str(), Zipped::File(b"evil")),
                ("ffmpeg\\..\\..\\outside", Zipped::File(b"evil")),
                (at("lib").as_str(), Zipped::Dir),
                (at("lib/libx.dylib").as_str(), Zipped::Link("/etc/passwd")),
                (at("ffplay").as_str(), Zipped::File(b"not wanted")),
            ]);
            let archive = dir.join("a.zip");
            std::fs::write(&archive, &packed).unwrap();
            let into = dir.join(format!("into-{}", root.len()));
            std::fs::create_dir_all(&into).unwrap();
            {
                let files = extract(&archive, ArchiveFormat::Zip, root, &wanted(&[("ffmpeg", "ffmpeg"), ("ffprobe", "ffprobe")]), &into).unwrap();
                assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["ffmpeg", "ffprobe"], "{root}");
                assert_eq!(files[0].bytes, 22);
                assert_eq!(files[0].sha256, Sha256::digest(b"#!/bin/sh\necho ffmpeg\n").iter().map(|b| format!("{b:02x}")).collect::<String>());
                assert_eq!(std::fs::read(into.join("ffprobe")).unwrap(), b"#!/bin/sh\necho ffprobe\n");
            }
            assert!(!outside.exists() && !dir.parent().unwrap().join("outside").exists(), "{root}: an entry reached outside");
            assert!(!into.join("ffplay").exists() && !into.join("lib").exists(), "{root}: only what is named");
            let mut left: Vec<String> = std::fs::read_dir(&into).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            left.sort();
            assert_eq!(left, ["ffmpeg", "ffprobe"]);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A named zip entry that is a link, a folder or another kind by its
    /// mode, one there twice, one over the most a file may be (as its
    /// header says, or as it is read), or one missing is refused; and so is
    /// a file that is no zip at all, or a name reaching outside asked for.
    #[test]
    fn a_zip_with_a_named_link_a_twice_named_too_large_or_missing_file_is_refused() {
        let dir = scratch("zip-refuse");
        let archive = dir.join("a.zip");
        let fresh = || {
            let into = dir.join("into");
            let _ = std::fs::remove_dir_all(&into);
            std::fs::create_dir_all(&into).unwrap();
            into
        };
        let one = wanted(&[("ffmpeg", "ffmpeg")]);
        let refused = |entries: &[(&str, Zipped<'_>)], most: u64| {
            std::fs::write(&archive, zip_of(entries)).unwrap();
            extract_zip_within(&archive, "", &one, &fresh(), most).unwrap_err()
        };
        assert!(refused(&[("ffmpeg", Zipped::Link("/bin/sh"))], FILE_MOST).contains("not a plain file"));
        assert!(refused(&[("ffmpeg", Zipped::Mode(0o010_644, b"x"))], FILE_MOST).contains("not a plain file"), "a FIFO");
        assert!(refused(&[("ffmpeg", Zipped::Mode(0o040_755, b""))], FILE_MOST).contains("not a plain file"), "a folder by its mode");
        // The same whatever system the archive says made it: MS-DOS, as one
        // written on Windows does, or Unix.
        for system in [zip::System::Dos, zip::System::Unix] {
            let made = |attributes: u32| {
                let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
                out.start_file("ffmpeg", zip::write::SimpleFileOptions::default().system(system).external_attributes(attributes)).unwrap();
                std::io::Write::write_all(&mut out, b"/bin/sh").unwrap();
                std::fs::write(&archive, out.finish().unwrap().into_inner()).unwrap();
                extract_zip_within(&archive, "", &one, &fresh(), FILE_MOST)
            };
            for (kind, mode) in [("a link", 0o120_777), ("a FIFO", 0o010_644), ("a folder", 0o040_755), ("a device", 0o020_644)] {
                assert!(made(mode << 16).unwrap_err().contains("not a plain file"), "{kind}, {system:?}");
                assert!(!dir.join("into").join("ffmpeg").exists(), "{kind}, {system:?}: nothing written");
            }
            assert_eq!(made(0o100_755 << 16).unwrap().len(), 1, "a plain file, {system:?}");
        }
        assert!(refused(&[("ffmpeg", Zipped::File(b"x")), ("./ffmpeg", Zipped::File(b"y"))], FILE_MOST).contains("twice"));
        // Byte-identical names (the writer refuses them, so the second is
        // renamed in place), wanted or not: the reader keeps one, so the
        // archive is refused whole.
        for name in ["ffmpeg", "LICENSE"] {
            let mut packed = zip_of(&[("ffmpeg", Zipped::File(b"x")), ("ffmpez", Zipped::File(b"y")), ("LICENSE", Zipped::File(b"z")), ("LICENSF", Zipped::File(b"w"))]);
            let twin = if name == "ffmpeg" { "ffmpez" } else { "LICENSF" };
            assert!(renamed(&mut packed, twin, name), "the stand-in renames both headers");
            std::fs::write(&archive, &packed).unwrap();
            assert!(extract_zip_within(&archive, "", &one, &fresh(), FILE_MOST).unwrap_err().contains("twice"), "{name}");
            assert!(!dir.join("into").join("ffmpeg").exists(), "{name}: nothing written");
        }
        assert!(refused(&[("ffmpeg", Zipped::File(&[7u8; 100]))], 99).contains("too large"), "over the most, as its header says");
        assert!(refused(&[("ffplay", Zipped::File(b"x"))], FILE_MOST).contains("holds no `ffmpeg`"));
        // Read past the most whatever a header said.
        let into = fresh();
        let mut endless = std::io::Read::take(std::io::repeat(1), 100);
        assert!(take(&mut endless, "ffmpeg", "ffmpeg", &into, 99).unwrap_err().contains("too large"));
        // Not a zip, and names that reach outside, never asked for.
        std::fs::write(&archive, b"not a zip at all").unwrap();
        assert!(extract(&archive, ArchiveFormat::Zip, "", &one, &fresh()).is_err());
        std::fs::write(&archive, zip_of(&[("ffmpeg", Zipped::File(b"x"))])).unwrap();
        for bad in ["../ffmpeg", "/bin/ffmpeg", "bin/../../ffmpeg", "bin\\ffmpeg"] {
            assert!(extract(&archive, ArchiveFormat::Zip, "", &wanted(&[(bad, "ffmpeg")]), &fresh()).is_err(), "{bad}");
            assert!(extract(&archive, ArchiveFormat::Zip, "", &wanted(&[("ffmpeg", bad)]), &fresh()).is_err(), "{bad}");
        }
        assert_eq!(extract(&archive, ArchiveFormat::Zip, "", &one, &fresh()).unwrap().len(), 1, "the same archive, asked rightly");
        // An entry not named is never opened: one packed in a way this hub
        // cannot read (here, a method it does not know) beside the named
        // ones is passed over, as a tar's is; named, it is refused.
        let mut packed = zip_of(&[("ffmpeg", Zipped::File(b"x")), ("LICENSES/odd.txt", Zipped::File(b"stored oddly"))]);
        let odd = unknown_method(&mut packed, "LICENSES/odd.txt");
        assert!(odd, "the stand-in names the method");
        std::fs::write(&archive, &packed).unwrap();
        assert_eq!(extract(&archive, ArchiveFormat::Zip, "", &one, &fresh()).unwrap().len(), 1, "an unread entry never fails the install");
        assert!(extract(&archive, ArchiveFormat::Zip, "", &wanted(&[("LICENSES/odd.txt", "odd.txt")]), &fresh()).is_err(), "named, it is read, and refused");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Renames `from`'s entry in a zip to `to` (of the same length), in its
    /// local header and in the central directory alike. Whether it found
    /// both.
    fn renamed(zip: &mut [u8], from: &str, to: &str) -> bool {
        assert_eq!(from.len(), to.len());
        let mut found = 0;
        for (signature, name_len_at, name_at) in [(0x0403_4b50u32, 26, 30), (0x0201_4b50u32, 28, 46)] {
            let mut at = 0;
            while at + name_at <= zip.len() {
                if u32::from_le_bytes(zip[at..at + 4].try_into().unwrap()) == signature {
                    let len = u16::from_le_bytes(zip[at + name_len_at..at + name_len_at + 2].try_into().unwrap()) as usize;
                    if zip.get(at + name_at..at + name_at + len) == Some(from.as_bytes()) {
                        zip[at + name_at..at + name_at + len].copy_from_slice(to.as_bytes());
                        found += 1;
                    }
                }
                at += 1;
            }
        }
        found == 2
    }

    /// Marks `name`'s entry in a zip as packed with a compression method no
    /// reader knows (99 is AES's marker; 0x7777 none), in its local header
    /// and in the central directory alike. Whether it found both.
    fn unknown_method(zip: &mut [u8], name: &str) -> bool {
        let mut found = 0;
        for (signature, method_at, name_len_at, name_at) in [(0x0403_4b50u32, 8, 26, 30), (0x0201_4b50u32, 10, 28, 46)] {
            let mut at = 0;
            while at + name_at <= zip.len() {
                if u32::from_le_bytes(zip[at..at + 4].try_into().unwrap()) == signature {
                    let len = u16::from_le_bytes(zip[at + name_len_at..at + name_len_at + 2].try_into().unwrap()) as usize;
                    if zip.get(at + name_at..at + name_at + len) == Some(name.as_bytes()) {
                        zip[at + method_at..at + method_at + 2].copy_from_slice(&0x7777u16.to_le_bytes());
                        found += 1;
                    }
                }
                at += 1;
            }
        }
        found == 2
    }

    #[cfg(unix)]
    /// The hub's own `ffmpeg` counts only whole and for this platform, with
    /// its manifest (no runtime: it runs no model); `ffprobe` beside it the
    /// same. The machine's own on the `PATH` comes first; a pin's paths are
    /// checked as a runner's are.
    #[test]
    fn the_hubs_own_ffmpeg_counts_only_whole_and_the_paths_comes_first() {
        use std::os::unix::fs::PermissionsExt as _;
        let data = scratch("ffmpeg-installed");
        let dir = ffmpeg_dir(&data);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["ffmpeg", "ffprobe"] {
            std::fs::write(dir.join(name), b"#!/bin/sh\n").unwrap();
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let none = |_: &str| -> Option<PathBuf> { None };
        assert_eq!((installed_ffmpeg(&data), resolve_ffmpeg_with(none, &data)), (None, None), "no manifest");
        let mut m = manifest(LocalRuntime::ParakeetOnnx, std::env::consts::OS, "ffmpeg", &[("ffmpeg", 10), ("ffprobe", 10)]);
        (m.id, m.runtime) = (FFMPEG_KEY.into(), None);
        let text = serde_json::to_vec(&m).unwrap();
        assert!(!String::from_utf8_lossy(&text).contains("runtime"), "no runtime written for ffmpeg");
        std::fs::write(dir.join(MANIFEST), &text).unwrap();
        assert_eq!(installed_ffmpeg(&data), Some(dir.join("ffmpeg")));
        assert_eq!(installed_ffprobe(&data), Some(dir.join("ffprobe")));
        // The build installed is the pin's only by its archive's SHA-256.
        let mut pin = ffmpeg_catalog()[0].clone();
        pin.sha256 = "0".repeat(64);
        assert!(ffmpeg_matches_pin(&data, &pin));
        pin.sha256 = "1".repeat(64);
        assert!(!ffmpeg_matches_pin(&data, &pin), "another pin: replaced");
        pin.sha256 = "0".repeat(64).to_uppercase();
        assert!(ffmpeg_matches_pin(&data, &pin), "the same sum in capitals");
        assert!(!ffmpeg_matches_pin(&data.join("nowhere"), &pin), "none installed");
        assert_eq!(resolve_ffmpeg_with(none, &data), Some(dir.join("ffmpeg")));
        assert_eq!(resolve_ffprobe_with(none, &data), Some(dir.join("ffprobe")));
        // The machine's own first, each by its own name.
        let system = |name: &str| Some(PathBuf::from(format!("/usr/bin/{name}")));
        assert_eq!(resolve_ffmpeg_with(system, &data), Some(PathBuf::from("/usr/bin/ffmpeg")));
        assert_eq!(resolve_ffprobe_with(system, &data), Some(PathBuf::from("/usr/bin/ffprobe")));
        let only_ffmpeg = |name: &str| (name == "ffmpeg").then(|| PathBuf::from("/usr/bin/ffmpeg"));
        assert_eq!(resolve_ffprobe_with(only_ffmpeg, &data), Some(dir.join("ffprobe")), "each found apart");
        assert_eq!(installed_runner(&data, LocalRuntime::ParakeetOnnx), None, "never taken as a runner");
        // A runner's manifest in its place, another platform's, or a file cut short: not whole.
        let mut other = m.clone();
        other.runtime = Some(LocalRuntime::ParakeetOnnx);
        std::fs::write(dir.join(MANIFEST), serde_json::to_vec(&other).unwrap()).unwrap();
        assert_eq!(installed_ffmpeg(&data), None, "a runner's manifest");
        other = m.clone();
        other.os = "plan9".into();
        std::fs::write(dir.join(MANIFEST), serde_json::to_vec(&other).unwrap()).unwrap();
        assert_eq!(installed_ffmpeg(&data), None, "another platform's");
        std::fs::write(dir.join(MANIFEST), &text).unwrap();
        std::fs::write(dir.join("ffprobe"), b"cut").unwrap();
        assert_eq!((installed_ffmpeg(&data), installed_ffprobe(&data)), (None, None), "a file cut short");
        std::fs::write(dir.join("ffprobe"), b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(dir.join("ffmpeg"), std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(installed_ffmpeg(&data), None, "not executable");
        // A manifest from before `runtime` was optional reads as it did.
        let old = serde_json::json!({"id": "whisper_ggml", "runtime": "whisper_ggml", "version": "b5907", "os": "linux", "arch": "x86_64", "binary": "whisper-cli",
            "sha256": "0", "bytes": 1, "files": [], "installed_at": 0});
        let read: RunnerManifest = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(read.runtime, Some(LocalRuntime::WhisperGgml));
        assert_eq!(serde_json::to_value(&read).unwrap(), old, "written as before");
        // Pins: every real one may be installed; one reaching outside may not.
        for pin in ffmpeg_catalog() {
            ffmpeg_pin_ok(&pin).unwrap();
        }
        let mut bad = ffmpeg_catalog()[0].clone();
        bad.extra_binaries = vec!["../ffprobe".into()];
        assert!(ffmpeg_pin_ok(&bad).is_err());
        bad.extra_binaries = vec!["ffmpeg".into()];
        assert!(ffmpeg_pin_ok(&bad).unwrap_err().contains("twice"));
        bad.extra_binaries = vec![MANIFEST.into()];
        assert!(ffmpeg_pin_ok(&bad).is_err());
        bad = ffmpeg_catalog()[0].clone();
        bad.sha256 = "nope".into();
        assert!(ffmpeg_pin_ok(&bad).is_err());
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The pinned `ffmpeg` builds, unless a test stands in for the runners:
    /// then none, so it never fetches one from the internet; named in
    /// their place, those named.
    #[test]
    fn a_test_standing_in_for_runners_pins_no_ffmpeg() {
        assert_eq!(ffmpeg_of(None, false), ffmpeg_catalog());
        assert!(ffmpeg_of(None, true).is_empty());
        let dir = scratch("ffmpeg-env");
        let given = vec![ffmpeg_catalog()[0].clone()];
        std::fs::write(dir.join("ffmpeg.json"), serde_json::to_vec(&given).unwrap()).unwrap();
        assert_eq!(ffmpeg_of(Some(dir.join("ffmpeg.json").into_os_string()), true), given);
        assert_eq!(ffmpeg_of(Some(dir.join("ffmpeg.json").into_os_string()), false), given);
        assert!(ffmpeg_of(Some(dir.join("none.json").into_os_string()), false).is_empty(), "unreadable: none");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn manifest(runtime: LocalRuntime, os: &str, binary: &str, files: &[(&str, u64)]) -> RunnerManifest {
        RunnerManifest {
            id: runtime.key().into(),
            runtime: Some(runtime),
            version: "v0".into(),
            os: os.into(),
            arch: std::env::consts::ARCH.into(),
            binary: binary.into(),
            sha256: "0".repeat(64),
            bytes: 1,
            files: files.iter().map(|(path, bytes)| RunnerFile { path: (*path).into(), sha256: String::new(), bytes: *bytes }).collect(),
            installed_at: 0,
        }
    }

    #[cfg(unix)]
    /// A runner the hub installed counts only whole: its manifest for this
    /// platform, every file at its size, the runner executable.
    #[test]
    fn an_installed_runner_counts_only_whole_and_for_this_platform() {
        use std::os::unix::fs::PermissionsExt as _;
        let data = scratch("installed");
        let dir = runner_dir(&data, LocalRuntime::ParakeetOnnx);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let bin = dir.join("bin/sherpa-onnx-offline");
        std::fs::write(&bin, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let write = |m: &RunnerManifest| std::fs::write(dir.join(MANIFEST), serde_json::to_vec(m).unwrap()).unwrap();
        assert_eq!(installed_runner(&data, LocalRuntime::ParakeetOnnx), None, "no manifest");
        write(&manifest(LocalRuntime::ParakeetOnnx, std::env::consts::OS, "bin/sherpa-onnx-offline", &[("bin/sherpa-onnx-offline", 10)]));
        assert_eq!(installed_runner(&data, LocalRuntime::ParakeetOnnx), Some(bin.clone()));
        assert_eq!(installed_runner(&data, LocalRuntime::WhisperGgml), None);
        write(&manifest(LocalRuntime::ParakeetOnnx, "plan9", "bin/sherpa-onnx-offline", &[("bin/sherpa-onnx-offline", 10)]));
        assert_eq!(installed_runner(&data, LocalRuntime::ParakeetOnnx), None, "another platform's, after a move");
        write(&manifest(LocalRuntime::ParakeetOnnx, std::env::consts::OS, "bin/sherpa-onnx-offline", &[("bin/sherpa-onnx-offline", 11)]));
        assert_eq!(installed_runner(&data, LocalRuntime::ParakeetOnnx), None, "a file cut short");
        write(&manifest(LocalRuntime::ParakeetOnnx, std::env::consts::OS, "../../bin/sh", &[]));
        assert_eq!(installed_runner(&data, LocalRuntime::ParakeetOnnx), None, "a runner outside its folder");
        write(&manifest(LocalRuntime::ParakeetOnnx, std::env::consts::OS, "bin/sherpa-onnx-offline", &[("bin/sherpa-onnx-offline", 10)]));
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(installed_runner(&data, LocalRuntime::ParakeetOnnx), None, "not executable");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[cfg(unix)]
    /// `whisper-server` counts only beside a whole runner whose manifest
    /// names it, executable: a runner installed before it was kept (its
    /// manifest naming `whisper-cli` alone) still counts as the runner,
    /// and says it lacks the server. Parakeet's resident library counts
    /// only in its own folder with its own manifest, never executable.
    #[test]
    fn whisper_server_and_the_resident_library_count_only_whole() {
        use std::os::unix::fs::PermissionsExt as _;
        let data = scratch("extra");
        let dir = runner_dir(&data, LocalRuntime::WhisperGgml);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["whisper-cli", "whisper-server"] {
            std::fs::write(dir.join(name), b"#!/bin/sh\n").unwrap();
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let write = |m: &RunnerManifest| std::fs::write(dir.join(MANIFEST), serde_json::to_vec(m).unwrap()).unwrap();
        let mut pin = pill_proto::dictation::runner_catalog().into_iter().find(|p| p.runtime == LocalRuntime::WhisperGgml).unwrap();
        (pin.os, pin.arch) = (std::env::consts::OS.into(), std::env::consts::ARCH.into());
        // From before: `whisper-cli` alone.
        write(&manifest(LocalRuntime::WhisperGgml, std::env::consts::OS, "whisper-cli", &[("whisper-cli", 10)]));
        assert_eq!(installed_runner(&data, LocalRuntime::WhisperGgml), Some(dir.join("whisper-cli")), "a manifest from before reads as it did");
        assert_eq!(installed_extra_binary(&data, LocalRuntime::WhisperGgml, "whisper-server"), None);
        assert!(!has_every_binary(&data, &pin));
        write(&manifest(LocalRuntime::WhisperGgml, std::env::consts::OS, "whisper-cli", &[("whisper-cli", 10), ("whisper-server", 10)]));
        assert_eq!(installed_extra_binary(&data, LocalRuntime::WhisperGgml, "whisper-server"), Some(dir.join("whisper-server")));
        assert!(has_every_binary(&data, &pin));
        assert_eq!(installed_extra_binary(&data, LocalRuntime::WhisperGgml, "whisper-cli"), None, "the runner is not an extra");
        std::fs::set_permissions(dir.join("whisper-server"), std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(installed_extra_binary(&data, LocalRuntime::WhisperGgml, "whisper-server"), None, "not executable");
        std::fs::write(dir.join("whisper-server"), b"cut").unwrap();
        assert_eq!(installed_runner(&data, LocalRuntime::WhisperGgml), None, "a file cut short: the runner is not whole");

        let resident = resident_dir(&data);
        std::fs::create_dir_all(resident.join("lib")).unwrap();
        std::fs::write(resident.join("lib/libsherpa-onnx-c-api.so"), b"0123456789").unwrap();
        let mut m = manifest(LocalRuntime::ParakeetOnnx, std::env::consts::OS, "lib/libsherpa-onnx-c-api.so", &[("lib/libsherpa-onnx-c-api.so", 10)]);
        std::fs::write(resident.join(MANIFEST), serde_json::to_vec(&m).unwrap()).unwrap();
        assert_eq!(installed_resident_lib(&data), None, "a runner's manifest is not the resident library's");
        m.id = RESIDENT_KEY.into();
        std::fs::write(resident.join(MANIFEST), serde_json::to_vec(&m).unwrap()).unwrap();
        assert_eq!(installed_resident_lib(&data), Some(resident.join("lib/libsherpa-onnx-c-api.so")));
        assert_eq!(installed_runner(&data, LocalRuntime::ParakeetOnnx), None, "never taken as Parakeet's runner");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The worker's library folder goes first on the loader's path, before
    /// what the hub's own environment had, never in its place.
    #[test]
    fn the_library_folder_is_put_first_never_in_place_of_the_path() {
        let dir = Path::new("/data/runners/parakeet_onnx_resident/lib");
        assert_eq!(library_path_of(dir, None), dir.as_os_str());
        assert_eq!(library_path_of(dir, Some("/opt/cuda/lib:/usr/local/lib".into())), "/data/runners/parakeet_onnx_resident/lib:/opt/cuda/lib:/usr/local/lib");
        assert_eq!(library_path_of(dir, Some("".into())), dir.as_os_str());
    }

    /// The worker inherits none of the hub's environment, whatever is in it:
    /// it says what it was given.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_worker_is_given_nothing_of_the_hubs_environment() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("pill-dictation-worker-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let worker = dir.join("worker");
        std::fs::write(&worker, "#!/bin/sh\necho \"$*\"\nexec /usr/bin/env\n").unwrap();
        std::fs::set_permissions(&worker, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(std::env::var_os("PATH").is_some() && std::env::var_os("CARGO_MANIFEST_DIR").is_some(), "this process has some to pass on");
        let lib = dir.join("lib/libsherpa-onnx-c-api");
        for flag in ["--check-lib", "--lib"] {
            let mut command = worker_command(&worker, flag, &lib);
            command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped());
            let ran = spawn_retrying_busy(&mut command, None).await.unwrap().wait_with_output().await.unwrap();
            let said = String::from_utf8(ran.stdout).unwrap();
            let (args, given) = said.split_once('\n').unwrap();
            assert_eq!(args, format!("dictation-worker {flag} {}", lib.display()));
            // What `sh` sets for itself aside.
            let given: Vec<&str> = given.lines().filter(|line| !["PWD=", "OLDPWD=", "SHLVL=", "_="].iter().any(|own| line.starts_with(own))).collect();
            #[cfg(target_os = "macos")]
            assert_eq!(given, [""; 0]);
            #[cfg(not(target_os = "macos"))]
            assert_eq!(given, [format!("{LIBRARY_PATH_ENV}={}", library_path(lib.parent().unwrap()).to_string_lossy())]);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// macOS's library validation is told apart from any other failure to
    /// load; the marker holds for this very program and pin alone, and is
    /// passed over once the hub's program is rebuilt or the pin moves.
    #[test]
    fn a_signing_refusal_is_kept_for_this_program_and_pin_alone() {
        for said in [
            "dlopen(/x/libsherpa-onnx-c-api.dylib, 0x0002): tried: '/x/libsherpa-onnx-c-api.dylib' (code signature in <1F2E> '/x/libsherpa-onnx-c-api.dylib' not valid for use in process: mapping process and mapped file (non-platform) have different Team IDs)",
            "Library Validation failed: Rejecting '/x/libonnxruntime.dylib'",
            "code signing blocked mmap() of '/x/lib.dylib'",
        ] {
            assert!(signing_refused(said), "{said}");
        }
        for said in ["libgomp.so.1: cannot open shared object file", "the library is sherpa-onnx `2.0.4`, not 2.0.3", "did not load within 5 s"] {
            assert!(!signing_refused(said), "{said}");
        }
        let data = scratch("unsupported");
        let worker = data.join("pill-hub");
        std::fs::write(&worker, b"a hub").unwrap();
        let mut pin = resident_runner_catalog()[0].clone();
        assert!(!resident_unsupported(&data, &worker, &pin), "no marker");
        mark_unsupported(&data, &worker, &pin, "not valid for use in process");
        assert!(unsupported_marker(&data).exists());
        assert!(resident_unsupported(&data, &worker, &pin), "the same program and pin");
        let kept: Unsupported = serde_json::from_slice(&std::fs::read(unsupported_marker(&data)).unwrap()).unwrap();
        assert_eq!((kept.worker_len, kept.pin_sha256.as_str()), (5, pin.sha256.as_str()));
        // The hub rebuilt (written again, another size and time).
        std::fs::write(&worker, b"a newer hub").unwrap();
        assert!(!resident_unsupported(&data, &worker, &pin), "another build of the hub tries again");
        // Refused in the hub's own program, then a release with
        // `pill-dictation-worker` beside it: tried again there.
        mark_unsupported(&data, &worker, &pin, "not valid for use in process");
        let beside = data.join("pill-dictation-worker");
        std::fs::write(&beside, b"a worker").unwrap();
        assert!(resident_unsupported(&data, &worker, &pin) && !resident_unsupported(&data, &beside, &pin), "another worker tries again");
        clear_unsupported(&data);
        assert!(!unsupported_marker(&data).exists());
        mark_unsupported(&data, &worker, &pin, "not valid for use in process");
        let file = std::fs::File::options().write(true).open(&worker).unwrap();
        file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60)).unwrap();
        assert!(!resident_unsupported(&data, &worker, &pin), "the same size written again later tries again");
        mark_unsupported(&data, &worker, &pin, "not valid for use in process");
        pin.sha256 = "1".repeat(64);
        assert!(!resident_unsupported(&data, &worker, &pin), "another pin tries again");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// `pill-dictation-worker` takes on a Mac the files of the very archives
    /// the hub installs: a pin moved here is moved there too.
    #[test]
    fn the_worker_is_pinned_to_the_macs_archives_the_hub_installs() {
        let pins = resident_runner_catalog();
        let macs: Vec<_> = pins.iter().filter(|pin| pin.os == "macos").collect();
        assert_eq!(macs.len(), crate::dictation_worker::pins::MACOS.len());
        for theirs in &crate::dictation_worker::pins::MACOS {
            let ours = macs.iter().find(|pin| pin.arch == theirs.arch).unwrap();
            assert_eq!(ours.sha256, theirs.archive_sha256, "{}: read each file's SHA-256 out of the new archive", theirs.arch);
            let mut kept: Vec<&str> = Pin::of_runner(ours).files.iter().map(|&(_, to)| to.rsplit('/').next().unwrap()).collect();
            kept.sort_unstable();
            assert_eq!(kept, theirs.files.map(|(name, _)| name), "{}", theirs.arch);
            assert_eq!(ours.version, format!("v{}", crate::dictation_worker::ABI_VERSION));
        }
    }

    /// The pinned resident libraries, unless a test stands in for the
    /// runners: then none, so it never fetches one from the internet;
    /// named in their place, those named.
    #[test]
    fn a_test_standing_in_for_runners_pins_no_resident_library() {
        assert_eq!(resident_runners_of(None, false), resident_runner_catalog());
        assert!(resident_runners_of(None, true).is_empty());
        let dir = scratch("resident-env");
        let given = vec![resident_runner_catalog()[0].clone()];
        std::fs::write(dir.join("libs.json"), serde_json::to_vec(&given).unwrap()).unwrap();
        assert_eq!(resident_runners_of(Some(dir.join("libs.json").into_os_string()), true), given);
        assert!(resident_runners_of(Some(dir.join("none.json").into_os_string()), false).is_empty(), "unreadable: none");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// A runner that cannot load its libraries is said so before it is
    /// kept; one that starts is taken whatever its `--help` says.
    #[tokio::test]
    async fn a_runner_that_cannot_start_here_is_said_so() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = scratch("starts");
        let script = |name: &str, body: &str| {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let broken = script("broken", "echo './whisper-cli: error while loading shared libraries: libgomp.so.1: cannot open shared object file' >&2; exit 127");
        assert!(starts(&broken).await.unwrap_err().contains("libgomp.so.1"));
        // A C or C++ library too old for it.
        let old_glibc = script("old-glibc", "echo \"./sherpa-onnx-offline: /lib/x86_64-linux-gnu/libc.so.6: version 'GLIBC_2.34' not found (required by ./sherpa-onnx-offline)\" >&2; exit 1");
        assert!(starts(&old_glibc).await.unwrap_err().contains("GLIBC_2.34"));
        let old_cxx = script("old-cxx", "echo \"./whisper-cli: /lib/libstdc++.so.6: version 'GLIBCXX_3.4.30' not found (required by ./libwhisper.so.1)\" >&2; exit 1");
        assert!(starts(&old_cxx).await.unwrap_err().contains("GLIBCXX_3.4.30"));
        let symbol = script("symbol", "echo './whisper-cli: symbol lookup error: ./libggml.so.1: undefined symbol: ggml_backend_load' >&2; exit 127");
        assert!(starts(&symbol).await.unwrap_err().contains("symbol lookup error"));
        // macOS's loader, and a file for another machine.
        let mac = script("mac", "echo 'dyld[123]: Symbol not found: _ggml_init' >&2; exit 134");
        assert!(starts(&mac).await.unwrap_err().contains("Symbol not found"));
        let other = script("other", "echo './sherpa-onnx-offline: Exec format error' >&2; exit 126");
        assert!(starts(&other).await.unwrap_err().contains("Exec format error"));
        // Killed as it starts: a code signature refused (SIGKILL), an
        // instruction this CPU lacks (SIGILL).
        for (name, signal) in [("killed", "KILL"), ("illegal", "ILL")] {
            let killed = script(name, &format!("kill -{signal} $$"));
            let why = starts(&killed).await.unwrap_err();
            assert!(why.contains("stopped by signal"), "{name}: {why}");
        }
        assert!(starts(&script("fine", "echo usage >&2; exit 1")).await.is_ok());
        assert!(starts(&dir.join("none")).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A script at `name` in `dir` that runs, and a handle holding it open
    /// for writing: Linux refuses to run it (`ETXTBSY`) until that closes.
    #[cfg(target_os = "linux")]
    fn held_open(dir: &Path, name: &str) -> (PathBuf, std::fs::File) {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\necho usage\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let held = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        let refused = std::process::Command::new(&path).spawn().map(|_| ()).unwrap_err();
        assert_eq!(refused.raw_os_error(), Some(libc::ETXTBSY), "{refused}");
        (path, held)
    }

    /// A runner still held open for writing as it is first run (by a child
    /// another thread forked while it was written) starts once let go of.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_runner_busy_for_a_moment_starts_once_it_is_let_go() {
        let dir = scratch("busy-moment");
        let (path, held) = held_open(&dir, "runner");
        let letting_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(80));
            drop(held);
        });
        assert_eq!(starts(&path).await, Ok(()));
        letting_go.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One never let go of is an error once the tries, or the time, are
    /// used up: never taken for a runner that started. The clock is paused,
    /// so each wait is exactly the backoff slept.
    #[cfg(target_os = "linux")]
    #[tokio::test(start_paused = true)]
    async fn a_runner_that_stays_busy_is_an_error_within_its_bounds() {
        let dir = scratch("busy-for-good");
        let (path, held) = held_open(&dir, "runner");
        let within = |began: tokio::time::Instant, most: std::time::Duration| {
            let took = began.elapsed();
            // Tokio's timer rounds each sleep up to a millisecond.
            assert!(took >= most && took <= most + std::time::Duration::from_millis(u64::from(BUSY_RETRIES)), "{took:?} of {most:?}");
        };
        let began = tokio::time::Instant::now();
        let why = starts(&path).await.unwrap_err();
        assert!(why.starts_with("the runner does not start on this machine: ") && why.contains("os error 26"), "{why}");
        within(began, BUSY_BACKOFF * BUSY_RETRIES);
        // Never past a deadline sooner than that.
        let began = tokio::time::Instant::now();
        let deadline = std::time::Duration::from_millis(50);
        let err = spawn_retrying_busy(&mut tokio::process::Command::new(&path), Some(began + deadline)).await.unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::ETXTBSY), "{err}");
        within(began, deadline);
        // Any other refusal is said at once.
        let began = tokio::time::Instant::now();
        let err = spawn_retrying_busy(&mut tokio::process::Command::new(dir.join("none")), None).await.unwrap_err();
        assert_eq!((err.kind(), began.elapsed()), (std::io::ErrorKind::NotFound, std::time::Duration::ZERO));
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod sweep_tests {
    use super::*;

    /// What an install cut short left is removed; a whole runner is kept.
    #[test]
    fn what_an_install_cut_short_left_is_swept_and_whole_runners_kept() {
        let data = std::env::temp_dir().join(format!("pill-runner-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let dir = runners_dir(&data);
        for folder in [".parakeet_onnx.7.staging/bin", ".whisper_ggml.3.old", "parakeet_onnx/bin", ".ffmpeg.4.staging", ".ffmpeg.5.old"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        std::fs::write(dir.join("parakeet_onnx.7.partial"), b"half an archive").unwrap();
        std::fs::write(dir.join("ffmpeg.4.partial"), b"half a zip").unwrap();
        // A resident runner's socket left by a hub stopped without reaping it.
        let run = run_dir(&data);
        std::fs::create_dir_all(&run).unwrap();
        std::fs::write(run.join("w-3.sock"), b"").unwrap();
        std::fs::write(run.join("kept.txt"), b"").unwrap();
        std::fs::create_dir_all(dir.join(".parakeet_onnx_resident.9.staging/lib")).unwrap();
        std::fs::write(dir.join("parakeet_onnx/bin/sherpa-onnx-offline"), b"#!").unwrap();
        std::fs::write(dir.join("parakeet_onnx/runner.json"), b"{}").unwrap();
        sweep(&data);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["parakeet_onnx"]);
        assert!(!run.join("w-3.sock").exists() && run.join("kept.txt").exists());
        assert!(dir.join("parakeet_onnx/bin/sherpa-onnx-offline").exists());
        sweep(&data.join("nowhere"));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[cfg(unix)]
    /// Only a private folder of this user's own is ever swept in a shared
    /// temporary folder: a link, another user's, or one open to others is
    /// not.
    #[test]
    fn only_a_private_folder_of_ones_own_counts() {
        let uid = my_uid();
        assert!(is_private_owned_dir_meta(true, uid, 0o40700, uid));
        assert!(!is_private_owned_dir_meta(true, uid, 0o40755, uid), "open to others");
        assert!(!is_private_owned_dir_meta(true, uid, 0o40770, uid), "open to its group");
        assert!(!is_private_owned_dir_meta(true, uid.wrapping_add(1), 0o40700, uid), "another user's");
        assert!(!is_private_owned_dir_meta(false, uid, 0o120700, uid), "a link, or not a folder");
    }

    #[cfg(unix)]
    /// What another local user plants in a shared temporary folder is
    /// never trusted: a folder open to others, a link to another folder
    /// (whose files stay whole), a FIFO or a link to `/dev/zero` as a pid
    /// file (passed over at once, never opened to wait or read without
    /// end), or a name whose pid is not a real one. A private folder of
    /// one's own left by a hub no longer running is swept as before.
    #[test]
    fn planted_folders_links_and_fifos_in_tmp_are_never_trusted() {
        use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _};
        let base = std::env::temp_dir().join(format!("pill-sweep-tmp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let uid = my_uid();
        // Pids past any pid_max: never running.
        let gone = |n: u32| base.join(format!("pill-stt-{uid}-{}", 99_999_000 + n));
        let private = |path: &Path| {
            std::fs::create_dir_all(path).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        };
        // Open to others.
        let open = gone(1);
        std::fs::create_dir_all(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(open.join("w-1.sock"), b"").unwrap();
        // A link to a victim's folder.
        let victim = base.join("victim");
        private(&victim);
        std::fs::write(victim.join("w-1.pid"), b"1\n").unwrap();
        std::fs::write(victim.join("w-1.sock"), b"").unwrap();
        std::os::unix::fs::symlink(&victim, gone(2)).unwrap();
        // A FIFO and a link to /dev/zero as pid files, beside a real one.
        let own = gone(3);
        private(&own);
        let fifo = own.join("w-1.pid");
        let name = std::ffi::CString::new(fifo.as_os_str().to_str().unwrap()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        std::os::unix::fs::symlink("/dev/zero", own.join("w-2.pid")).unwrap();
        std::fs::write(own.join("w-3.pid"), b"99999990\n").unwrap();
        std::fs::write(own.join("w-3.sock"), b"").unwrap();
        // Pids that are not real ones.
        let (zero, negative) = (base.join(format!("pill-stt-{uid}-0")), base.join(format!("pill-stt-{uid}--1")));
        for dir in [&zero, &negative] {
            private(dir);
            std::fs::write(dir.join("w-9.sock"), b"").unwrap();
        }
        // Done at once, however long a FIFO or /dev/zero would hold it.
        let (done, waited) = std::sync::mpsc::channel();
        let swept = base.clone();
        std::thread::spawn(move || {
            sweep_temp_in(&swept, uid);
            let _ = done.send(());
        });
        waited.recv_timeout(std::time::Duration::from_secs(10)).expect("the sweep never hung");
        assert!(open.join("w-1.sock").exists(), "a folder open to others is never entered");
        assert!(victim.join("w-1.pid").exists() && victim.join("w-1.sock").exists(), "a link's target is never touched");
        assert!(std::fs::symlink_metadata(gone(2)).unwrap().file_type().is_symlink(), "the link itself is left");
        assert!(std::fs::symlink_metadata(&fifo).unwrap().file_type().is_fifo(), "a FIFO is never opened nor removed");
        assert!(std::fs::symlink_metadata(own.join("w-2.pid")).unwrap().file_type().is_symlink(), "a link is never followed nor removed");
        assert!(!own.join("w-3.pid").exists() && !own.join("w-3.sock").exists(), "the real pid file and its socket are swept");
        assert!(zero.join("w-9.sock").exists() && negative.join("w-9.sock").exists(), "not a real pid: never entered");
        // A pid file of one's own read safely: at most 32 bytes, a number.
        std::fs::write(own.join("w-4.pid"), format!("{}\n", "9".repeat(64))).unwrap();
        assert_eq!(read_pid_file(&own.join("w-4.pid"), uid), None);
        std::fs::write(own.join("w-4.pid"), b"4242\n").unwrap();
        assert_eq!(read_pid_file(&own.join("w-4.pid"), uid), Some(4242));
        assert_eq!(read_pid_file(&own.join("w-2.pid"), uid), None, "never through a link");
        assert_eq!(read_pid_file(&fifo, uid), None, "never a FIFO");
        assert_eq!(read_pid_file(&own.join("w-4.pid"), uid.wrapping_add(1)), None, "never another user's");
        // A socket folder that is a link is never swept either.
        let linked_run = base.join("run-link");
        std::os::unix::fs::symlink(&victim, &linked_run).unwrap();
        sweep_sockets(&linked_run, uid);
        assert!(victim.join("w-1.pid").exists() && victim.join("w-1.sock").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
