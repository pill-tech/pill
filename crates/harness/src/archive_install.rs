//! managed installs for acp agents distributed as prebuilt archives (the
//! ACP registry's `binary` distribution), such as Google's Antigravity
//! server: a zip, a tarball, or (a URL with no archive suffix) the
//! executable itself.
//!
//! same contract as the npm installs in [`crate::adapter_install`]: the pinned
//! archive lands ONCE in `~/.zeron/adapters/<name>/<version>`, extraction runs
//! in a `.tmp-*` sibling that is renamed into place only after the entry
//! resolves and the marker is written, so a killed download never passes for
//! a working install. The archive itself waits beside that folder, never in it
//! ([`StagedDownload`]): no entry can unpack over the file being read.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use sha2::{Digest, Sha512};
use tokio::io::AsyncWriteExt;
use zip::HasZipMetadata as _;

use crate::HarnessError;
use crate::adapter_install::{OK_MARKER, adapters_root, install_lock};

/// a pinned archive: where to fetch it and which file inside runs the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchivePin {
    pub name: &'static str,
    pub version: &'static str,
    pub url: &'static str,
    /// path of the executable relative to the archive root.
    pub entry: &'static str,
    pub sha512: &'static str,
}

/// multi-hundred-megabyte archives outlast any whole-request deadline on a
/// slow link, so only a stalled stream counts as a failure.
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_ARCHIVE_BYTES: u64 = 768 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 4_096;

/// an archive release whose integrity is proven after extraction (by a
/// vendor code signature) rather than by a digest pinned in zeron's source.
pub struct VerifiedRelease<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub url: &'a str,
    pub entry: &'a str,
    /// written as the install marker once verification passes.
    pub marker: &'a str,
}

struct Source<'a> {
    name: &'a str,
    version: &'a str,
    url: &'a str,
    entry: &'a str,
    sha512: Option<&'a str>,
    marker: &'a str,
    /// [`DOWNLOAD_RETRY_DELAYS`], or a test's shorter pauses.
    retry_delays: &'a [Duration],
    /// [`STALL_TIMEOUT`], or a test's shorter wait.
    stall_timeout: Duration,
}

impl<'a> From<&'a ArchivePin> for Source<'a> {
    fn from(pin: &'a ArchivePin) -> Self {
        Self {
            name: pin.name,
            version: pin.version,
            url: pin.url,
            entry: pin.entry,
            sha512: Some(pin.sha512),
            marker: pin.sha512,
            retry_delays: DOWNLOAD_RETRY_DELAYS,
            stall_timeout: STALL_TIMEOUT,
        }
    }
}

impl<'a> From<&'a VerifiedRelease<'a>> for Source<'a> {
    fn from(release: &'a VerifiedRelease<'a>) -> Self {
        Self {
            name: release.name,
            version: release.version,
            url: release.url,
            entry: release.entry,
            sha512: None,
            marker: release.marker,
            retry_delays: DOWNLOAD_RETRY_DELAYS,
            stall_timeout: STALL_TIMEOUT,
        }
    }
}

fn install_dir(name: &str, version: &str) -> Option<PathBuf> {
    adapters_root().map(|root| root.join(name).join(version))
}

/// the entry of a completed install whose marker matches, `None` when absent.
pub fn installed_entry_with_marker(
    name: &str,
    version: &str,
    entry: &str,
    marker: &str,
) -> Option<PathBuf> {
    let dir = install_dir(name, version)?;
    if std::fs::read_to_string(dir.join(OK_MARKER)).ok()?.trim() != marker {
        return None;
    }
    let entry = dir.join(entry);
    entry.is_file().then_some(entry)
}

/// the entry of a completed install, `None` when absent.
pub fn installed_entry(pin: &ArchivePin) -> Option<PathBuf> {
    installed_entry_with_marker(pin.name, pin.version, pin.entry, pin.sha512)
}

/// the marker of every completed-looking version directory under `name`.
pub(crate) fn installed_versions(name: &str) -> Vec<(String, String)> {
    let Some(root) = adapters_root().map(|root| root.join(name)) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let version = entry.file_name().into_string().ok()?;
            let marker = std::fs::read_to_string(entry.path().join(OK_MARKER)).ok()?;
            Some((version, marker.trim().to_owned()))
        })
        .collect()
}

pub async fn ensure_installed(
    pin: ArchivePin,
    display_name: &str,
) -> Result<PathBuf, HarnessError> {
    install(Source::from(&pin), display_name, |_| async { Ok(()) }).await
}

/// install a release that has no pinned digest. `verify` inspects the
/// extracted tree before it is committed; any error discards the download.
pub async fn install_verified<F, Fut>(
    release: &VerifiedRelease<'_>,
    display_name: &str,
    verify: F,
) -> Result<PathBuf, HarnessError>
where
    F: FnOnce(PathBuf) -> Fut,
    Fut: std::future::Future<Output = Result<(), HarnessError>>,
{
    install(Source::from(release), display_name, verify).await
}

async fn install<F, Fut>(
    source: Source<'_>,
    display_name: &str,
    verify: F,
) -> Result<PathBuf, HarnessError>
where
    F: FnOnce(PathBuf) -> Fut,
    Fut: std::future::Future<Output = Result<(), HarnessError>>,
{
    let installed =
        || installed_entry_with_marker(source.name, source.version, source.entry, source.marker);
    if let Some(entry) = installed() {
        return Ok(entry);
    }
    let _guard = install_lock().lock().await;
    if let Some(entry) = installed() {
        return Ok(entry);
    }

    let root = adapters_root().ok_or_else(|| {
        HarnessError::Install("cannot locate an adapters directory (HOME is unset)".into())
    })?;
    let final_dir = install_dir(source.name, source.version).expect("root resolved");
    let tmp_dir = root.join(format!(
        ".tmp-{}-{}-{}",
        source.name,
        source.version,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir)?;
    tracing::info!(
        target: "zeron_harness::adapter_install",
        url = source.url,
        dir = %tmp_dir.display(),
        "installing {display_name} ACP server"
    );
    let prepared = match download_and_extract(&source, &tmp_dir, display_name).await {
        Ok(()) => verify(tmp_dir.clone()).await,
        Err(error) => Err(error),
    };
    if let Err(error) = prepared {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(error);
    }
    std::fs::write(tmp_dir.join(OK_MARKER), format!("{}\n", source.marker))?;
    if let Some(parent) = final_dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if crate::adapter_install::rename_into_place(&tmp_dir, &final_dir)
        .await
        .is_err()
    {
        if installed().is_none() {
            let _ = std::fs::remove_dir_all(&final_dir);
            crate::adapter_install::rename_into_place(&tmp_dir, &final_dir).await?;
        } else {
            let _ = std::fs::remove_dir_all(&tmp_dir);
        }
    }
    installed().ok_or_else(|| {
        HarnessError::Install(format!(
            "install of the {display_name} ACP server {} finished but {} did not resolve",
            source.version, source.entry
        ))
    })
}

/// where an install's download waits while it unpacks into `dir`: a file
/// beside `dir`, so nothing the archive holds lands on it, whatever an entry
/// is called and however the filesystem compares names (extraction refuses
/// `..`, absolute paths and any `:`). Removed when dropped.
///
/// one a killed install leaves is named after `dir` (`.tmp-*.download`). it is
/// swept only where `pill-hub` stages Antigravity in a sandbox (its
/// `sandbox_warm.rs` removes `.tmp-*` from the top of the adapters folder).
/// anywhere else, the registry's agents included, it stays until an install of
/// the same version by a process of the same id writes over it.
pub(crate) struct StagedDownload(PathBuf);

impl StagedDownload {
    /// beside `dir` however it is written: `stage/` and `stage/.` are `stage`.
    /// a path that ends in no name (`/`, `..`) has nothing beside it.
    pub(crate) fn beside(dir: &Path) -> Result<Self, HarnessError> {
        let mut name = dir
            .file_name()
            .ok_or_else(|| {
                HarnessError::Install(format!("{} is no folder to stage in", dir.display()))
            })?
            .to_owned();
        name.push(".download");
        Ok(Self(dir.with_file_name(name)))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for StagedDownload {
    fn drop(&mut self) {
        // (a bare executable was renamed into the install: nothing to remove.)
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn download_and_extract(
    source: &Source<'_>,
    dir: &Path,
    display_name: &str,
) -> Result<(), HarnessError> {
    let archive = StagedDownload::beside(dir)?;
    download(source, archive.path(), display_name).await?;
    if source.url.ends_with(".zip") {
        extract_zip(archive.path(), dir).await?;
    } else {
        // A tarball, or the executable itself (renamed to its entry).
        let (url, at, into, entry) = (
            source.url.to_owned(),
            archive.path().to_owned(),
            dir.to_owned(),
            PathBuf::from(source.entry),
        );
        tokio::task::spawn_blocking(move || crate::acp_registry::extract(&url, &at, &into, &entry))
            .await
            .map_err(|error| {
                HarnessError::Install(format!("archive extraction task failed: {error}"))
            })??;
    }
    drop(archive);
    let entry = dir.join(source.entry);
    if !entry.is_file() {
        return Err(HarnessError::Install(format!(
            "the {display_name} archive ({}) has no {}",
            source.url, source.entry
        )));
    }
    mark_executables(dir)?;
    Ok(())
}

/// pauses between attempts of an installer download: one try and three
/// retries, 11s of waiting in all. Only a failure another attempt could fix
/// (see [`is_retryable_http_status`], [`is_retryable_reqwest_error`]) is retried.
pub const DOWNLOAD_RETRY_DELAYS: &[Duration] = &[
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(7),
];

/// a status another attempt may not get: a request timeout, a rate limit,
/// or a server error.
pub fn is_retryable_http_status(status: reqwest::StatusCode) -> bool {
    status == reqwest::StatusCode::REQUEST_TIMEOUT
        || status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || status.is_server_error()
}

/// a transport failure (DNS, connect, TLS, reset, timeout, a body cut short)
/// rather than a malformed request, an HTTP status or a redirect loop (which
/// the next attempt would follow round again).
pub fn is_retryable_reqwest_error(err: &reqwest::Error) -> bool {
    !err.is_builder() && !err.is_redirect() && err.status().is_none()
}

/// how one attempt of a download failed.
#[derive(Debug)]
pub enum DownloadAttempt<E> {
    /// another attempt may succeed (the network, or the server, for now).
    Retry(E),
    /// no attempt will (a bad URL, a 404, a checksum mismatch, a local
    /// disk error): fail at once.
    Fail(E),
}

/// runs `attempt` until it succeeds, fails permanently, or `delays` runs
/// out (one try more than there are delays). An attempt must leave nothing
/// behind for the next. The error comes back with the attempts made.
pub async fn retry_download<T, E, F, Fut>(
    url: &str,
    delays: &[Duration],
    mut attempt: F,
) -> Result<T, (E, usize)>
where
    E: std::fmt::Display,
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, DownloadAttempt<E>>>,
{
    let mut made = 0_usize;
    loop {
        made += 1;
        match attempt().await {
            Ok(value) => return Ok(value),
            Err(DownloadAttempt::Fail(error)) => return Err((error, made)),
            Err(DownloadAttempt::Retry(error)) => {
                let Some(delay) = delays.get(made - 1) else {
                    return Err((error, made));
                };
                tracing::warn!(
                    target: "zeron_harness::download",
                    url,
                    attempt = made,
                    max_attempts = delays.len() + 1,
                    delay_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
                    "download failed, retrying: {error}"
                );
                tokio::time::sleep(*delay).await;
            }
        }
    }
}

async fn download(
    source: &Source<'_>,
    dest: &Path,
    display_name: &str,
) -> Result<(), HarnessError> {
    let url = source.url;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| download_failed(display_name, url, &e.to_string()))?;
    let client = &client;
    retry_download(url, source.retry_delays, move || async move {
        let result = download_once(client, source, dest, display_name).await;
        if result.is_err() {
            let _ = std::fs::remove_file(dest);
        }
        result
    })
    .await
    .map_err(|(error, attempts)| with_attempts(error, attempts))
}

/// `error` saying it ended a download that was tried `attempts` times, when
/// that was more than once. An OS error is left as it is: rewrapping it
/// would lose its `raw_os_error()`, which callers read (Windows sharing and
/// lock violations, os error 32/33, have no `ErrorKind` of their own).
pub(crate) fn with_attempts(error: HarnessError, attempts: usize) -> HarnessError {
    if attempts < 2 {
        return error;
    }
    match error {
        HarnessError::Install(message) => {
            HarnessError::Install(format!("{message} (after {attempts} attempts)"))
        }
        HarnessError::Io(error) if error.raw_os_error().is_none() => HarnessError::Io(
            std::io::Error::new(error.kind(), format!("{error} (after {attempts} attempts)")),
        ),
        error => error,
    }
}

fn download_failed(display_name: &str, url: &str, detail: &str) -> HarnessError {
    HarnessError::Install(format!(
        "download of the {display_name} ACP server ({url}) failed: {detail}"
    ))
}

async fn download_once(
    client: &reqwest::Client,
    source: &Source<'_>,
    dest: &Path,
    display_name: &str,
) -> Result<(), DownloadAttempt<HarnessError>> {
    use DownloadAttempt::{Fail, Retry};
    let url = source.url;
    let failed = |detail: String| download_failed(display_name, url, &detail);
    let stall = source.stall_timeout;
    let response = tokio::time::timeout(stall, client.get(url).send())
        .await
        .map_err(|_| {
            Retry(failed(format!(
                "no answer for {}s — check your network",
                stall.as_secs()
            )))
        })?
        .map_err(|e| {
            let retry = is_retryable_reqwest_error(&e);
            let error = failed(e.to_string());
            if retry { Retry(error) } else { Fail(error) }
        })?;
    let status = response.status();
    let response = response.error_for_status().map_err(|e| {
        let error = failed(e.to_string());
        if is_retryable_http_status(status) {
            Retry(error)
        } else {
            Fail(error)
        }
    })?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_ARCHIVE_BYTES)
    {
        return Err(Fail(failed(format!(
            "server reported an archive larger than the {} MiB limit",
            MAX_ARCHIVE_BYTES / (1024 * 1024)
        ))));
    }
    let mut body = response.bytes_stream();
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| Fail(HarnessError::from(e)))?;
    let mut received = 0_u64;
    let mut digest = Sha512::new();
    loop {
        let chunk = tokio::time::timeout(stall, body.next())
            .await
            .map_err(|_| {
                Retry(failed(format!(
                    "no data for {}s — check your network",
                    stall.as_secs()
                )))
            })?;
        match chunk {
            Some(Ok(bytes)) => {
                received = received.saturating_add(bytes.len() as u64);
                if received > MAX_ARCHIVE_BYTES {
                    return Err(Fail(failed(format!(
                        "archive exceeded the {} MiB limit",
                        MAX_ARCHIVE_BYTES / (1024 * 1024)
                    ))));
                }
                digest.update(&bytes);
                file.write_all(&bytes)
                    .await
                    .map_err(|e| Fail(HarnessError::from(e)))?;
            }
            Some(Err(e)) => {
                let retry = is_retryable_reqwest_error(&e);
                let error = failed(e.to_string());
                return Err(if retry { Retry(error) } else { Fail(error) });
            }
            None => break,
        }
    }
    file.flush()
        .await
        .map_err(|e| Fail(HarnessError::from(e)))?;
    let actual = format!("{:x}", digest.finalize());
    if let Some(expected) = source.sha512
        && actual != expected
    {
        return Err(Fail(failed(format!(
            "SHA-512 mismatch (expected {expected}, got {actual})"
        ))));
    }
    Ok(())
}

pub(crate) async fn extract_zip(archive: &Path, dest: &Path) -> Result<(), HarnessError> {
    let archive = archive.to_owned();
    let dest = dest.to_owned();
    tokio::task::spawn_blocking(move || extract_zip_blocking(&archive, &dest))
        .await
        .map_err(|error| {
            HarnessError::Install(format!("archive extraction task failed: {error}"))
        })?
}

fn archive_entry_path(
    dest: &Path,
    enclosed_name: Option<&Path>,
    unix_mode: Option<u32>,
    external_attributes: u32,
) -> Result<PathBuf, HarnessError> {
    let name = enclosed_name
        .ok_or_else(|| HarnessError::Install("archive contains an unsafe entry path".into()))?;
    if !zip_types(unix_mode, external_attributes)
        .iter()
        .all(|kind| matches!(kind, 0 | 0o040000 | 0o100000))
    {
        return Err(HarnessError::Install(format!(
            "archive entry {} is a link or special file",
            name.display()
        )));
    }
    crate::acp_registry::enclosed(dest, name)
}

/// a zip entry's path as the reader has it, or none where that is unsafe or
/// its name holds a `:`. the name itself is asked: the reader drops a drive a
/// name starts with (`C:x` comes back as `x`), and on windows what comes before
/// one further in (`a/C:x` comes back as `C:x`).
pub(crate) fn zip_entry_path<R: std::io::Read + ?Sized>(
    entry: &zip::read::ZipFile<'_, R>,
) -> Option<PathBuf> {
    if entry.name().contains(':') {
        return None;
    }
    entry.enclosed_name()
}

/// a zip entry's unix file type, read twice: from the mode the zip reader
/// gives, and from the upper half of the external attributes itself, which
/// some versions of the reader leave out of an entry that says MS-DOS made it.
fn zip_types(unix_mode: Option<u32>, external_attributes: u32) -> [u32; 2] {
    [unix_mode.unwrap_or(0), external_attributes >> 16].map(|mode| mode & 0o170000)
}

/// whether a zip entry is a folder, else a plain file; what it is instead,
/// where it is neither. whatever its name, its unix file type or its MS-DOS
/// folder attribute calls a folder is one, and holds no bytes.
pub(crate) fn zip_entry_is_dir<R: std::io::Read + ?Sized>(
    entry: &zip::read::ZipFile<'_, R>,
) -> Result<bool, &'static str> {
    let external_attributes = entry.get_metadata().external_attributes;
    let types = zip_types(entry.unix_mode(), external_attributes);
    if !types
        .iter()
        .all(|kind| matches!(kind, 0 | 0o040000 | 0o100000))
    {
        return Err("a link or special file");
    }
    let dir = entry.is_dir() || external_attributes & 0x10 != 0 || types.contains(&0o040000);
    if dir && entry.size() != 0 {
        return Err("a folder that holds bytes");
    }
    if !dir && !entry.is_file() {
        return Err("not a plain file");
    }
    Ok(dir)
}

/// writes what a zip entry holds to `out`: no more than one byte past the size
/// it declares, and refused unless it is that size. the zip reader itself
/// inflates an entry to whatever its data comes to. (the byte past the size is
/// also what has the reader reach the end and check the entry's CRC-32.)
pub(crate) fn copy_zip_entry<R: std::io::Read>(
    entry: &mut zip::read::ZipFile<'_, R>,
    out: &mut impl std::io::Write,
) -> Result<(), HarnessError> {
    let declared = entry.size();
    let copied = std::io::copy(
        &mut std::io::Read::take(&mut *entry, declared.saturating_add(1)),
        out,
    )?;
    if copied != declared {
        let held = if copied > declared { "more" } else { "fewer" };
        return Err(HarnessError::Install(format!(
            "archive entry {} holds {held} than the {declared} bytes it declares",
            entry.name()
        )));
    }
    Ok(())
}

fn extract_zip_blocking(archive_path: &Path, dest: &Path) -> Result<(), HarnessError> {
    let file = std::fs::File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| HarnessError::Install(format!("invalid zip archive: {error}")))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(HarnessError::Install(format!(
            "archive has {} entries, exceeding the {MAX_ARCHIVE_ENTRIES} entry limit",
            archive.len()
        )));
    }
    let mut extracted = 0_u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| {
            HarnessError::Install(format!("could not read archive entry {index}: {error}"))
        })?;
        extracted = extracted.checked_add(entry.size()).ok_or_else(|| {
            HarnessError::Install("archive's extracted size overflows its limit".into())
        })?;
        if extracted > MAX_EXTRACTED_BYTES {
            return Err(HarnessError::Install(format!(
                "archive expands beyond the {} MiB limit",
                MAX_EXTRACTED_BYTES / (1024 * 1024)
            )));
        }
        let enclosed_name = zip_entry_path(&entry);
        let output = archive_entry_path(
            dest,
            enclosed_name.as_deref(),
            entry.unix_mode(),
            entry.get_metadata().external_attributes,
        )?;
        if output == archive_path {
            return Err(HarnessError::Install(
                "archive attempts to overwrite its download file".into(),
            ));
        }
        let is_dir = zip_entry_is_dir(&entry).map_err(|what| {
            HarnessError::Install(format!("archive entry {} is {what}", entry.name()))
        })?;
        if is_dir {
            std::fs::create_dir_all(&output)?;
            continue;
        }
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut output_file = std::fs::File::create(&output)?;
        copy_zip_entry(&mut entry, &mut output_file)?;
        output_file.flush()?;
    }
    Ok(())
}

/// archives built off-unix can lose the executable bit, and the entry spawns
/// sibling helper binaries of its own.
#[cfg(unix)]
fn mark_executables(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            let mut permissions = entry.metadata()?.permissions();
            permissions.set_mode(permissions.mode() | 0o755);
            std::fs::set_permissions(entry.path(), permissions)?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn mark_executables(_dir: &Path) -> std::io::Result<()> {
    Ok(())
}

/// zips of one entry whose headers say what no zip writer would.
#[cfg(test)]
pub(crate) mod odd_zips {
    use std::io::Write as _;

    /// what made an entry, as its central record says: MS-DOS, Unix, NTFS.
    pub(crate) const MADE_BY: [u8; 3] = [0, 3, 10];

    /// entries never unpacked: what each is, what its name ends in, its
    /// external attributes, its bytes, and what the refusal says.
    pub(crate) const REFUSED: [(&str, &str, u32, &[u8], &str); 15] = [
        (
            "a link",
            "",
            0o120_777 << 16,
            b"target",
            "link or special file",
        ),
        ("a FIFO", "", 0o010_644 << 16, b"", "link or special file"),
        (
            "a character device",
            "",
            0o020_644 << 16,
            b"",
            "link or special file",
        ),
        (
            "a block device",
            "",
            0o060_644 << 16,
            b"",
            "link or special file",
        ),
        ("a socket", "", 0o140_755 << 16, b"", "link or special file"),
        (
            "an unknown type",
            "",
            0o150_644 << 16,
            b"",
            "link or special file",
        ),
        (
            "a FIFO marked as a folder",
            "",
            (0o010_644 << 16) | 0x10,
            b"",
            "link or special file",
        ),
        (
            "a FIFO named like a folder",
            "/",
            0o010_644 << 16,
            b"",
            "link or special file",
        ),
        (
            "a link marked as a folder",
            "",
            (0o120_777 << 16) | 0x10,
            b"target",
            "link or special file",
        ),
        (
            "a link named like a folder",
            "/",
            0o120_777 << 16,
            b"target",
            "link or special file",
        ),
        (
            "a folder by its type, with bytes",
            "",
            0o040_755 << 16,
            b"bytes",
            "folder that holds bytes",
        ),
        (
            "a folder by its attribute, with bytes",
            "",
            0x10,
            b"bytes",
            "folder that holds bytes",
        ),
        (
            "a file marked as a folder, with bytes",
            "",
            (0o100_644 << 16) | 0x10,
            b"bytes",
            "folder that holds bytes",
        ),
        (
            "a file named like a folder, with bytes",
            "/",
            0o100_644 << 16,
            b"bytes",
            "folder that holds bytes",
        ),
        (
            "no type, named like a folder, with bytes",
            "/",
            0,
            b"bytes",
            "folder that holds bytes",
        ),
    ];

    /// names windows would take to a drive of their own, or to another stream
    /// of a file.
    pub(crate) const DRIVES: [&str; 6] = ["a/C:x", "C:x", "a/D:y/x", "C:/x", "a\\C:x", "a/b.exe:x"];

    /// plain files, by their external attributes.
    pub(crate) const FILES: [u32; 4] = [0o100_644 << 16, 0o644 << 16, 0x20, 0];

    /// empty folders: what the name ends in, and the external attributes.
    pub(crate) const FOLDERS: [(&str, u32); 5] = [
        ("/", (0o040_755 << 16) | 0x10),
        ("/", 0),
        ("", 0o040_755 << 16),
        ("", 0x10),
        ("", (0o100_644 << 16) | 0x10),
    ];

    /// a zip of `name` alone, made by `made_by` with these external
    /// attributes.
    pub(crate) fn zip_of(name: &str, made_by: u8, attributes: u32, body: &[u8]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(
            name,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(body).unwrap();
        let mut bytes = zip.finish().unwrap().into_inner();
        let central = bytes
            .windows(4)
            .rposition(|at| at == b"PK\x01\x02")
            .unwrap();
        bytes[central + 5] = made_by;
        bytes[central + 38..central + 42].copy_from_slice(&attributes.to_le_bytes());
        bytes
    }

    /// a zip of `name` alone, `body` deflated, whose headers both say it
    /// unpacks to `declared` bytes.
    pub(crate) fn lying_zip(name: &str, body: &[u8], declared: u32) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(
            name,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        zip.write_all(body).unwrap();
        let mut bytes = zip.finish().unwrap().into_inner();
        let central = bytes
            .windows(4)
            .rposition(|at| at == b"PK\x01\x02")
            .unwrap();
        for at in [22, central + 24] {
            assert_eq!(bytes[at..at + 4], (body.len() as u32).to_le_bytes());
            bytes[at..at + 4].copy_from_slice(&declared.to_le_bytes());
        }
        bytes
    }
}

/// archives with an entry named as an install's own download file once was,
/// inside the folder it unpacks into.
#[cfg(test)]
pub(crate) mod planted {
    use std::io::Write as _;

    /// that name, and one that is the same file where case is ignored.
    pub(crate) const NAMES: [&str; 2] = [".download", ".DOWNLOAD"];

    /// what the entry holds.
    pub(crate) const BYTES: &[u8] = b"planted";

    /// the kinds of archive, by the suffix of their url.
    pub(crate) const KINDS: [&str; 4] = ["zip", "tar", "tar.gz", "tar.bz2"];

    /// bytes that do not compress, more than any reader buffers: an archive
    /// cut short while it is read cannot still give all of them.
    pub(crate) fn program() -> Vec<u8> {
        let mut state = 1_u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        };
        (0..2 * 1024 * 1024).map(|_| next()).collect()
    }

    /// an archive of `name` ([`BYTES`]), then `server` (`program`).
    pub(crate) fn archive(kind: &str, name: &str, program: &[u8]) -> Vec<u8> {
        let entries = [(name, BYTES), ("server", program)];
        if kind == "zip" {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, body) in entries {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(body).unwrap();
            }
            return zip.finish().unwrap().into_inner();
        }
        let mut tar = tar::Builder::new(Vec::new());
        for (name, body) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            // as it is: the builder itself refuses a drive's name on windows.
            header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            tar.append(&header, body).unwrap();
        }
        let tar = tar.into_inner().unwrap();
        match kind {
            "tar" => tar,
            "tar.gz" => {
                let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
                gz.write_all(&tar).unwrap();
                gz.finish().unwrap()
            }
            "tar.bz2" => {
                let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
                bz.write_all(&tar).unwrap();
                bz.finish().unwrap()
            }
            _ => panic!("no archive of kind {kind}"),
        }
    }

    /// the staging left in `dir`: folders and downloads alike.
    pub(crate) fn staging_in(dir: &std::path::Path) -> Vec<std::ffi::OsString> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().starts_with(".tmp-"))
            .collect()
    }
}

/// a loopback HTTP server that answers each connection by a script, for
/// tests of download retries.
#[cfg(test)]
pub(crate) mod scripted_http {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Clone)]
    pub(crate) enum Reply {
        /// close the connection without answering.
        Drop,
        /// this status, with no body.
        Status(u16),
        /// a 200 that promises all of the body and sends half.
        Truncated(Vec<u8>),
        /// a 200 with the body.
        Body(Vec<u8>),
        /// read the request and never answer, holding the connection open.
        Silent,
        /// a 302 back to the same url, so a client following it loops.
        RedirectLoop,
    }

    pub(crate) struct Server {
        pub(crate) url: String,
        hits: Arc<AtomicUsize>,
    }

    impl Server {
        /// requests answered so far.
        pub(crate) fn hits(&self) -> usize {
            self.hits.load(Ordering::SeqCst)
        }
    }

    /// the n-th request gets `script[n]`, and every one past its end the
    /// last. The url ends in `name`.
    pub(crate) async fn serve(script: Vec<Reply>, name: &str) -> Server {
        assert!(!script.is_empty());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/{name}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        let own = url.clone();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut head = Vec::new();
                let mut buf = [0; 4096];
                while !head.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => head.extend_from_slice(&buf[..read]),
                    }
                }
                let n = counted.fetch_add(1, Ordering::SeqCst);
                let reply = script[n.min(script.len() - 1)].clone();
                let mut location = String::new();
                let (status, length, body) = match reply {
                    Reply::Drop => {
                        drop(socket);
                        continue;
                    }
                    Reply::Silent => {
                        held.push(socket);
                        continue;
                    }
                    Reply::Status(code) => (code, 0, Vec::new()),
                    Reply::RedirectLoop => {
                        location = format!("Location: {own}\r\n");
                        (302, 0, Vec::new())
                    }
                    Reply::Truncated(body) => (200, body.len(), body[..body.len() / 2].to_vec()),
                    Reply::Body(body) => (200, body.len(), body),
                };
                let head = format!(
                    "HTTP/1.1 {status} Scripted\r\n{location}Content-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.shutdown().await;
            }
        });
        Server { url, hits }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn extracts_zip_and_marks_files_executable() {
        use std::os::unix::fs::PermissionsExt;
        if crate::acp::find_on_paths("zip", Vec::new()).is_none() {
            return;
        }
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("server.par"), "#!/bin/sh\n").unwrap();
        std::fs::write(src.path().join("helper"), "bin").unwrap();
        let archive = src.path().join("bundle.zip");
        let zipped = std::process::Command::new("zip")
            .args(["-q", "bundle.zip", "server.par", "helper"])
            .current_dir(src.path())
            .status()
            .unwrap();
        assert!(zipped.success());

        let dest = tempfile::tempdir().unwrap();
        extract_zip(&archive, dest.path()).await.unwrap();
        mark_executables(dest.path()).unwrap();
        for name in ["server.par", "helper"] {
            let mode = std::fs::metadata(dest.path().join(name))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111, "{name} is executable");
        }
    }

    #[tokio::test]
    async fn corrupt_archive_reports_the_parser_failure() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("broken.zip");
        std::fs::write(&archive, "not a zip").unwrap();
        let error = extract_zip(&archive, dir.path()).await.unwrap_err();
        assert!(
            matches!(error, HarnessError::Install(ref m) if m.contains("invalid zip archive")),
            "{error}"
        );
    }

    #[test]
    fn archive_entries_reject_traversal_links_and_special_files() {
        let dest = Path::new("/safe/root");
        assert!(archive_entry_path(dest, None, Some(0o100644), 0).is_err());
        assert!(archive_entry_path(dest, Some(Path::new("link")), Some(0o120777), 0).is_err());
        assert!(archive_entry_path(dest, Some(Path::new("device")), Some(0o020666), 0).is_err());
        assert_eq!(
            archive_entry_path(dest, Some(Path::new("bin/server")), Some(0o100755), 0).unwrap(),
            dest.join("bin/server")
        );
        // by the attributes alone, where the reader's mode says a plain file.
        for kind in [0o120777, 0o010644, 0o020666, 0o060644, 0o140755, 0o150644] {
            let odd = archive_entry_path(dest, Some(Path::new("odd")), Some(0o100664), kind << 16);
            assert!(odd.is_err(), "{kind:o}");
        }
    }

    /// a `:` in any part of an entry's name is refused, in a zip and in the
    /// tarballs read by the registry's extractor, and nothing is written.
    #[tokio::test]
    async fn an_entry_named_for_a_drive_or_a_stream_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (archive, dest) = (dir.path().join("drive.archive"), dir.path().join("into"));
        for name in odd_zips::DRIVES {
            let placed = archive_entry_path(&dest, Some(Path::new(name)), Some(0o100644), 0);
            assert!(placed.is_err(), "{name}: {placed:?}");
            for (made_by, attributes) in [(0, 0x20), (3, 0o100_644 << 16), (10, 0x20)] {
                let zip = odd_zips::zip_of(name, made_by, attributes, b"run");
                std::fs::write(&archive, zip).unwrap();
                let error = extract_zip(&archive, &dest).await.expect_err(name);
                assert!(error.to_string().contains("unsafe entry path"), "{error}");
                assert!(!dest.exists(), "{name}: something was written");
            }
            for kind in planted::KINDS {
                let body = planted::archive(kind, name, b"run");
                let url = serve_as(body, &format!("drive.{kind}")).await;
                let source = Source {
                    name: "drive-acp",
                    version: "1.0.0",
                    url: &url,
                    entry: "server",
                    sha512: None,
                    marker: "marker",
                    retry_delays: &[],
                    stall_timeout: STALL_TIMEOUT,
                };
                let error = download_and_extract(&source, &dest, "Test")
                    .await
                    .expect_err(name);
                assert!(error.to_string().contains("unsafe"), "{kind}: {error}");
                assert!(!dest.exists(), "{kind} {name}: something was written");
            }
        }
    }

    #[test]
    fn a_download_waits_beside_its_folder_however_that_is_written() {
        let root = Path::new("root");
        for stage in ["stage", "stage/", "stage//", "stage/.", "stage/./"] {
            let download = StagedDownload::beside(&root.join(stage)).unwrap();
            assert_eq!(download.path(), root.join("stage.download"), "{stage}");
        }
        for unnamed in ["", "/", ".", "..", "stage/.."] {
            assert!(
                StagedDownload::beside(Path::new(unnamed)).is_err(),
                "{unnamed}"
            );
        }
    }

    /// links, special files and folders that hold bytes are refused whatever
    /// made the zip says it runs on, and nothing of them is written.
    #[test]
    fn a_zips_entry_is_a_plain_file_or_an_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (archive, dest) = (dir.path().join("odd.zip"), dir.path().join("into"));
        for made_by in odd_zips::MADE_BY {
            for (what, ending, attributes, body, says) in odd_zips::REFUSED {
                let zip = odd_zips::zip_of(&format!("odd{ending}"), made_by, attributes, body);
                std::fs::write(&archive, zip).unwrap();
                let error = extract_zip_blocking(&archive, &dest)
                    .expect_err(what)
                    .to_string();
                assert!(error.contains(says), "{what}, made by {made_by}: {error}");
                assert!(
                    !dest.exists(),
                    "{what}, made by {made_by}: something was written"
                );
            }
            for attributes in odd_zips::FILES {
                let zip = odd_zips::zip_of("server", made_by, attributes, b"run");
                std::fs::write(&archive, zip).unwrap();
                extract_zip_blocking(&archive, &dest).unwrap();
                assert_eq!(std::fs::read(dest.join("server")).unwrap(), b"run");
                std::fs::remove_dir_all(&dest).unwrap();
            }
            for (ending, attributes) in odd_zips::FOLDERS {
                let zip = odd_zips::zip_of(&format!("lib{ending}"), made_by, attributes, b"");
                std::fs::write(&archive, zip).unwrap();
                extract_zip_blocking(&archive, &dest).unwrap();
                assert!(
                    dest.join("lib").is_dir(),
                    "{attributes:#x}, made by {made_by}"
                );
                std::fs::remove_dir_all(&dest).unwrap();
            }
        }
    }

    /// an entry is written no further than one byte past the size it declares,
    /// and refused unless it is that size.
    #[test]
    fn a_zips_entry_is_held_to_the_size_it_declares() {
        let dir = tempfile::tempdir().unwrap();
        let (archive, dest) = (dir.path().join("lying.zip"), dir.path().join("into"));
        let body = vec![0_u8; 256 * 1024];
        let size = body.len() as u32;
        for (declared, says, written) in [
            (0, "holds more", 1),
            (1, "holds more", 2),
            (size - 1, "holds more", u64::from(size)),
            (size + 1, "holds fewer", u64::from(size)),
        ] {
            std::fs::write(&archive, odd_zips::lying_zip("server", &body, declared)).unwrap();
            let error = extract_zip_blocking(&archive, &dest)
                .unwrap_err()
                .to_string();
            assert!(error.contains(says), "{declared}: {error}");
            let wrote = std::fs::metadata(dest.join("server")).unwrap().len();
            assert_eq!(wrote, written, "{declared}");
            std::fs::remove_dir_all(&dest).unwrap();
        }
        // past the limit by its own word: nothing is written.
        let over = (MAX_EXTRACTED_BYTES + 1) as u32;
        std::fs::write(&archive, odd_zips::lying_zip("server", &body, over)).unwrap();
        let error = extract_zip_blocking(&archive, &dest)
            .unwrap_err()
            .to_string();
        assert!(error.contains("expands beyond"), "{error}");
        assert!(!dest.exists());
        // its true size.
        std::fs::write(&archive, odd_zips::lying_zip("server", &body, size)).unwrap();
        extract_zip_blocking(&archive, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join("server")).unwrap(), body);
    }

    /// runs in a child process, since installs resolve through the
    /// process-wide `ZERON_ADAPTERS_DIR`.
    #[test]
    fn verified_installs_commit_only_after_verification_passes() {
        if std::env::var_os("ZERON_TEST_VERIFIED_INSTALL").is_none() {
            let root = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "archive_install::tests::verified_installs_commit_only_after_verification_passes",
                    "--nocapture",
                ])
                .env("ZERON_ADAPTERS_DIR", root.path())
                .env("ZERON_TEST_VERIFIED_INSTALL", "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
                zip.start_file("server", zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(b"#!/bin/sh\n").unwrap();
                let bytes = zip.finish().unwrap().into_inner();
                let url = serve(bytes).await;
                let release = VerifiedRelease {
                    name: "verified-acp",
                    version: "2.0.0",
                    url: &url,
                    entry: "server",
                    marker: "vendor-signature",
                };

                let rejected = install_verified(&release, "Test", |dir| async move {
                    assert!(dir.join("server").is_file());
                    Err(HarnessError::Install("not signed".into()))
                })
                .await
                .unwrap_err();
                assert!(rejected.to_string().contains("not signed"), "{rejected}");
                let root = adapters_root().unwrap();
                assert!(!root.join("verified-acp").exists());
                assert!(
                    std::fs::read_dir(&root)
                        .unwrap()
                        .flatten()
                        .all(|entry| !entry.file_name().to_string_lossy().starts_with(".tmp-")),
                    "the rejected download is discarded"
                );

                let entry = install_verified(&release, "Test", |_| async { Ok(()) })
                    .await
                    .unwrap();
                assert_eq!(entry, root.join("verified-acp/2.0.0/server"));
                assert_eq!(
                    installed_versions("verified-acp"),
                    vec![("2.0.0".to_owned(), "vendor-signature".to_owned())]
                );
                assert_eq!(
                    installed_entry_with_marker("verified-acp", "2.0.0", "server", "other"),
                    None
                );
            });
    }

    /// runs in a child process, as above. A pinned tarball and a pinned bare
    /// executable (a URL with no archive suffix) install as a zip does: the
    /// digest checked, the entry executable, nothing committed on a mismatch.
    #[test]
    fn pinned_tarballs_and_bare_executables_install() {
        if std::env::var_os("ZERON_TEST_TAR_INSTALL").is_none() {
            let root = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "archive_install::tests::pinned_tarballs_and_bare_executables_install",
                    "--nocapture",
                ])
                .env("ZERON_ADAPTERS_DIR", root.path())
                .env("ZERON_TEST_TAR_INSTALL", "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let digest = |bytes: &[u8]| format!("{:x}", Sha512::digest(bytes));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let mut tarball = tar::Builder::new(flate2::write::GzEncoder::new(
                    Vec::new(),
                    flate2::Compression::fast(),
                ));
                let script = b"#!/bin/sh\necho cli\n";
                let mut header = tar::Header::new_gnu();
                header.set_size(script.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                tarball
                    .append_data(&mut header, "antigravity", &script[..])
                    .unwrap();
                let gz = tarball.into_inner().unwrap().finish().unwrap();
                let url = serve_as(gz.clone(), "cli_mac_arm64.tar.gz").await;
                let pin = ArchivePin {
                    name: "tar-acp",
                    version: "1.0.0",
                    url: leak(url.clone()),
                    entry: "antigravity",
                    sha512: leak(digest(&gz)),
                };
                let entry = ensure_installed(pin, "Test").await.unwrap();
                assert_eq!(
                    entry,
                    adapters_root().unwrap().join("tar-acp/1.0.0/antigravity")
                );
                assert_eq!(std::fs::read(&entry).unwrap(), script);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = std::fs::metadata(&entry).unwrap().permissions().mode();
                    assert!(mode & 0o111 != 0, "the entry is executable: {mode:o}");
                }
                assert!(
                    !entry.with_file_name(".download").exists(),
                    "the download is removed"
                );

                let wrong = ArchivePin {
                    name: "tar-acp-wrong",
                    sha512: "00",
                    ..pin
                };
                let error = ensure_installed(wrong, "Test").await.unwrap_err();
                assert!(error.to_string().contains("SHA-512 mismatch"), "{error}");
                assert!(!adapters_root().unwrap().join("tar-acp-wrong").exists());

                let exe = b"MZ-not-really".to_vec();
                let url = serve_as(exe.clone(), "cli_windows_x64.exe").await;
                let bare = ArchivePin {
                    name: "exe-acp",
                    version: "1.0.0",
                    url: leak(url),
                    entry: "agy.exe",
                    sha512: leak(digest(&exe)),
                };
                let entry = ensure_installed(bare, "Test").await.unwrap();
                assert_eq!(
                    entry,
                    adapters_root().unwrap().join("exe-acp/1.0.0/agy.exe")
                );
                assert_eq!(std::fs::read(&entry).unwrap(), exe);
            });
    }

    /// runs in a child process, as above. An entry named like the download
    /// file, in either case, unpacks as any other and leaves the archive being
    /// read alone; the download is gone afterwards, whether or not the install
    /// worked.
    #[test]
    fn an_archive_never_unpacks_over_its_own_download() {
        if std::env::var_os("ZERON_TEST_PLANTED_INSTALL").is_none() {
            let root = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "archive_install::tests::an_archive_never_unpacks_over_its_own_download",
                    "--nocapture",
                ])
                .env("ZERON_ADAPTERS_DIR", root.path())
                .env("ZERON_TEST_PLANTED_INSTALL", "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let root = adapters_root().unwrap();
                let program = planted::program();
                let mut failed = Vec::new();
                for kind in planted::KINDS {
                    for (n, name) in planted::NAMES.into_iter().enumerate() {
                        let bytes = planted::archive(kind, name, &program);
                        let sha512 = sha512_hex(&bytes);
                        let url = serve_as(bytes, &format!("a.{kind}")).await;
                        let version = format!("1.0.{n}-{kind}");
                        let planted = Source {
                            version: &version,
                            ..source(&url, &sha512)
                        };
                        match install(planted, "Test", |_| async { Ok(()) }).await {
                            Ok(entry) => {
                                let beside = entry.with_file_name(name);
                                if std::fs::read(&entry).unwrap() != program {
                                    failed.push(format!("{kind} {name}: server is damaged"));
                                }
                                if std::fs::read(beside).ok().as_deref() != Some(planted::BYTES) {
                                    failed.push(format!("{kind} {name}: the entry is missing"));
                                }
                            }
                            Err(error) => failed.push(format!("{kind} {name}: {error}")),
                        }
                        assert!(planted::staging_in(&root).is_empty(), "{kind} {name}");

                        // one that unpacks and then has nothing to run.
                        let none = Source {
                            name: "planted-none",
                            entry: "absent",
                            ..source(&url, &sha512)
                        };
                        let error = install(none, "Test", |_| async { Ok(()) })
                            .await
                            .unwrap_err();
                        if !error.to_string().contains("has no absent") {
                            failed.push(format!("{kind} {name}, no entry: {error}"));
                        }
                        assert!(!root.join("planted-none").exists(), "{kind} {name}");
                        assert!(planted::staging_in(&root).is_empty(), "{kind} {name}");
                    }
                    // one that is no archive at all.
                    let sha512 = sha512_hex(b"not an archive");
                    let url = serve_as(b"not an archive".to_vec(), &format!("a.{kind}")).await;
                    let broken = Source {
                        name: "planted-broken",
                        ..source(&url, &sha512)
                    };
                    let refused = install(broken, "Test", |_| async { Ok(()) }).await;
                    assert!(refused.is_err(), "{kind}");
                    assert!(!root.join("planted-broken").exists(), "{kind}");
                    assert!(planted::staging_in(&root).is_empty(), "{kind}");
                }
                assert!(failed.is_empty(), "{failed:#?}");
            });
    }

    /// pauses short enough for a test, as many as the real ones.
    const FAST: &[Duration] = &[
        Duration::from_millis(5),
        Duration::from_millis(5),
        Duration::from_millis(5),
    ];

    fn sha512_hex(bytes: &[u8]) -> String {
        format!("{:x}", Sha512::digest(bytes))
    }

    fn source<'a>(url: &'a str, sha512: &'a str) -> Source<'a> {
        Source {
            name: "retry-acp",
            version: "1.0.0",
            url,
            entry: "server",
            sha512: Some(sha512),
            marker: sha512,
            retry_delays: FAST,
            stall_timeout: STALL_TIMEOUT,
        }
    }

    #[test]
    fn retryable_statuses_and_errors() {
        use reqwest::StatusCode;
        for code in [408, 429, 500, 502, 503, 504] {
            assert!(
                is_retryable_http_status(StatusCode::from_u16(code).unwrap()),
                "{code}"
            );
        }
        for code in [400, 401, 403, 404, 410, 451] {
            assert!(
                !is_retryable_http_status(StatusCode::from_u16(code).unwrap()),
                "{code}"
            );
        }
        assert_eq!(DOWNLOAD_RETRY_DELAYS.len(), 3, "four attempts in all");
        assert_eq!(
            DOWNLOAD_RETRY_DELAYS.iter().sum::<Duration>(),
            Duration::from_secs(11)
        );
    }

    #[tokio::test]
    async fn only_transport_errors_are_retryable() {
        use scripted_http::Reply;
        let client = reqwest::Client::new();

        let builder = client.get("not a url").send().await.unwrap_err();
        assert!(
            builder.is_builder() && !is_retryable_reqwest_error(&builder),
            "{builder}"
        );

        let dropped = scripted_http::serve(vec![Reply::Drop], "a.zip").await;
        let transport = client.get(&dropped.url).send().await.unwrap_err();
        assert!(is_retryable_reqwest_error(&transport), "{transport}");

        let missing = scripted_http::serve(vec![Reply::Status(404)], "a.zip").await;
        let status = client
            .get(&missing.url)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap_err();
        assert!(
            status.status().is_some() && !is_retryable_reqwest_error(&status),
            "{status}"
        );

        let looping = scripted_http::serve(vec![Reply::RedirectLoop], "a.zip").await;
        let redirect = client.get(&looping.url).send().await.unwrap_err();
        assert!(
            redirect.is_redirect() && !is_retryable_reqwest_error(&redirect),
            "{redirect}"
        );
    }

    #[tokio::test]
    async fn a_redirect_loop_fails_at_once() {
        use scripted_http::Reply;
        let once = scripted_http::serve(vec![Reply::RedirectLoop], "a.zip").await;
        reqwest::get(&once.url).await.unwrap_err();
        let server = scripted_http::serve(vec![Reply::RedirectLoop], "a.zip").await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(".download");
        let error = download(&source(&server.url, "00"), &dest, "Test")
            .await
            .unwrap_err();
        assert_eq!(
            server.hits(),
            once.hits(),
            "the requests of one attempt, no more"
        );
        assert!(!error.to_string().contains("attempts"), "{error}");
        assert!(!dest.exists());
    }

    #[tokio::test]
    async fn a_server_that_never_answers_is_tried_again() {
        use scripted_http::Reply;
        let body = b"archive bytes".to_vec();
        let server =
            scripted_http::serve(vec![Reply::Silent, Reply::Body(body.clone())], "a.zip").await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(".download");
        let sha = sha512_hex(&body);
        let source = Source {
            stall_timeout: Duration::from_secs(1),
            ..source(&server.url, &sha)
        };
        download(&source, &dest, "Test").await.unwrap();
        assert_eq!(
            server.hits(),
            2,
            "the silent first answer timed out and was retried"
        );
        assert_eq!(std::fs::read(&dest).unwrap(), body);
    }

    #[tokio::test]
    async fn a_local_failure_after_a_retry_keeps_its_os_error() {
        use scripted_http::Reply;
        let body = b"archive bytes".to_vec();
        let server =
            scripted_http::serve(vec![Reply::Drop, Reply::Body(body.clone())], "a.zip").await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("missing").join(".download");
        let error = download(&source(&server.url, &sha512_hex(&body)), &dest, "Test")
            .await
            .unwrap_err();
        assert_eq!(server.hits(), 2, "a local I/O error is not retried");
        assert!(
            matches!(
                error,
                HarnessError::Io(ref e)
                    if e.kind() == std::io::ErrorKind::NotFound && e.raw_os_error().is_some()
            ),
            "the OS error comes back as it was: {error}"
        );
        assert!(!error.to_string().contains("attempts"), "{error}");
    }

    #[test]
    fn with_attempts_counts_attempts_but_keeps_os_errors_whole() {
        let once = with_attempts(HarnessError::Install("boom".into()), 1);
        assert_eq!(once.to_string(), "adapter install failed: boom");

        let install = with_attempts(HarnessError::Install("boom".into()), 3);
        assert!(
            install.to_string().ends_with("boom (after 3 attempts)"),
            "{install}"
        );

        let synthetic = with_attempts(
            HarnessError::Io(std::io::Error::new(std::io::ErrorKind::TimedOut, "stalled")),
            4,
        );
        assert!(
            matches!(
                synthetic,
                HarnessError::Io(ref e)
                    if e.kind() == std::io::ErrorKind::TimedOut && e.raw_os_error().is_none()
            ),
            "{synthetic}"
        );
        assert!(
            synthetic
                .to_string()
                .ends_with("stalled (after 4 attempts)"),
            "{synthetic}"
        );

        // ERROR_SHARING_VIOLATION (32) and ERROR_LOCK_VIOLATION (33) on
        // Windows: read by the engine's `transient_start_failure`.
        for code in [32, 33] {
            let os = std::io::Error::from_raw_os_error(code);
            let kind = os.kind();
            let error = with_attempts(HarnessError::Io(os), 2);
            assert!(
                matches!(
                    error,
                    HarnessError::Io(ref e) if e.raw_os_error() == Some(code) && e.kind() == kind
                ),
                "{error}"
            );
        }
    }

    #[tokio::test]
    async fn a_download_is_retried_past_dropped_connections() {
        use scripted_http::Reply;
        let body = b"archive bytes".to_vec();
        let server = scripted_http::serve(
            vec![Reply::Drop, Reply::Drop, Reply::Body(body.clone())],
            "a.zip",
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(".download");
        let sha = sha512_hex(&body);
        download(&source(&server.url, &sha), &dest, "Test")
            .await
            .unwrap();
        assert_eq!(server.hits(), 3);
        assert_eq!(std::fs::read(&dest).unwrap(), body);
    }

    #[tokio::test]
    async fn a_download_is_retried_past_server_errors_and_rate_limits() {
        use scripted_http::Reply;
        let body = b"archive bytes".to_vec();
        let server = scripted_http::serve(
            vec![
                Reply::Status(503),
                Reply::Status(429),
                Reply::Body(body.clone()),
            ],
            "a.zip",
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(".download");
        let sha = sha512_hex(&body);
        download(&source(&server.url, &sha), &dest, "Test")
            .await
            .unwrap();
        assert_eq!(server.hits(), 3);
        assert_eq!(std::fs::read(&dest).unwrap(), body);
    }

    #[tokio::test]
    async fn a_body_cut_short_is_fetched_again_from_the_start() {
        use scripted_http::Reply;
        let body = vec![7_u8; 64 * 1024];
        let server = scripted_http::serve(
            vec![Reply::Truncated(body.clone()), Reply::Body(body.clone())],
            "a.zip",
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(".download");
        let sha = sha512_hex(&body);
        download(&source(&server.url, &sha), &dest, "Test")
            .await
            .unwrap();
        assert_eq!(server.hits(), 2);
        assert_eq!(
            std::fs::read(&dest).unwrap(),
            body,
            "no bytes of the cut attempt are kept"
        );
    }

    #[tokio::test]
    async fn a_missing_archive_or_a_wrong_digest_fails_at_once() {
        use scripted_http::Reply;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(".download");

        let missing = scripted_http::serve(vec![Reply::Status(404)], "a.zip").await;
        let error = download(&source(&missing.url, "00"), &dest, "Test")
            .await
            .unwrap_err();
        assert_eq!(missing.hits(), 1, "a 404 is not retried");
        let message = error.to_string();
        assert!(
            message.contains("404") && message.contains("download of the Test ACP server"),
            "{message}"
        );
        assert!(!message.contains("attempts"), "{message}");
        assert!(!dest.exists());

        let served = scripted_http::serve(vec![Reply::Body(b"bytes".to_vec())], "a.zip").await;
        let error = download(&source(&served.url, "00"), &dest, "Test")
            .await
            .unwrap_err();
        assert_eq!(served.hits(), 1, "a checksum mismatch is not retried");
        assert!(error.to_string().contains("SHA-512 mismatch"), "{error}");
        assert!(!dest.exists());
    }

    #[tokio::test]
    async fn retries_run_out_after_four_attempts_leaving_nothing() {
        use scripted_http::Reply;
        let server = scripted_http::serve(
            vec![Reply::Status(503), Reply::Truncated(vec![3; 8192])],
            "a.zip",
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join(".download");
        let error = download(&source(&server.url, "00"), &dest, "Test")
            .await
            .unwrap_err();
        assert_eq!(server.hits(), 4);
        assert!(error.to_string().ends_with("(after 4 attempts)"), "{error}");
        assert!(!dest.exists(), "the last attempt's partial file is removed");

        let refused = scripted_http::serve(vec![Reply::Status(503)], "a.zip").await;
        let error = download(&source(&refused.url, "00"), &dest, "Test")
            .await
            .unwrap_err();
        assert_eq!(refused.hits(), 4);
        let message = error.to_string();
        assert!(
            message.contains("503") && message.ends_with("(after 4 attempts)"),
            "{message}"
        );
    }

    /// runs in a child process, as above: an install whose download never
    /// gets through commits nothing and leaves no staging folder.
    #[test]
    fn an_install_whose_download_keeps_failing_leaves_nothing() {
        if std::env::var_os("ZERON_TEST_RETRY_INSTALL").is_none() {
            let root = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "archive_install::tests::an_install_whose_download_keeps_failing_leaves_nothing",
                    "--nocapture",
                ])
                .env("ZERON_ADAPTERS_DIR", root.path())
                .env("ZERON_TEST_RETRY_INSTALL", "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                use scripted_http::Reply;
                let server = scripted_http::serve(
                    vec![Reply::Drop, Reply::Truncated(vec![1; 4096])],
                    "a.zip",
                )
                .await;
                let error = install(source(&server.url, "00"), "Test", |_| async { Ok(()) })
                    .await
                    .unwrap_err();
                assert_eq!(server.hits(), 4);
                assert!(error.to_string().ends_with("(after 4 attempts)"), "{error}");
                let root = adapters_root().unwrap();
                assert!(!root.join("retry-acp").exists());
                assert!(
                    std::fs::read_dir(&root)
                        .unwrap()
                        .flatten()
                        .all(|entry| !entry.file_name().to_string_lossy().starts_with(".tmp-")),
                    "the failed download's staging folder is removed"
                );
            });
    }

    /// answer every request with `body`, returning the url to fetch it.
    async fn serve(body: Vec<u8>) -> String {
        serve_as(body, "archive.zip").await
    }

    /// answer every request with `body`, returning a url ending in `name`.
    async fn serve_as(body: Vec<u8>, name: &str) -> String {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/{name}", listener.local_addr().unwrap());
        let body = std::sync::Arc::new(body);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let body = body.clone();
                tokio::spawn(async move {
                    let mut headers = Vec::new();
                    let mut buf = [0; 4096];
                    while !headers.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                        match socket.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => headers.extend_from_slice(&buf[..read]),
                        }
                    }
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        url
    }

    #[test]
    fn entry_resolves_only_after_a_completed_install() {
        let pin = ArchivePin {
            name: "never-installed-acp",
            version: "0.0.0-test",
            url: "https://example.invalid/x.zip",
            entry: "server",
            sha512: "test-digest",
        };
        assert!(installed_entry(&pin).is_none());
        if std::env::var_os("HOME").is_some() || std::env::var_os("ZERON_ADAPTERS_DIR").is_some() {
            let expected = install_dir(pin.name, pin.version).unwrap().join(pin.entry);
            assert!(expected.ends_with("never-installed-acp/0.0.0-test/server"));
        }
    }
}
