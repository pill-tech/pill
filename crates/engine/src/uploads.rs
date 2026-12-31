//! Uploads — attachment staging on the chat's host device
//! (feature-inventory §3.7 "Uploads"; port of zeron's `uploads.ts`).
//!
//! The UI streams a file as base64 chunks (~60KB, sized for the relay when the
//! target device is remote); chunks stage on disk under `{uploads_root}/tmp/
//! {uploadId}/{seq}.b64` (surviving an engine restart mid-upload, unlike zeron's
//! in-memory buffers), and `commit` assembles them into
//! `{uploads_root}/{id8}-{name}` and returns the absolute path, which the
//! composer appends to the prompt so the agent can read the file from disk.
//! Attachments live on the host device — every read proxies through the owning
//! device via `ReadAttachmentChunk`. The edge only ever holds bytes in transit
//! to a Cloud machine, until it has them (docs/design/cloud-attachments.md).
//!
//! `read_chunk` serves attachments back in 45KB base64 chunks. Path jail:
//! only files under the uploads dir or a workspace-known chat cwd are readable
//! (the RPC layer supplies the cwd roots). Workspace files must be supported
//! image types, as in zeron; files in the uploads dir read back whatever their
//! type, so a queued message can restore them for editing.
//!
//! `read_chat_image_chunk` serves the images an agent's reply names in
//! Markdown, under a narrower jail: one chat's working folder only.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Serialize;

use crate::EngineError;

/// A pending upload must finish within this window (covers slow mesh links).
const STAGING_TTL: Duration = Duration::from_secs(10 * 60);

/// Queued-attachment ref scheme (2026-08-19 incident: attachment staging was
/// a blocking pre-step in front of QueueCommand, so a send died with the peer
/// link instead of queueing). A ref names bytes by identity instead of by a
/// device-local absolute path: `pending://{uploadId}/{fileName}`. The sender
/// commits the bytes to its OWN uploads dir first (fast, offline-safe), the
/// command queues immediately carrying refs, and the bytes chase it over the
/// peer link. Any device resolves a ref against its own uploads dir — the
/// deterministic committed name `{id8}-{sanitize(fileName)}` makes sender and
/// host land the same file at the same relative path.
pub const PENDING_REF_PREFIX: &str = "pending://";

pub fn is_pending_ref(path: &str) -> bool {
    path.starts_with(PENDING_REF_PREFIX)
}

/// `pending://{uploadId}/{fileName}` (fileName is the ORIGINAL name; sanitize
/// happens at resolution so both ends agree by construction).
pub fn pending_ref(upload_id: &str, file_name: &str) -> String {
    format!("{PENDING_REF_PREFIX}{upload_id}/{file_name}")
}

/// Split a pending ref into `(upload_id, file_name)`.
pub fn parse_pending_ref(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix(PENDING_REF_PREFIX)?;
    let (id, name) = rest.split_once('/')?;
    (!id.is_empty() && !name.is_empty()).then_some((id, name))
}

/// One queued attachment a `QueueCommand` asks the engine to deliver: the
/// bytes are already committed to THIS device's uploads dir under
/// `{id8}-{sanitize(file_name)}`; the transfer pushes them to the chat's
/// host device by upload identity (never by arbitrary path).
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentTransfer {
    pub upload_id: String,
    pub file_name: String,
}

/// Rewrite a landed ref to its absolute path everywhere a prompt names it. An
/// app capture names its image in an XML attribute, where both the ref and the
/// path are escaped; everywhere else they're plain text.
pub fn rewrite_pending_ref(prompt: &str, reference: &str, absolute: &str) -> String {
    let attribute = |path: &str| format!("image=\"{}\"", xml_attribute_escape(path));
    prompt
        .replace(&attribute(reference), &attribute(absolute))
        .replace(reference, absolute)
}

/// The escaping the composer gives an app capture's attributes.
fn xml_attribute_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\r' => escaped.push_str("&#13;"),
            '\n' => escaped.push_str("&#10;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// What a text's attachment-ref line (`- …`) lists.
fn listed(line: &str) -> Option<&str> {
    Some(line.trim_start().strip_prefix("- ")?.trim())
}

/// Pending refs listed on a text's attachment-ref lines (`- pending://…`).
/// Line-wise so file names with spaces survive intact.
pub fn pending_refs_in(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(listed)
        .filter(|path| is_pending_ref(path))
        .map(str::to_string)
        .collect()
}

/// What opens a text's list of its files ([`attachment_lines_in`]).
const FILE_LIST: &str = "Attached images (local files";

/// `text` with nothing [`pending_refs_in`] or [`attachment_lines_in`] would
/// read as a file: a listed ref goes in backticks and a list's heading reads
/// as quoted. For a sender whose words name no files (an agent's). Every
/// other word stays as written.
pub fn quote_file_refs(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| match listed(line).filter(|path| is_pending_ref(path)) {
            Some(path) => line.replacen(path, &format!("`{path}`"), 1),
            None => line.to_string(),
        })
        .collect::<String>()
        .replace(FILE_LIST, "Quoted attached images (local files")
}

/// Every path listed on a text's attachment-ref lines (`- …`), refs or not.
pub fn attachment_lines_in(text: &str) -> Vec<String> {
    let Some(at) = text.find(FILE_LIST) else {
        return Vec::new();
    };
    text[at..]
        .lines()
        .skip(1)
        .filter_map(listed)
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect()
}

/// The last component of `path` in either separator: a path made on another
/// device keeps its own (`C:\Users\…\x.png` read on macOS, or the reverse).
fn foreign_file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Whether `name` is a committed upload's (`{id8}-{sanitized name}`).
fn is_upload_name(name: &str) -> bool {
    let Some((id8, rest)) = name.split_once('-') else {
        return false;
    };
    id8.len() == 8
        && id8.chars().all(|c| c.is_ascii_alphanumeric())
        && !rest.is_empty()
        && sanitize(name) == name
}

/// Hard cap on an assembled file.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// Multiple of 3 so independent base64 chunks concatenate losslessly.
const READ_CHUNK_BYTES: u64 = 45_000;

/// `ReadAttachmentChunk` reply.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentChunk {
    pub name: String,
    pub mime_type: String,
    /// Base64 of this chunk's byte range.
    pub data: String,
    pub next_offset: u64,
    pub done: bool,
}

struct UploadsInner {
    /// Profile-scoped durable home for new committed attachments.
    dir: PathBuf,
    /// Chunk staging (`{uploads_root}/tmp/{uploadId}/`).
    tmp: PathBuf,
    /// Historical roots accepted for reads only. Writes and staging never use
    /// them. RwLock: a local-profile import adds its source root at runtime so
    /// imported transcripts resolve without an engine restart.
    read_only_roots: std::sync::RwLock<Vec<PathBuf>>,
}

#[derive(Clone)]
pub struct Uploads {
    inner: Arc<UploadsInner>,
}

impl Uploads {
    /// Use the historical device-global uploads directory.
    pub fn new(data_dir: &Path) -> Self {
        Self::from_root(&data_dir.join("uploads"))
    }

    /// Use an already-resolved profile uploads directory.
    pub fn from_root(dir: &Path) -> Self {
        Self::from_root_with_fallback(dir, None)
    }

    /// Use a profile root for all writes and an optional legacy read-only root.
    pub fn from_root_with_fallback(dir: &Path, legacy_read_root: Option<&Path>) -> Self {
        Self {
            inner: Arc::new(UploadsInner {
                tmp: dir.join("tmp"),
                dir: dir.to_path_buf(),
                read_only_roots: std::sync::RwLock::new(
                    legacy_read_root
                        .into_iter()
                        .map(Path::to_path_buf)
                        .collect(),
                ),
            }),
        }
    }

    /// The durable uploads dir (a path-jail root).
    pub fn dir(&self) -> &Path {
        &self.inner.dir
    }

    /// Accept `root` for reads from now on (idempotent). Profile import calls
    /// this so transcripts that embed absolute paths under the local profile's
    /// uploads root keep resolving after the switch to a synced profile.
    pub fn add_read_only_root(&self, root: &Path) {
        let mut roots = self
            .inner
            .read_only_roots
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !roots.iter().any(|r| r == root) {
            roots.push(root.to_path_buf());
        }
    }

    /// Stage one base64 chunk. Positional (`seq`) writes are IDEMPOTENT: a client
    /// retrying a chunk whose ack was lost overwrites the same slot instead of
    /// double-appending. Callers without `seq` get append-only behavior.
    pub fn append(&self, upload_id: &str, data: &str, seq: Option<u64>) -> Result<(), EngineError> {
        let dir = self.staging_dir(upload_id)?;
        self.sweep();
        std::fs::create_dir_all(&dir)?;
        let at = match seq {
            Some(seq) => seq,
            None => next_free_seq(&dir)?,
        };
        if at > 1_000_000 {
            return Err(EngineError::Other("Invalid chunk index".into()));
        }
        // Base64 inflates by ~4/3; bound the staged payload against the file cap.
        let staged: u64 = chunk_files(&dir)?
            .iter()
            .filter(|(seq, _)| *seq != at)
            .map(|(_, path)| std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))
            .sum();
        if (staged + data.len() as u64) * 3 / 4 > MAX_BYTES {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(EngineError::Other("Upload too large".into()));
        }
        std::fs::write(dir.join(format!("{at:06}.b64")), data)?;
        Ok(())
    }

    /// Assemble the staged chunks into a durable file and return its absolute
    /// path.
    pub fn commit(&self, upload_id: &str, file_name: &str) -> Result<String, EngineError> {
        let dir = self.staging_dir(upload_id)?;
        let mut parts = chunk_files(&dir)?;
        if parts.is_empty() {
            return Err(EngineError::Other("Unknown or expired upload".into()));
        }
        parts.sort_by_key(|(seq, _)| *seq);
        // Positional appends may leave holes if a chunk never arrived — joining
        // around them would silently corrupt the file.
        let mut joined = String::new();
        for (i, (seq, path)) in parts.iter().enumerate() {
            if *seq != i as u64 {
                return Err(EngineError::Other("Upload is missing a chunk".into()));
            }
            joined.push_str(std::fs::read_to_string(path)?.trim());
        }
        let bytes = BASE64
            .decode(joined.as_bytes())
            .map_err(|e| EngineError::Other(format!("upload is not valid base64: {e}")))?;
        if bytes.len() as u64 > MAX_BYTES {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(EngineError::Other("Upload too large".into()));
        }
        std::fs::create_dir_all(&self.inner.dir)?;
        let name = sanitize(file_name);
        let id8: String = upload_id.chars().take(8).collect();
        let path = self.inner.dir.join(format!("{id8}-{name}"));
        std::fs::write(&path, &bytes)?;
        let _ = std::fs::remove_dir_all(&dir);
        Ok(path.to_string_lossy().to_string())
    }

    /// Save whole bytes fetched from the edge's attachment store, at the path
    /// their `pending://` ref resolves to. Written aside and renamed: a landed
    /// ref must only ever name a complete file (the drain trusts `is_file`).
    pub fn commit_fetched(
        &self,
        upload_id: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<String, EngineError> {
        self.staging_dir(upload_id)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(EngineError::Other("Upload too large".into()));
        }
        std::fs::create_dir_all(&self.inner.dir)?;
        std::fs::create_dir_all(&self.inner.tmp)?;
        let target = self.pending_target(upload_id, file_name);
        let part = self.inner.tmp.join(format!("{upload_id}.fetched"));
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, &target)?;
        Ok(target.to_string_lossy().to_string())
    }

    /// The committed absolute path a pending ref resolves to on THIS device
    /// (`{uploads_dir}/{id8}-{sanitize(name)}`), whether or not it exists yet.
    pub fn pending_target(&self, upload_id: &str, file_name: &str) -> PathBuf {
        let id8: String = upload_id.chars().take(8).collect();
        // The id8 fragment becomes part of a file name — jail its charset the
        // same way staging does (a hostile ref must not traverse).
        let id8 = sanitize(&id8);
        self.inner
            .dir
            .join(format!("{id8}-{}", sanitize(file_name)))
    }

    /// This device's own copy of an upload named by a path made elsewhere:
    /// another device's or another OS user's uploads dir (its absolute path
    /// means nothing here), whose bytes were also committed here under the
    /// same deterministic `{id8}-{name}`. `None` when `path` is readable as it
    /// is, isn't an upload's, or this device has no such file.
    pub fn local_copy(&self, path: &str) -> Option<String> {
        if is_pending_ref(path) || Path::new(path).is_file() {
            return None;
        }
        let name = foreign_file_name(path);
        if !is_upload_name(name) {
            return None;
        }
        let read_roots = self
            .inner
            .read_only_roots
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        std::iter::once(self.inner.dir.clone())
            .chain(read_roots)
            .map(|root| root.join(name))
            .find(|candidate| candidate.is_file())
            .map(|found| found.to_string_lossy().to_string())
    }

    /// A path the agent can open on THIS device: a landed `pending://` ref's
    /// file, this device's copy of an upload named by another's path, else
    /// the path as given.
    pub fn localize(&self, path: &str) -> Option<String> {
        if is_pending_ref(path) {
            return self.resolve_pending(path);
        }
        self.local_copy(path)
    }

    /// Resolve a `pending://` ref against this device's uploads dir.
    /// `Some(absolute)` iff the bytes have landed here.
    pub fn resolve_pending(&self, path: &str) -> Option<String> {
        let (upload_id, file_name) = parse_pending_ref(path)?;
        let target = self.pending_target(upload_id, file_name);
        target
            .is_file()
            .then(|| target.to_string_lossy().to_string())
    }

    /// Read one 45KB chunk of an attachment. `extra_roots` are the workspace's
    /// known chat cwds — together with the uploads dir they form the path jail.
    pub fn read_chunk(
        &self,
        path: &str,
        offset: u64,
        extra_roots: &[PathBuf],
    ) -> Result<AttachmentChunk, EngineError> {
        use std::io::{Read, Seek};
        let file = self.inspect(path, extra_roots)?;
        let size = file.size;
        let start = offset.min(size);
        let next_offset = (start + READ_CHUNK_BYTES).min(size);
        // Read ONLY this chunk's byte range — never the whole file per chunk.
        let mut buf = vec![0u8; (next_offset - start) as usize];
        let mut handle = std::fs::File::open(&file.resolved)?;
        handle.seek(std::io::SeekFrom::Start(start))?;
        let mut read = 0usize;
        while read < buf.len() {
            let n = handle.read(&mut buf[read..])?;
            if n == 0 {
                break;
            }
            read += n;
        }
        buf.truncate(read);
        Ok(AttachmentChunk {
            name: file.name,
            mime_type: file.mime_type,
            data: BASE64.encode(&buf),
            next_offset,
            done: next_offset >= size,
        })
    }

    // ── internals ───────────────────────────────────────────────────────────

    fn staging_dir(&self, upload_id: &str) -> Result<PathBuf, EngineError> {
        // The id becomes a directory name — jail it to a safe charset.
        let ok = !upload_id.is_empty()
            && upload_id.len() <= 64
            && upload_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        if !ok {
            return Err(EngineError::Other("Invalid upload id".into()));
        }
        Ok(self.inner.tmp.join(upload_id))
    }

    /// Reclaim staging dirs whose newest chunk is older than the TTL (an upload
    /// abandoned mid-stream must not hold up to 32MB forever).
    fn sweep(&self) {
        let Ok(entries) = std::fs::read_dir(&self.inner.tmp) else {
            return;
        };
        for entry in entries.flatten() {
            let newest = std::fs::read_dir(entry.path())
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|f| f.metadata().ok()?.modified().ok())
                .max();
            // An empty dir is NOT free to reclaim: `append` creates the dir
            // before writing the first chunk, and parallel chunk uploads run
            // 3-wide — a sibling's sweep landing in that window deleted the
            // dir out from under the first write (v0.2.12 "Couldn't stage the
            // attachment locally"). Judge an empty dir by its own age.
            let newest = newest.or_else(|| entry.metadata().ok()?.modified().ok());
            let expired = match newest {
                Some(at) => at.elapsed().map(|age| age > STAGING_TTL).unwrap_or(false),
                None => false,
            };
            if expired {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    fn inspect(&self, path: &str, extra_roots: &[PathBuf]) -> Result<InspectedFile, EngineError> {
        let outside = || EngineError::Other("Attachment is outside the upload cache".into());
        // Queued-attachment refs resolve against this device's uploads dir
        // (present only once the transfer landed) — then jail as usual.
        let resolved_ref;
        // (So does an upload named by another device's or user's path, by
        // this device's copy of it.)
        let path = if is_pending_ref(path) {
            resolved_ref = self.resolve_pending(path).ok_or_else(outside)?;
            resolved_ref.as_str()
        } else if let Some(local) = self.local_copy(path) {
            resolved_ref = local;
            resolved_ref.as_str()
        } else {
            path
        };
        let read_roots = self
            .inner
            .read_only_roots
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let roots: Vec<&Path> = std::iter::once(self.inner.dir.as_path())
            .chain(read_roots.iter().map(PathBuf::as_path))
            .chain(extra_roots.iter().map(PathBuf::as_path))
            .collect();
        let resolved = jail(path, &roots).ok_or_else(outside)?;
        let meta = std::fs::metadata(&resolved)?;
        if !meta.is_file() {
            return Err(EngineError::Other("Attachment is not a file".into()));
        }
        if meta.len() > MAX_BYTES {
            return Err(EngineError::Other("Attachment is too large".into()));
        }
        // Files the user attached themselves read back whatever their type (a
        // queued message restores them for editing); other roots stay image-only.
        let mime_type = match mime_by_ext(&resolved) {
            Some(mime) => mime,
            None if std::fs::canonicalize(&self.inner.dir)
                .is_ok_and(|uploads| resolved.starts_with(uploads)) =>
            {
                "application/octet-stream"
            }
            None => {
                return Err(EngineError::Other(
                    "Attachment is not a supported image".into(),
                ));
            }
        };
        Ok(InspectedFile {
            name: resolved
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "attachment".into()),
            mime_type: mime_type.to_string(),
            size: meta.len(),
            resolved,
        })
    }
}

struct InspectedFile {
    resolved: PathBuf,
    name: String,
    mime_type: String,
    size: u64,
}

/// `path` canonicalized, when it lies strictly inside one of `roots`.
///
/// Jailed lexically BEFORE any filesystem call: tool chips and replies send
/// paths an agent printed, and merely opening `\\host\share\a.png` (or an
/// autofs `/net/host/…`) reaches out to that host — on Windows with the
/// user's NTLM credentials. Roots match in raw and canonical form (`/var` vs
/// `/private/var`, symlinked cwds). Then BOTH sides are canonicalized, so
/// symlinks can't escape.
fn jail(path: &str, roots: &[&Path]) -> Option<PathBuf> {
    let requested = lexical_components(Path::new(path))?;
    let lexically_allowed = roots.iter().any(|root| {
        let canonical = std::fs::canonicalize(root).ok();
        [Some(*root), canonical.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(lexical_components)
            .any(|root| requested.len() > root.len() && requested.starts_with(&root))
    });
    if !lexically_allowed {
        return None;
    }
    let resolved = std::fs::canonicalize(path).ok()?;
    roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .any(|root| resolved.starts_with(&root) && resolved != root)
        .then_some(resolved)
}

/// [`jail`] for one root, without following a single link below it: each
/// component under the root is `lstat`ed before anything resolves the path,
/// and a symlink (a Windows junction counts) refuses it unfollowed. So a link
/// a repository planted can't send the read anywhere, not even to look: a
/// junction to `\\host\share` would reach that host with the user's
/// credentials. The root itself may sit behind links (`/tmp` →
/// `/private/tmp`): a path matches it raw or canonical. Links swapped in
/// after the walk aren't guarded: only the user's own processes could, and
/// they can read all this already.
fn jail_without_links(path: &str, root: &Path) -> Option<PathBuf> {
    let requested = lexical_components(Path::new(path))?;
    let canonical_root = std::fs::canonicalize(root).ok()?;
    let depth = [root, canonical_root.as_path()]
        .into_iter()
        .filter_map(lexical_components)
        .find(|root| requested.len() > root.len() && requested.starts_with(root))?
        .len();
    let mut walked = canonical_root.clone();
    for name in &requested[depth..] {
        #[cfg(windows)]
        if is_windows_device_name(name) {
            return None;
        }
        walked.push(name);
        if std::fs::symlink_metadata(&walked)
            .ok()?
            .file_type()
            .is_symlink()
        {
            return None;
        }
    }
    let resolved = std::fs::canonicalize(&walked).ok()?;
    (resolved.starts_with(&canonical_root) && resolved != canonical_root).then_some(resolved)
}

/// A name Windows opens as a device in any folder and with any extension
/// (`NUL.png`, `com1.jpg`, `CONIN$`), reaching a port or the console instead
/// of a file.
#[cfg_attr(not(windows), allow(dead_code))]
fn is_windows_device_name(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    let stem = name
        .split(['.', ':'])
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ');
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|n| {
            let mut chars = n.chars();
            chars
                .next()
                .is_some_and(|c| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³'))
                && chars.next().is_none()
        })
    };
    matches!(stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || numbered("COM")
        || numbered("LPT")
}

/// One chunk of an image an agent's reply names in Markdown (`![alt](path)`),
/// read from strictly inside `root`, the chat's working folder as configured
/// (the RPC layer resolves it and refuses home and anything above it), with
/// no link on the way ([`jail_without_links`]). Only a PNG, JPEG, WebP, or
/// GIF by its extension AND its first bytes, of at most
/// [`zeron_proto::IMAGE_MAX_BYTES`]: not the uploads dir, not another chat's
/// folder, not any other file type.
pub fn read_chat_image_chunk(
    path: &str,
    offset: u64,
    root: &Path,
) -> Result<AttachmentChunk, EngineError> {
    use std::io::{Read, Seek};
    let refused = |why: &str| EngineError::Other(why.into());
    let resolved = jail_without_links(path, root)
        .ok_or_else(|| refused("Image is outside the chat's folder, or behind a link"))?;
    let meta = std::fs::metadata(&resolved)?;
    if !meta.is_file() {
        return Err(refused("Image is not a file"));
    }
    if meta.len() > zeron_proto::IMAGE_MAX_BYTES as u64 {
        return Err(refused("Image is too large"));
    }
    let mime_type = mime_by_ext(&resolved)
        .filter(|mime| {
            matches!(
                *mime,
                "image/png" | "image/jpeg" | "image/webp" | "image/gif"
            )
        })
        .ok_or_else(|| refused("Not a PNG, JPEG, WebP, or GIF image"))?;
    let mut file = std::fs::File::open(&resolved)?;
    let mut head = Vec::with_capacity(12);
    (&mut file).take(12).read_to_end(&mut head)?;
    if raster_signature(&head).map(|(_, mime)| mime) != Some(mime_type) {
        return Err(refused("Image content doesn't match its name"));
    }
    let size = meta.len();
    let start = offset.min(size);
    let next_offset = (start + READ_CHUNK_BYTES).min(size);
    file.seek(std::io::SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity((next_offset - start) as usize);
    file.take(next_offset - start).read_to_end(&mut buf)?;
    Ok(AttachmentChunk {
        name: resolved
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "image".into()),
        mime_type: mime_type.to_string(),
        data: BASE64.encode(&buf),
        next_offset,
        done: next_offset >= size,
    })
}

/// An absolute local path's components with `.`/`..` resolved WITHOUT
/// touching the filesystem. `None` for relative or drive-relative paths and
/// for any Windows prefix but a drive letter (UNC, `\\.\` devices, verbatim
/// non-disk). `C:` and `\\?\C:` agree; Windows compares case-insensitively.
fn lexical_components(path: &Path) -> Option<Vec<std::ffi::OsString>> {
    use std::path::{Component, Prefix};
    if !path.is_absolute() {
        return None;
    }
    let mut out: Vec<std::ffi::OsString> = Vec::new();
    // Prefix + root: `/..` is `/`, so `..` never pops below them.
    let mut anchor = 0;
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                    out.push(format!("{}:", drive.to_ascii_uppercase() as char).into());
                    anchor = out.len();
                }
                _ => return None,
            },
            Component::RootDir => {
                out.push(std::path::MAIN_SEPARATOR_STR.into());
                anchor = out.len();
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if out.len() > anchor {
                    out.pop();
                }
            }
            Component::Normal(name) => {
                #[cfg(windows)]
                out.push(name.to_string_lossy().to_lowercase().into());
                #[cfg(not(windows))]
                out.push(name.to_os_string());
            }
        }
    }
    Some(out)
}

fn chunk_files(dir: &Path) -> Result<Vec<(u64, PathBuf)>, EngineError> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(Vec::new());
    };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let seq = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse::<u64>().ok());
        if let Some(seq) = seq
            && path.extension().and_then(|e| e.to_str()) == Some("b64")
        {
            files.push((seq, path));
        }
    }
    Ok(files)
}

fn next_free_seq(dir: &Path) -> Result<u64, EngineError> {
    Ok(chunk_files(dir)?
        .iter()
        .map(|(seq, _)| seq + 1)
        .max()
        .unwrap_or(0))
}

fn sanitize(file_name: &str) -> String {
    let base = Path::new(file_name)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let tail: String = cleaned
        .chars()
        .rev()
        .take(MAX_STORED_ID)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if tail.is_empty() {
        "upload".into()
    } else {
        tail
    }
}

fn mime_by_ext(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "svg" => Some("image/svg+xml"),
        "bmp" => Some("image/bmp"),
        "tif" | "tiff" => Some("image/tiff"),
        "avif" => Some("image/avif"),
        "heic" => Some("image/heic"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_text_names_no_files_and_keeps_its_words() {
        let sent = "Look:\r\n- pending://up-1/a b.png\r\n  -   pending://up-2/c.png  \n\
                    \u{a0}- pending://up-3/d.png\n- plain\nsee pending://up-4/e.png\n\n\
                    Attached images (local files — open them to view):\n- /x/abcd1234-f.png\n- pending://up-5/g.png";
        assert_eq!(pending_refs_in(sent).len(), 4);
        assert_eq!(attachment_lines_in(sent), ["/x/abcd1234-f.png", "pending://up-5/g.png"]);
        let quoted = quote_file_refs(sent);
        assert_eq!(pending_refs_in(&quoted), Vec::<String>::new(), "{quoted}");
        assert_eq!(attachment_lines_in(&quoted), Vec::<String>::new(), "{quoted}");
        assert_eq!(
            quoted,
            "Look:\r\n- `pending://up-1/a b.png`\r\n  -   `pending://up-2/c.png`  \n\
             \u{a0}- `pending://up-3/d.png`\n- plain\nsee pending://up-4/e.png\n\n\
             Quoted attached images (local files — open them to view):\n- /x/abcd1234-f.png\n- `pending://up-5/g.png`"
        );
        assert_eq!(quote_file_refs(&quoted), quoted, "once is enough");
        for plain in ["", "\n", "- one\n- two\n", "no list, no refs"] {
            assert_eq!(quote_file_refs(plain), plain);
        }
    }

    #[test]
    fn visual_assets_sit_beside_the_script_and_leave_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(dir.path());
        let assets = vec![
            ("prism.glb".to_owned(), b"glb".to_vec()),
            ("sky.hdr".to_owned(), b"hdr".to_vec()),
        ];
        uploads.store_visual_assets("v:abc", &assets).unwrap();
        let script = uploads
            .store_visual("v:abc", "return ui.text 'hi'")
            .unwrap();
        let stem = script.strip_suffix("-visual.luau").unwrap();
        let names: Vec<String> =
            serde_json::from_slice(&std::fs::read(format!("{stem}-assets.json")).unwrap()).unwrap();
        assert_eq!(names, ["prism.glb", "sky.hdr"]);
        assert_eq!(
            std::fs::read(format!("{stem}-asset-sky.hdr")).unwrap(),
            b"hdr"
        );
        uploads.remove_visual("v:abc");
        assert_eq!(std::fs::read_dir(uploads.dir()).unwrap().count(), 0);
    }

    fn encoded(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(width, height)
            .write_to(&mut bytes, format)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn shown_images_are_sniffed_and_stored_under_their_id() {
        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(dir.path());
        let png = encoded(3, 2, image::ImageFormat::Png);
        let image = uploads
            .store_shown_image("img:abc", "../shots/before fold.png", &png)
            .unwrap();
        assert!(image.path.ends_with("img_abc-image.png"), "{}", image.path);
        assert_eq!(std::fs::read(&image.path).unwrap(), png);
        assert_eq!(image.name, "before_fold.png");
        assert_eq!(image.mime_type, "image/png");
        // A JPEG named .png is stored as what it is.
        let jpeg = uploads
            .store_shown_image(
                "img:def",
                "photo.png",
                &encoded(3, 2, image::ImageFormat::Jpeg),
            )
            .unwrap();
        assert!(jpeg.path.ends_with("-image.jpg") && jpeg.mime_type == "image/jpeg");
        let refuse = |bytes: &[u8]| {
            uploads
                .store_shown_image("img:ghi", "notes.png", bytes)
                .unwrap_err()
                .to_string()
        };
        let error = refuse(b"plain text");
        assert!(error.contains("not a PNG"), "{error}");
        let error = refuse(b"\x89PNG\r\n\x1a\ntruncated");
        assert!(error.contains("unreadable png image"), "{error}");
        let error = refuse(&encoded(4097, 1, image::ImageFormat::Png));
        assert!(
            error.contains("a 4097x1 image") && error.contains("downscale"),
            "{error}"
        );
        assert_eq!(std::fs::read_dir(uploads.dir()).unwrap().count(), 2);
    }

    #[test]
    fn sanitize_names() {
        assert_eq!(sanitize("../../etc/passwd"), "passwd");
        assert_eq!(sanitize("my photo (1).png"), "my_photo__1_.png");
        assert_eq!(sanitize(""), "upload");
    }

    #[test]
    fn sweep_spares_a_fresh_empty_staging_dir() {
        // The parallel-chunk race: uploader A has created its staging dir but
        // not yet written chunk 0 when uploader B's sweep runs. The empty dir
        // must survive; only an ABANDONED empty dir (older than the TTL) goes.
        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(dir.path());
        let racing = dir.path().join("tmp").join("upload-racing");
        std::fs::create_dir_all(&racing).unwrap();

        uploads.append("upload-other", "aGk=", Some(0)).unwrap();
        assert!(racing.exists(), "fresh empty staging dir was reclaimed");

        let stale = std::time::SystemTime::now() - (STAGING_TTL + Duration::from_secs(60));
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // A directory handle needs backup semantics; setting its timestamp
            // needs FILE_WRITE_ATTRIBUTES rather than write access to its data.
            options.custom_flags(0x02000000).access_mode(0x100);
        }
        options.open(&racing).unwrap().set_modified(stale).unwrap();
        uploads.append("upload-other", "aGk=", Some(0)).unwrap();
        assert!(
            !racing.exists(),
            "abandoned empty staging dir must be swept"
        );
    }

    #[test]
    fn commit_assembles_chunks_into_a_durable_file() {
        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(dir.path());
        uploads
            .append("upload-1", &BASE64.encode(b"local"), Some(0))
            .unwrap();

        let path = uploads.commit("upload-1", "image.png").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"local");
        assert!(!dir.path().join("tmp").join("upload-1").exists());
    }

    #[test]
    fn pending_refs_round_trip_and_resolve_after_commit() {
        assert_eq!(
            pending_ref("abcd1234-rest", "my photo (1).png"),
            "pending://abcd1234-rest/my photo (1).png"
        );
        assert_eq!(
            parse_pending_ref("pending://abcd1234-rest/my photo (1).png"),
            Some(("abcd1234-rest", "my photo (1).png"))
        );
        assert_eq!(parse_pending_ref("pending://no-slash"), None);
        assert_eq!(parse_pending_ref("/tmp/plain.png"), None);

        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(dir.path());
        let r = pending_ref("abcd1234-rest", "my photo (1).png");
        // Not landed yet.
        assert_eq!(uploads.resolve_pending(&r), None);
        // Commit under the SAME identity → the ref resolves to the committed
        // path (the invariant sender and host both rely on).
        uploads
            .append("abcd1234-rest", &BASE64.encode(b"img"), Some(0))
            .unwrap();
        let committed = uploads.commit("abcd1234-rest", "my photo (1).png").unwrap();
        assert_eq!(uploads.resolve_pending(&r), Some(committed));
    }

    /// One upload committed here, as `{id8}-image.png`.
    fn committed_here(uploads: &Uploads) -> String {
        uploads
            .append(
                "2fbd2b3b-9c1e",
                &BASE64.encode(b"\x89PNG\r\n\x1a\n"),
                Some(0),
            )
            .unwrap();
        uploads.commit("2fbd2b3b-9c1e", "image.png").unwrap()
    }

    #[test]
    fn another_users_windows_path_finds_this_devices_copy() {
        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::new(dir.path());
        let here = committed_here(&uploads);
        let theirs = r"C:\Users\ADMIN\AppData\Local\Zeron\uploads\2fbd2b3b-image.png";
        assert_eq!(uploads.local_copy(theirs), Some(here.clone()));
        assert_eq!(uploads.localize(theirs), Some(here.clone()));
        // Forward slashes too (another Mac's, or a Windows path written so).
        let other = "/Users/someone/.zeron/uploads/2fbd2b3b-image.png";
        assert_eq!(uploads.local_copy(other), Some(here.clone()));
        let mixed = "C:/Users/ADMIN/AppData/Local/Zeron/uploads/2fbd2b3b-image.png";
        assert_eq!(uploads.local_copy(mixed), Some(here));
    }

    #[test]
    fn a_path_that_reads_here_or_isnt_an_upload_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::new(dir.path());
        let here = committed_here(&uploads);
        assert_eq!(uploads.local_copy(&here), None, "already this device's");
        assert_eq!(
            uploads.local_copy(r"C:\Users\ADMIN\Pictures\image.png"),
            None
        );
        assert_eq!(
            uploads.local_copy(r"C:\Users\ADMIN\uploads\0badf00d-image.png"),
            None
        );
        assert_eq!(
            uploads.local_copy(r"C:\Users\ADMIN\uploads\2fbd2b3b-image (1).png"),
            None
        );
        assert_eq!(uploads.local_copy(r"C:\x\..\2fbd2b3b-image.png\.."), None);
    }

    #[test]
    fn another_users_path_reads_back_from_this_devices_copy() {
        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::new(dir.path());
        committed_here(&uploads);
        let theirs = r"C:\Users\ADMIN\AppData\Local\Zeron\uploads\2fbd2b3b-image.png";
        let chunk = uploads.read_chunk(theirs, 0, &[]).unwrap();
        assert_eq!(chunk.name, "2fbd2b3b-image.png");
        assert_eq!(BASE64.decode(chunk.data).unwrap(), b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn attachment_lines_are_every_listed_path() {
        let text = "Look\n\nAttached images (local files — open them to view):\n- C:\\Users\\ADMIN\\uploads\\2fbd2b3b-image.png\n- pending://u2/c.png";
        assert_eq!(
            attachment_lines_in(text),
            vec![
                "C:\\Users\\ADMIN\\uploads\\2fbd2b3b-image.png".to_string(),
                "pending://u2/c.png".to_string()
            ]
        );
        assert!(attachment_lines_in("- a list item with no trailer").is_empty());
    }

    #[test]
    fn a_capture_attribute_and_the_trailer_each_get_their_own_spelling() {
        let reference = "pending://u1/a&b.png";
        let prompt = "look\n\n<appshot app=\"Notes\" image=\"pending://u1/a&amp;b.png\">\nbody\n</appshot>\n\n- pending://u1/a&b.png";
        assert_eq!(
            rewrite_pending_ref(prompt, reference, "/home/o'neil/u1-a_b.png"),
            "look\n\n<appshot app=\"Notes\" image=\"/home/o&apos;neil/u1-a_b.png\">\nbody\n</appshot>\n\n- /home/o'neil/u1-a_b.png"
        );
        // A name with nothing to escape still gets an escaped path in the attribute.
        let plain = "<appshot image=\"pending://u1/a.png\">\n- pending://u1/a.png";
        assert_eq!(
            rewrite_pending_ref(plain, "pending://u1/a.png", "/a&b/a.png"),
            "<appshot image=\"/a&amp;b/a.png\">\n- /a&b/a.png"
        );
    }

    #[test]
    fn fetched_bytes_land_where_the_ref_resolves() {
        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::new(dir.path());
        let reference = pending_ref("abcd1234-rest", "my photo (1).png");
        assert_eq!(uploads.resolve_pending(&reference), None);

        let path = uploads
            .commit_fetched("abcd1234-rest", "my photo (1).png", b"png")
            .unwrap();
        assert_eq!(uploads.resolve_pending(&reference).as_deref(), Some(path.as_str()));
        assert_eq!(std::fs::read(&path).unwrap(), b"png");
        // Nothing half-written stays behind, and a bad id can't name a path.
        assert_eq!(std::fs::read_dir(dir.path().join("uploads/tmp")).unwrap().count(), 0);
        assert!(uploads.commit_fetched("../evil", "a.png", b"png").is_err());
    }

    #[test]
    fn pending_refs_in_scans_ref_lines_only() {
        let text = "See the attached image(s).\n\nAttached images (local files — open them to view):\n- pending://u1/a b.png\n- /abs/other.png\n- pending://u2/c.png";
        assert_eq!(
            pending_refs_in(text),
            vec![
                "pending://u1/a b.png".to_string(),
                "pending://u2/c.png".to_string()
            ]
        );
        assert!(pending_refs_in("mentions pending://u1/x.png inline only").is_empty());
    }

    #[test]
    fn uploaded_files_of_any_type_read_back_but_other_roots_stay_image_only() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(dir.path());
        for (id, name, bytes) in [
            ("u1", "notes.md", &b"# notes"[..]),
            ("u2", "empty.bin", b""),
        ] {
            uploads.append(id, &BASE64.encode(bytes), Some(0)).unwrap();
            let path = uploads.commit(id, name).unwrap();
            let chunk = uploads.read_chunk(&path, 0, &[]).unwrap();
            assert_eq!(chunk.mime_type, "application/octet-stream");
            assert!(chunk.done);
        }
        // A non-image in a workspace root is still refused.
        let notes = workspace.path().join("notes.md");
        std::fs::write(&notes, "# not an upload").unwrap();
        assert!(
            uploads
                .read_chunk(
                    notes.to_str().unwrap(),
                    0,
                    &[workspace.path().to_path_buf()]
                )
                .is_err()
        );
    }

    #[test]
    fn pending_ref_traversal_cannot_escape_the_jail() {
        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(dir.path());
        // Hostile names sanitize into the jail rather than traversing out.
        let target = uploads.pending_target("../../../etc", "../../passwd");
        assert!(target.starts_with(dir.path()));
        assert!(!target.to_string_lossy().contains(".."));
    }

    #[test]
    fn network_and_escaping_paths_are_refused_before_touching_the_filesystem() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(dir.path());
        let roots = [workspace.path().to_path_buf()];
        std::fs::write(workspace.path().join("shot.png"), b"png").unwrap();
        std::fs::write(elsewhere.path().join("shot.png"), b"png").unwrap();
        let inside = workspace.path().join("shot.png");
        assert!(
            uploads
                .read_chunk(inside.to_str().unwrap(), 0, &roots)
                .is_ok()
        );
        let escape = workspace
            .path()
            .join("..")
            .join(elsewhere.path().file_name().unwrap())
            .join("shot.png");
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut paths = vec![
            r"\\host\share\x.png".to_string(),
            "//host/share/x.png".into(),
            r"\\?\UNC\host\share\x.png".into(),
            r"\\.\pipe\x.png".into(),
            "file:////host/share/x.png".into(),
            "/net/somehost/x.png".into(),
            "C:x.png".into(),
            "shot.png".into(),
            escape.to_string_lossy().into_owned(),
        ];
        // A link from outside every root into one canonicalizes inside the
        // jail; refusing it proves the lexical check runs before any
        // filesystem call on the requested path.
        #[cfg(unix)]
        {
            let link = elsewhere.path().join("link");
            std::os::unix::fs::symlink(workspace.path(), &link).unwrap();
            paths.push(link.join("shot.png").to_string_lossy().into_owned());
        }
        for path in paths {
            let error = uploads
                .read_chunk(&path, 0, &roots)
                .expect_err(&format!("accepted {path:?}"));
            assert!(
                error.to_string().contains("outside the upload cache"),
                "{path:?}: {error}"
            );
        }
    }

    #[test]
    fn chat_images_read_only_raster_files_inside_the_chat_folder() {
        let folder = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let png = encoded(3, 2, image::ImageFormat::Png);
        std::fs::create_dir(folder.path().join("shots")).unwrap();
        let inside = folder.path().join("shots").join("before.png");
        std::fs::write(&inside, &png).unwrap();
        let chunk = read_chat_image_chunk(inside.to_str().unwrap(), 0, folder.path()).unwrap();
        assert_eq!(BASE64.decode(&chunk.data).unwrap(), png);
        assert!(chunk.done && chunk.mime_type == "image/png" && chunk.name == "before.png");

        // A long file arrives in chunks that concatenate to it.
        let mut long = png.clone();
        long.resize(100_000, 7);
        std::fs::write(folder.path().join("long.png"), &long).unwrap();
        let long_path = folder.path().join("long.png");
        let (mut offset, mut read) = (0, Vec::new());
        loop {
            let chunk =
                read_chat_image_chunk(long_path.to_str().unwrap(), offset, folder.path()).unwrap();
            read.extend(BASE64.decode(&chunk.data).unwrap());
            if chunk.done {
                break;
            }
            offset = chunk.next_offset;
        }
        assert_eq!(read, long);

        std::fs::write(elsewhere.path().join("x.png"), &png).unwrap();
        std::fs::write(folder.path().join("notes.txt"), b"secret").unwrap();
        std::fs::write(folder.path().join("fake.png"), b"secret, not a png").unwrap();
        std::fs::write(
            folder.path().join("photo.png"),
            encoded(3, 2, image::ImageFormat::Jpeg),
        )
        .unwrap();
        std::fs::write(folder.path().join("logo.svg"), b"<svg/>").unwrap();
        let big = folder.path().join("big.png");
        std::fs::File::create(&big)
            .unwrap()
            .set_len(zeron_proto::IMAGE_MAX_BYTES as u64 + 1)
            .unwrap();
        let escape = folder
            .path()
            .join("..")
            .join(elsewhere.path().file_name().unwrap())
            .join("x.png");
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut refused = vec![
            (elsewhere.path().join("x.png"), "outside the chat's folder"),
            (escape, "outside the chat's folder"),
            (folder.path().to_path_buf(), "outside the chat's folder"),
            (PathBuf::from("before.png"), "outside the chat's folder"),
            (
                PathBuf::from(r"\\host\share\x.png"),
                "outside the chat's folder",
            ),
            (
                PathBuf::from("//host/share/x.png"),
                "outside the chat's folder",
            ),
            (folder.path().join("shots"), "not a file"),
            (folder.path().join("notes.txt"), "Not a PNG"),
            (folder.path().join("logo.svg"), "Not a PNG"),
            (folder.path().join("fake.png"), "doesn't match its name"),
            (folder.path().join("photo.png"), "doesn't match its name"),
            (big, "too large"),
        ];
        // No link is followed, even one that stays inside; a FIFO is never
        // opened (it would block the read).
        #[cfg(unix)]
        {
            let link = |target: &Path, name: &str| {
                let link = folder.path().join(name);
                std::os::unix::fs::symlink(target, &link).unwrap();
                link
            };
            refused.extend([
                (
                    link(&elsewhere.path().join("x.png"), "out.png"),
                    "behind a link",
                ),
                (link(&inside, "alias.png"), "behind a link"),
                (
                    link(&folder.path().join("shots"), "linked").join("before.png"),
                    "behind a link",
                ),
            ]);
            let fifo = folder.path().join("pipe.png");
            if std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .is_ok_and(|status| status.success())
            {
                refused.push((fifo, "not a file"));
            }
        }
        for (path, why) in refused {
            let error = read_chat_image_chunk(&path.to_string_lossy(), 0, folder.path())
                .expect_err(&format!("read {path:?}"))
                .to_string();
            assert!(error.contains(why), "{path:?}: {error}");
        }

        // A folder behind links (its own, or an ancestor's: `/tmp` and
        // `/var` on macOS) serves its images by the name the chat knows it
        // by and by its real one, the links resolved.
        #[cfg(unix)]
        {
            let real = std::fs::canonicalize(&inside).unwrap();
            let via = elsewhere.path().join("chat-folder");
            std::os::unix::fs::symlink(folder.path(), &via).unwrap();
            for (root, path) in [
                (folder.path(), inside.clone()),
                (folder.path(), real.clone()),
                (via.as_path(), via.join("shots").join("before.png")),
                (via.as_path(), real.clone()),
            ] {
                let chunk = read_chat_image_chunk(path.to_str().unwrap(), 0, root)
                    .unwrap_or_else(|e| panic!("{path:?} in {root:?}: {e}"));
                assert_eq!(BASE64.decode(&chunk.data).unwrap(), png);
            }
        }
    }

    #[test]
    fn windows_device_names_are_recognized_whatever_their_extension() {
        let device = |name: &str| is_windows_device_name(std::ffi::OsStr::new(name));
        for name in [
            "CON",
            "nul.png",
            "Aux.jpg",
            "prn .gif",
            "com1.png",
            "LPT9.webp",
            "com¹.png",
            "conin$.png",
            "CONOUT$",
            "con:x.png",
        ] {
            assert!(device(name), "{name}");
        }
        for name in [
            "console.png",
            "com10.png",
            "lpt.png",
            "nul2.png",
            "before.png",
            "aux_",
        ] {
            assert!(!device(name), "{name}");
        }
    }

    #[test]
    fn lexical_components_resolve_dots_and_refuse_non_disk_prefixes() {
        let lexical = |path: &str| lexical_components(Path::new(path));
        assert_eq!(lexical("/a/./b/../c/../../.."), lexical("/"));
        assert_eq!(lexical("/a/b/../c.png"), lexical("/a/c.png"));
        assert_eq!(lexical("relative/c.png"), None);
        #[cfg(windows)]
        {
            assert_eq!(lexical(r"\\?\c:\A\b.png"), lexical(r"C:\a\B.PNG"));
            assert_eq!(lexical(r"C:\..\..\a.png"), lexical(r"C:\a.png"));
            for path in [
                r"\\host\share\x.png",
                "//host/share/x.png",
                r"\\?\UNC\host\share\x.png",
                r"\\.\pipe\x.png",
                r"\\?\pipe\x.png",
                "C:x.png",
                r"\x.png",
            ] {
                assert_eq!(lexical(path), None, "{path}");
            }
        }
    }
}

/// Imported generated media: only these sanitized fields may leave the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedImage {
    pub path: String,
    pub name: String,
    pub mime_type: String,
    pub size: u64,
}

const MAX_GENERATED_IMAGE_BYTES: u64 = 24 * 1024 * 1024;

/// The longest id [`sanitize`] keeps whole: past it, an id loses its start,
/// and with it the chat its file is named by.
const MAX_STORED_ID: usize = 80;

/// A SHA-256 in lowercase hex.
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// What names a chat in its pictures' file names: the first 16 hex digits of
/// its id's SHA-256 ([`Uploads::purge_chat_images`] finds them by it).
pub fn chat_image_tag(chat_id: &str) -> String {
    let mut tag = sha256_hex(chat_id.as_bytes());
    tag.truncate(16);
    tag
}

/// The uploads id of a picture a tool result carried: `tool-<chat>-<bytes>`,
/// the bytes by the first 48 hex digits of their SHA-256. The same bytes in a
/// chat name one file; in two chats, two. Short enough to be stored whole.
pub fn tool_image_id(chat_id: &str, bytes: &[u8]) -> String {
    format!(
        "tool-{}-{}",
        chat_image_tag(chat_id),
        &sha256_hex(bytes)[..48]
    )
}

/// What a picture an agent of a chat generated is stored as, but for its
/// `-generated.<ext>`: short enough to be stored whole.
fn chat_generated_stem(chat_id: &str, stable_key: &str) -> String {
    let key = sha256_hex(stable_key.as_bytes());
    format!("gen-{}-{}", chat_image_tag(chat_id), &key[..48])
}

/// The uploads id of a picture an agent shows in a chat (`id`: `img:<uuid>`):
/// `shown-<chat>-<uuid>`, short enough to be stored whole.
pub fn shown_image_id(chat_id: &str, id: &str) -> String {
    let prefix = format!("shown-{}-", chat_image_tag(chat_id));
    // ASCII alone, so any byte is a boundary.
    let own = sanitize(id.strip_prefix("img:").unwrap_or(id));
    let from = own.len().saturating_sub(MAX_STORED_ID - prefix.len());
    format!("{prefix}{}", &own[from..])
}

/// The uploads id of a visual an agent shows in a chat (`id`: `v:<uuid>`):
/// `vis-<chat>-<uuid>`, short enough to be stored whole. Its script and the
/// files beside it are all named by it, so they go with their chat
/// ([`Uploads::purge_chats_media`]).
pub fn visual_id(chat_id: &str, id: &str) -> String {
    let prefix = format!("vis-{}-", chat_image_tag(chat_id));
    // ASCII alone, so any byte is a boundary.
    let own = sanitize(id.strip_prefix("v:").unwrap_or(id));
    let from = own.len().saturating_sub(MAX_STORED_ID - prefix.len());
    format!("{prefix}{}", &own[from..])
}

/// Characters [`sanitize`] leaves as they are, at least one.
fn is_safe(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// `text` as `len` lowercase hex digits.
fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The name without its extension, when that is one pictures are stored
/// with.
fn picture_stem(name: &str) -> Option<&str> {
    match name.rsplit_once('.') {
        Some((stem, "png" | "jpg" | "webp" | "gif")) => Some(stem),
        _ => None,
    }
}

/// Whether `name` is a file stored for the chat of `tag`: a picture
/// ([`is_chat_image_file`]) or one of a visual's ([`is_chat_visual_file`]).
fn is_chat_media_file(name: &str, tag: &str) -> bool {
    is_chat_image_file(name, tag) || is_chat_visual_file(name, tag)
}

/// Whether `name` is a visual's script, list of files or file stored for
/// the chat of `tag`, by the exact names they have under a [`visual_id`].
fn is_chat_visual_file(name: &str, tag: &str) -> bool {
    if !is_hex(tag, 16) {
        return false;
    }
    let Some(own) = name
        .strip_prefix("vis-")
        .and_then(|rest| rest.strip_prefix(tag))
        .and_then(|rest| rest.strip_prefix('-'))
    else {
        return false;
    };
    own.strip_suffix("-visual.luau").is_some_and(is_safe)
        || own.strip_suffix("-assets.json").is_some_and(is_safe)
        || own
            .split_once("-asset-")
            .is_some_and(|(id, asset)| is_safe(id) && is_safe(asset))
}

/// Whether `name` is a picture's from before names had their chat:
/// `img_<id>-image.<ext>`, one an agent showed, or
/// `<64 hex digits>-generated.<ext>`, one it generated. Never a member's
/// upload, nor a name that has a chat, whichever it is.
fn is_untagged_image(name: &str) -> bool {
    let Some(stem) = picture_stem(name) else {
        return false;
    };
    stem.strip_prefix("img_")
        .and_then(|rest| rest.strip_suffix("-image"))
        .is_some_and(is_safe)
        || stem
            .strip_suffix("-generated")
            .is_some_and(|key| is_hex(key, 64))
}

/// The stem (`v_<id>`) that names a visual's files, from its script's name
/// from before names had their chat: `v_<id>-visual.luau`.
fn untagged_visual_stem(name: &str) -> Option<&str> {
    let stem = name.strip_suffix("-visual.luau")?;
    stem.strip_prefix("v_").is_some_and(is_safe).then_some(stem)
}

/// Whether `name` is a file of the visual of `stem`: its script, its list
/// of files or one of them.
fn is_visual_file_of(name: &str, stem: &str) -> bool {
    name.strip_prefix(stem).is_some_and(|rest| {
        matches!(rest, "-visual.luau" | "-assets.json")
            || rest.strip_prefix("-asset-").is_some_and(is_safe)
    })
}

/// Whether `name` is a picture stored for the chat of `tag`
/// ([`chat_image_tag`]), by the exact names pictures are stored under. Never
/// a member's upload (`{id8}-{name}`), a visual's file or another chat's.
fn is_chat_image_file(name: &str, tag: &str) -> bool {
    fn of_chat<'a>(id: &'a str, kind: &str, tag: &str) -> Option<&'a str> {
        id.strip_prefix(kind)?.strip_prefix(tag)?.strip_prefix('-')
    }
    let Some(stem) = picture_stem(name) else {
        return false;
    };
    if !is_hex(tag, 16) {
        return false;
    }
    if let Some(id) = stem.strip_suffix("-generated") {
        return of_chat(id, "gen-", tag).is_some_and(|key| is_hex(key, 48));
    }
    let Some(id) = stem.strip_suffix("-image") else {
        return false;
    };
    of_chat(id, "tool-", tag).is_some_and(|bytes| is_hex(bytes, 48))
        || of_chat(id, "shown-", tag).is_some_and(is_safe)
        // Tool pictures stored before their ids fit in `MAX_STORED_ID`: 86
        // characters cut to their last 80, so without `tool-` and the tag's
        // first digit.
        || id
            .strip_prefix(&tag[1..])
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|bytes| is_hex(bytes, 64))
}

/// What [`Uploads::purge_chats_media`] removed for a chat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PurgedImages {
    pub files: usize,
    pub bytes: u64,
    /// Files (or the folder itself) that could not be looked at or removed,
    /// each said in the log.
    pub errors: usize,
}

/// Where this thread's errno is. Every Unix this builds for names it: with
/// no way to clear it, a folder read part way would pass for one read whole.
#[cfg(unix)]
fn errno_at() -> *mut libc::c_int {
    // SAFETY: always this thread's own errno.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::__errno_location()
    }
    // SAFETY: as above.
    #[cfg(any(target_vendor = "apple", target_os = "freebsd"))]
    unsafe {
        libc::__error()
    }
    // SAFETY: as above.
    #[cfg(any(target_os = "android", target_os = "netbsd", target_os = "openbsd"))]
    unsafe {
        libc::__errno()
    }
}

/// The names in a folder, read from its handle. An error part way is one:
/// names left out would be files left behind unsaid.
#[cfg(unix)]
fn names_in(dir: &std::os::fd::OwnedFd) -> std::io::Result<Vec<std::ffi::CString>> {
    use std::os::fd::{AsRawFd, IntoRawFd};
    struct Stream(*mut libc::DIR);
    impl Drop for Stream {
        fn drop(&mut self) {
            // SAFETY: an open stream, closed once.
            unsafe { libc::closedir(self.0) };
        }
    }
    // A handle of the stream's own, which `closedir` closes.
    let copy = dir.try_clone()?;
    // SAFETY: a folder's handle this owns, given up below once taken.
    let stream = unsafe { libc::fdopendir(copy.as_raw_fd()) };
    if stream.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let _ = copy.into_raw_fd();
    let stream = Stream(stream);
    let mut names = Vec::new();
    loop {
        // SAFETY: this thread's own errno.
        unsafe { *errno_at() = 0 };
        // SAFETY: an open stream, read by this alone.
        let entry = unsafe { libc::readdir(stream.0) };
        if entry.is_null() {
            let err = std::io::Error::last_os_error();
            return match err.raw_os_error() {
                Some(0) | None => Ok(names),
                Some(_) => Err(err),
            };
        }
        // SAFETY: an entry of the stream, its name NUL-terminated and copied
        // before the next read. The name is reached by address alone: an
        // entry is only as long as its name, so a reference to the whole
        // declared array could reach past what was read.
        let name = unsafe {
            std::ffi::CStr::from_ptr(std::ptr::addr_of!((*entry).d_name).cast::<libc::c_char>())
        };
        names.push(name.to_owned());
    }
}

fn raster_signature(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(("jpg", "image/jpeg"))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(("webp", "image/webp"))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(("gif", "image/gif"))
    } else {
        None
    }
}

fn same_generated_file(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if a.dev() != b.dev()
            || a.ino() != b.ino()
            || a.ctime() != b.ctime()
            || a.ctime_nsec() != b.ctime_nsec()
        {
            return false;
        }
    }
    a.is_file() && b.is_file() && a.len() == b.len() && a.modified().ok() == b.modified().ok()
}

/// Open a folder itself: one that is a link is refused, never followed.
#[cfg(unix)]
fn pin_directory(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
}

/// Walk canonical descendants relative to a pinned directory descriptor. A
/// concurrent directory/symlink replacement cannot redirect the source open.
/// `pinned`: the root, when it was opened before its path was resolved.
#[cfg(unix)]
fn open_generated_file(
    root: &Path,
    pinned: Option<std::fs::File>,
    relative: &Path,
) -> std::io::Result<(std::fs::File, Vec<std::fs::File>)> {
    use std::os::{
        fd::{AsRawFd, FromRawFd},
        unix::ffi::OsStrExt,
    };
    let mut file = match pinned {
        Some(pinned) => pinned,
        None => pin_directory(root)?,
    };
    let components: Vec<_> = relative.components().collect();
    for (i, component) in components.iter().enumerate() {
        let std::path::Component::Normal(name) = component else {
            return Err(std::io::Error::other("Invalid generated image path"));
        };
        let name = std::ffi::CString::new(name.as_bytes())?;
        let flags = libc::O_RDONLY
            | libc::O_CLOEXEC
            | libc::O_NOFOLLOW
            | libc::O_NONBLOCK
            | if i + 1 < components.len() {
                libc::O_DIRECTORY
            } else {
                0
            };
        // SAFETY: a live directory fd and a NUL-terminated component; ownership
        // of the returned fd transfers exactly once into File.
        let fd = unsafe { libc::openat(file.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        file = unsafe { std::fs::File::from_raw_fd(fd) };
    }
    Ok((file, Vec::new()))
}

#[cfg(not(any(unix, windows)))]
fn pin_directory(_: &Path) -> std::io::Result<std::fs::File> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(any(unix, windows)))]
fn open_generated_file(
    root: &Path,
    _: Option<std::fs::File>,
    relative: &Path,
) -> std::io::Result<(std::fs::File, Vec<std::fs::File>)> {
    Ok((std::fs::File::open(root.join(relative))?, Vec::new()))
}

#[cfg(windows)]
const FILE_SHARE_READ: u32 = 1;
#[cfg(windows)]
const FILE_SHARE_WRITE: u32 = 2;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// A directory held open, so that nothing removes, renames or replaces it
/// meanwhile: never a link or other reparse point. Writing is shared, as a
/// file renamed into it needs (a picture being stored, say); deleting is not.
#[cfg(windows)]
fn pin_directory(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x02000000;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(std::io::Error::other("a link, or no directory"));
    }
    Ok(file)
}

// Windows has no openat equivalent in std. Hold every traversed directory
// without delete sharing, reject reparse points, and deny write/delete sharing
// on the source until publication. This prevents path replacement and writes
// even when NTFS timestamps and file lengths would compare equal. `pinned`: the
// root, held since before its path was resolved, so that path is still its.
#[cfg(windows)]
fn open_generated_file(
    root: &Path,
    pinned: Option<std::fs::File>,
    relative: &Path,
) -> std::io::Result<(std::fs::File, Vec<std::fs::File>)> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let invalid = || std::io::Error::other("Invalid generated image path");
    let mut parents: Vec<_> = pinned.into_iter().collect();
    parents.push(pin_directory(root)?);
    let mut path = root.to_path_buf();
    let components: Vec<_> = relative.components().collect();
    if components.is_empty() {
        return Err(invalid());
    }
    for (index, component) in components.iter().enumerate() {
        let std::path::Component::Normal(name) = component else {
            return Err(invalid());
        };
        path.push(name);
        if index + 1 < components.len() {
            parents.push(pin_directory(&path)?);
        }
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(invalid());
    }
    Ok((file, parents))
}

impl Uploads {
    /// Store an agent's `show_visual` script and return its absolute path.
    /// It lives beside other attachments, so clients read it the same way.
    pub fn store_visual(&self, id: &str, script: &str) -> Result<String, EngineError> {
        use std::io::Write;
        std::fs::create_dir_all(self.dir())?;
        let path = self.dir().join(format!("{}-visual.luau", sanitize(id)));
        let mut temporary = tempfile::NamedTempFile::new_in(self.dir())?;
        temporary.write_all(script.as_bytes())?;
        temporary
            .persist(&path)
            .map_err(|err| EngineError::Other(err.to_string()))?;
        Ok(path.to_string_lossy().to_string())
    }

    /// Store the files a visual's script uses, beside it: each as
    /// `{id}-asset-{name}`, and `{id}-assets.json` listing their names
    /// (clients find it from the script's path).
    pub fn store_visual_assets(
        &self,
        id: &str,
        assets: &[(String, Vec<u8>)],
    ) -> Result<(), EngineError> {
        use std::io::Write;
        if assets.is_empty() {
            return Ok(());
        }
        std::fs::create_dir_all(self.dir())?;
        let id = sanitize(id);
        let write = |name: &str, bytes: &[u8]| -> Result<(), EngineError> {
            let mut temporary = tempfile::NamedTempFile::new_in(self.dir())?;
            temporary.write_all(bytes)?;
            temporary
                .persist(self.dir().join(name))
                .map_err(|err| EngineError::Other(err.to_string()))?;
            Ok(())
        };
        // All or nothing: a failure part way removes what was written.
        let mut written = Vec::with_capacity(assets.len() + 1);
        let stored = (|| {
            let mut names = Vec::with_capacity(assets.len());
            for (name, bytes) in assets {
                let name = sanitize(name);
                let file = format!("{id}-asset-{name}");
                write(&file, bytes)?;
                written.push(file);
                names.push(name);
            }
            let manifest =
                serde_json::to_vec(&names).map_err(|err| EngineError::Other(err.to_string()))?;
            write(&format!("{id}-assets.json"), &manifest)
        })();
        if stored.is_err() {
            for file in written {
                let _ = std::fs::remove_file(self.dir().join(file));
            }
        }
        stored
    }

    /// Remove a visual's script and its assets.
    pub fn remove_visual(&self, id: &str) {
        let id = sanitize(id);
        let _ = std::fs::remove_file(self.dir().join(format!("{id}-visual.luau")));
        let manifest = self.dir().join(format!("{id}-assets.json"));
        if let Some(names) = std::fs::read(&manifest)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
        {
            for name in names {
                let _ = std::fs::remove_file(
                    self.dir().join(format!("{id}-asset-{}", sanitize(&name))),
                );
            }
        }
        let _ = std::fs::remove_file(manifest);
    }

    /// Store an image an agent shows with `show_image` as `{id}-image.{ext}`
    /// (the file it came from may change or vanish). The bytes must be a PNG,
    /// JPEG, WebP, or GIF the desktop can preview; `name` is the file name
    /// shown with it.
    pub fn store_shown_image(
        &self,
        id: &str,
        name: &str,
        bytes: &[u8],
    ) -> Result<ImportedImage, EngineError> {
        use std::io::Write;
        use zeron_proto::{IMAGE_MAX_BYTES, IMAGE_MAX_SIDE};
        let (ext, mime) = raster_signature(bytes)
            .ok_or_else(|| EngineError::Other("not a PNG, JPEG, WebP, or GIF image".into()))?;
        if bytes.len() > IMAGE_MAX_BYTES {
            return Err(EngineError::Other(format!(
                "an image is at most {} MB",
                IMAGE_MAX_BYTES / (1024 * 1024)
            )));
        }
        // From the header alone: refused here, not "unavailable" in the chat.
        let (width, height) = image::ImageReader::with_format(
            std::io::Cursor::new(bytes),
            image::ImageFormat::from_extension(ext).expect("a sniffed raster format"),
        )
        .into_dimensions()
        .map_err(|e| EngineError::Other(format!("unreadable {ext} image: {e}")))?;
        if width.max(height) > IMAGE_MAX_SIDE {
            return Err(EngineError::Other(format!(
                "a {width}x{height} image; images show at most {IMAGE_MAX_SIDE} pixels on a \
                 side, so downscale it first"
            )));
        }
        std::fs::create_dir_all(self.dir())?;
        let destination = self.dir().join(format!("{}-image.{ext}", sanitize(id)));
        let mut temporary = tempfile::NamedTempFile::new_in(self.dir())?;
        temporary.write_all(bytes)?;
        temporary.as_file().sync_all()?;
        temporary
            .persist(&destination)
            .map_err(|e| EngineError::Io(e.error))?;
        Ok(ImportedImage {
            path: destination.to_string_lossy().into_owned(),
            name: sanitize(name),
            mime_type: mime.into(),
            size: bytes.len() as u64,
        })
    }

    /// Copy a Codex-owned raster into the active profile without exposing the
    /// original path to the journal, document, RPC readers, or relay.
    pub fn import_generated_image(
        &self,
        source: &Path,
        allowed_root: &Path,
        stable_key: &str,
    ) -> Result<ImportedImage, EngineError> {
        self.import_generated_image_after_copy(source, allowed_root, stable_key, || {})
    }

    /// [`Self::import_generated_image`], named by its chat too, so it goes
    /// with it ([`Self::purge_chat_images`]).
    pub fn import_chat_generated_image(
        &self,
        chat_id: &str,
        source: &Path,
        allowed_root: &Path,
        stable_key: &str,
    ) -> Result<ImportedImage, EngineError> {
        let stem = chat_generated_stem(chat_id, stable_key);
        self.import_image_as(source, allowed_root, None, &stem, || {})
    }

    /// As [`Self::import_chat_generated_image`], from the folder of a run's own
    /// home, which its agent may write: the folder itself must be one. A link its
    /// agent put there instead, before or while this looks, is refused.
    pub fn import_own_generated_image(
        &self,
        chat_id: &str,
        source: &Path,
        own_root: &Path,
        stable_key: &str,
    ) -> Result<ImportedImage, EngineError> {
        self.import_own_generated_image_after_open(chat_id, source, own_root, stable_key, || {})
    }

    fn import_own_generated_image_after_open(
        &self,
        chat_id: &str,
        source: &Path,
        own_root: &Path,
        stable_key: &str,
        after_open: impl FnOnce(),
    ) -> Result<ImportedImage, EngineError> {
        if !own_root.is_absolute() {
            return Err(EngineError::Other(
                "The run's folder of generated images has no full path".into(),
            ));
        }
        let pinned = pin_directory(own_root)?;
        after_open();
        let stem = chat_generated_stem(chat_id, stable_key);
        self.import_image_as(source, own_root, Some(pinned), &stem, || {})
    }

    fn import_generated_image_after_copy(
        &self,
        source: &Path,
        allowed_root: &Path,
        stable_key: &str,
        after_copy: impl FnOnce(),
    ) -> Result<ImportedImage, EngineError> {
        let stem = sha256_hex(stable_key.as_bytes());
        self.import_image_as(source, allowed_root, None, &stem, after_copy)
    }

    /// Copy the raster at `source` to `{stem}-generated.{ext}`. `pinned`: the
    /// folder, when it was opened before its path was resolved.
    fn import_image_as(
        &self,
        source: &Path,
        allowed_root: &Path,
        pinned: Option<std::fs::File>,
        stem: &str,
        after_copy: impl FnOnce(),
    ) -> Result<ImportedImage, EngineError> {
        use std::io::{Read, Write};
        let invalid = || EngineError::Other("Generated image source is invalid or changed".into());
        if !source.is_absolute() {
            return Err(invalid());
        }
        let root = allowed_root.canonicalize()?;
        let canonical = source.canonicalize()?;
        let relative = canonical.strip_prefix(&root).map_err(|_| invalid())?;
        if relative.as_os_str().is_empty() {
            return Err(invalid());
        }
        let (mut input, _pinned_directories) = open_generated_file(&root, pinned, relative)?;
        let before = input.metadata()?;
        if !before.is_file() || before.len() > MAX_GENERATED_IMAGE_BYTES {
            return Err(invalid());
        }
        let mut header = [0u8; 12];
        let count = input.read(&mut header)?;
        let (ext, mime) = raster_signature(&header[..count]).ok_or_else(invalid)?;
        std::fs::create_dir_all(self.dir())?;
        let uploads_root = self.dir().canonicalize()?;
        let name = format!("generated.{ext}");
        let destination = uploads_root.join(format!("{stem}-{name}"));
        let mut temporary = tempfile::NamedTempFile::new_in(&uploads_root)?;
        temporary.write_all(&header[..count])?;
        let copied = std::io::copy(
            &mut (&mut input).take(MAX_GENERATED_IMAGE_BYTES + 1 - count as u64),
            &mut temporary,
        )? + count as u64;
        after_copy();
        // Check both the open inode and the name: replacement, growth, and
        // same-size writes all invalidate this attempt before publication.
        if copied != before.len()
            || copied > MAX_GENERATED_IMAGE_BYTES
            || !same_generated_file(&before, &input.metadata()?)
            || source.canonicalize()? != canonical
            || !same_generated_file(&before, &std::fs::metadata(&canonical)?)
        {
            return Err(invalid());
        }
        temporary.flush()?;
        temporary.as_file().sync_all()?;
        temporary
            .persist(&destination)
            .map_err(|e| EngineError::Io(e.error))?;
        Ok(ImportedImage {
            path: destination.to_string_lossy().into_owned(),
            name,
            mime_type: mime.into(),
            size: copied,
        })
    }

    /// [`Self::purge_chats_images`] of one chat.
    pub fn purge_chat_images(&self, chat_id: &str) -> PurgedImages {
        self.purge_chats_images(&[chat_id])
            .remove(chat_id)
            .unwrap_or_default()
    }

    /// [`Self::purge_chats_media`] of what names its chat alone: files
    /// stored before their names had it are not found.
    pub fn purge_chats_images(
        &self,
        chat_ids: &[&str],
    ) -> std::collections::BTreeMap<String, PurgedImages> {
        let unnamed = zeron_doc::ChatMediaPaths::default();
        let chats: Vec<_> = chat_ids.iter().map(|chat| (*chat, &unnamed)).collect();
        self.purge_chats_media(&chats)
    }

    /// Remove every picture and visual stored for each of `chats`: the
    /// pictures its tools' results carried, those its agent showed and those
    /// it generated, and its visuals with their files. What went, by chat
    /// (an empty id is none). The folder is read once for them all; one that
    /// cannot be read is an error of each.
    ///
    /// Beside those named for the chat, those stored before names had it,
    /// as its messages name them
    /// ([`crate::doc_host::DocHost::chat_media_paths`]). Those paths are a
    /// doc's word, so each is only ever a name looked for among the
    /// folder's own ([`Self::untagged_name`]), and only in the forms such
    /// files had: no other chat's file that names it, nor a member's upload.
    ///
    /// Only files directly in [`Self::dir`]: never a read-only root or
    /// staging, and never through a link (a linked uploads folder is
    /// refused, and a link in it left alone). Again, it finds nothing and
    /// fails nothing.
    pub fn purge_chats_media(
        &self,
        chats: &[(&str, &zeron_doc::ChatMediaPaths)],
    ) -> std::collections::BTreeMap<String, PurgedImages> {
        // The folder's own real path, for generated pictures' paths have it;
        // a path a doc names is never resolved.
        let real_dir = std::fs::canonicalize(self.dir()).ok();
        let asked = chats;
        let mut chats: Vec<ChatImages> = Vec::new();
        for (chat, media) in asked.iter().filter(|(chat, _)| !chat.is_empty()) {
            let at = chats.iter().position(|known| known.chat == *chat);
            let at = at.unwrap_or_else(|| {
                chats.push(ChatImages {
                    chat,
                    tag: chat_image_tag(chat),
                    images: Default::default(),
                    visuals: Default::default(),
                    purged: PurgedImages::default(),
                });
                chats.len() - 1
            });
            let name = |path| self.untagged_name(path, real_dir.as_deref());
            let images = media.images.iter().filter_map(|path| name(path));
            chats[at].images.extend(images.filter(|name| is_untagged_image(name)));
            let scripts = media.visuals.iter().filter_map(|path| name(path));
            chats[at].visuals.extend(scripts.filter_map(untagged_visual_stem));
        }
        if !chats.is_empty()
            && let Err(err) = self.remove_images(&mut chats)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(chats = chats.len(), folder = %self.dir().display(), error = %err, "chats' pictures and visuals could not be looked for");
            for chat in &mut chats {
                chat.purged.errors += 1;
            }
        }
        chats
            .into_iter()
            .map(|chat| (chat.chat.to_owned(), chat.purged))
            .collect()
    }

    /// Of what a doc names (`media`), the paths of files stored here before
    /// their names had their chat: all that [`Self::purge_chats_media`] would
    /// look for by the doc's word, and so all that is lost with the doc.
    /// None for a chat of since. Told from the text alone.
    pub fn filter_untagged_media(&self, media: &zeron_doc::ChatMediaPaths) -> zeron_doc::ChatMediaPaths {
        if media.is_empty() {
            return Default::default();
        }
        let real_dir = std::fs::canonicalize(self.dir()).ok();
        let kept = |paths: &[String], untagged: fn(&str) -> bool| {
            let named = |path: &&String| self.untagged_name(path, real_dir.as_deref()).is_some_and(untagged);
            paths.iter().filter(named).cloned().collect()
        };
        zeron_doc::ChatMediaPaths {
            images: kept(&media.images, is_untagged_image),
            visuals: kept(&media.visuals, |name| untagged_visual_stem(name).is_some()),
        }
    }

    /// The file name in `path`, a doc's word for a file stored here: only
    /// when it is written as one directly in [`Self::dir`] (or its real
    /// path, `real_dir`), with no `..`. Told from the text alone: nothing is
    /// looked up on disk.
    fn untagged_name<'p>(&self, path: &'p str, real_dir: Option<&Path>) -> Option<&'p str> {
        if path.is_empty() || path.contains('\0') {
            return None;
        }
        let plain = Path::new(path);
        if plain
            .components()
            .any(|part| part == std::path::Component::ParentDir)
        {
            return None;
        }
        let parent = plain.parent()?;
        if parent != self.dir() && Some(parent) != real_dir {
            return None;
        }
        let name = plain.file_name()?.to_str()?;
        (!name.contains(['/', '\\']) && path.ends_with(name)).then_some(name)
    }

    /// [`Self::purge_chats_media`] through a handle on the folder itself:
    /// one put in its place meanwhile is never reached. An error is the
    /// folder's, before anything was removed.
    #[cfg(unix)]
    fn remove_images(&self, chats: &mut [ChatImages]) -> std::io::Result<()> {
        use std::os::{
            fd::{AsRawFd, OwnedFd},
            unix::fs::OpenOptionsExt,
        };
        let dir: OwnedFd = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(self.dir())?
            .into();
        for name in names_in(&dir)? {
            let Some(chat) = name.to_str().ok().and_then(|name| owner_of(chats, name)) else {
                continue;
            };
            // SAFETY: zeroed is a valid `stat`, written by `fstatat` below.
            let mut stat: libc::stat = unsafe { std::mem::zeroed() };
            // SAFETY: a live folder handle, a NUL-terminated name, and a
            // `stat` that outlives the call.
            let looked = unsafe {
                libc::fstatat(
                    dir.as_raw_fd(),
                    name.as_ptr(),
                    &mut stat,
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            };
            let removed = if looked != 0 {
                Err(std::io::Error::last_os_error())
            } else if stat.st_mode & libc::S_IFMT != libc::S_IFREG {
                Ok(None)
            // SAFETY: as above; `unlinkat` never follows a link.
            } else if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } != 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(Some(stat.st_size.max(0) as u64))
            };
            chat.note(&name.to_string_lossy(), removed);
        }
        Ok(())
    }

    /// As on Unix, by path: on Windows the folder is held in its place until
    /// the last of them is removed ([`pin_directory`]).
    #[cfg(not(unix))]
    fn remove_images(&self, chats: &mut [ChatImages]) -> std::io::Result<()> {
        #[cfg(windows)]
        let _pinned = pin_directory(self.dir())?;
        #[cfg(not(windows))]
        if !std::fs::symlink_metadata(self.dir())?.is_dir() {
            return Err(std::io::Error::other("a link, or no directory"));
        }
        let names = std::fs::read_dir(self.dir())?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<std::io::Result<Vec<_>>>()?;
        for name in names {
            let Some(name) = name.to_str() else { continue };
            let Some(chat) = owner_of(chats, name) else {
                continue;
            };
            let path = self.dir().join(name);
            let removed = match std::fs::symlink_metadata(&path) {
                Ok(meta) if !is_plain_file(&meta) => Ok(None),
                Ok(meta) => std::fs::remove_file(&path).map(|()| Some(meta.len())),
                Err(err) => Err(err),
            };
            chat.note(name, removed);
        }
        Ok(())
    }
}

/// A regular file, and no link or other reparse point.
#[cfg(not(unix))]
fn is_plain_file(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    meta.is_file()
}

/// A chat whose pictures and visuals are being purged.
struct ChatImages<'a> {
    chat: &'a str,
    tag: String,
    /// Its pictures whose names have no chat ([`is_untagged_image`]).
    images: std::collections::HashSet<&'a str>,
    /// The stems of its visuals whose names have none
    /// ([`untagged_visual_stem`]).
    visuals: std::collections::HashSet<&'a str>,
    purged: PurgedImages,
}

/// The one of `chats` whose picture or visual's file `name` is.
fn owner_of<'c, 'a>(chats: &'c mut [ChatImages<'a>], name: &str) -> Option<&'c mut ChatImages<'a>> {
    chats.iter_mut().find(|chat| {
        is_chat_media_file(name, &chat.tag)
            || chat.images.contains(name)
            || chat.visuals.iter().any(|stem| is_visual_file_of(name, stem))
    })
}

impl ChatImages<'_> {
    /// Count one file's removal: its bytes, none for what is no regular
    /// file (left), or why not. One already gone is neither.
    fn note(&mut self, name: &str, removed: std::io::Result<Option<u64>>) {
        match removed {
            Ok(Some(bytes)) => {
                self.purged.files += 1;
                self.purged.bytes += bytes;
            }
            Ok(None) => {
                tracing::warn!(chat = %self.chat, file = %name, "what is named as a chat's picture or visual is no regular file: left");
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                tracing::warn!(chat = %self.chat, file = %name, error = %err, "a chat's picture or visual could not be removed");
                self.purged.errors += 1;
            }
        }
    }
}

#[cfg(test)]
mod generated_image_tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfixture";

    #[test]
    fn generated_image_formats_are_sniffed_and_replays_are_idempotent() {
        let root = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        for (bytes, ext, mime) in [
            (PNG, "png", "image/png"),
            (b"\xff\xd8\xfffixture".as_slice(), "jpg", "image/jpeg"),
            (b"RIFFxxxxWEBPfixture".as_slice(), "webp", "image/webp"),
            (b"GIF89afixture".as_slice(), "gif", "image/gif"),
        ] {
            let source = root.path().join("wrong.extension");
            std::fs::write(&source, bytes).unwrap();
            let key = format!("chat\0{ext}:image");
            let image = uploads
                .import_generated_image(&source, root.path(), &key)
                .unwrap();
            let again = uploads
                .import_generated_image(&source, root.path(), &key)
                .unwrap();
            assert_eq!(image, again);
            assert_eq!(image.mime_type, mime);
            assert_eq!(image.name, format!("generated.{ext}"));
            assert_eq!(image.size, bytes.len() as u64);
            assert_eq!(std::fs::read(&image.path).unwrap(), bytes);
            assert!(source.exists());
            let reply = uploads.read_chunk(&image.path, 0, &[]).unwrap();
            assert_eq!(BASE64.decode(reply.data).unwrap(), bytes);
            assert_eq!(reply.mime_type, mime);
            assert!(reply.done);
        }
        assert_eq!(std::fs::read_dir(store.path()).unwrap().count(), 4);
    }

    #[test]
    fn generated_image_rejects_untrusted_sources_without_publishing_files() {
        let root = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let outside = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(outside.path(), PNG).unwrap();
        let uploads = Uploads::from_root(store.path());
        let unknown = root.path().join("bad.png");
        std::fs::write(&unknown, b"not a raster").unwrap();
        let big = root.path().join("big.png");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(MAX_GENERATED_IMAGE_BYTES + 1).unwrap();
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut paths = vec![
            PathBuf::from("relative.png"),
            outside.path().into(),
            root.path().into(),
            unknown,
            big,
        ];
        #[cfg(unix)]
        {
            let link = root.path().join("escape.png");
            std::os::unix::fs::symlink(outside.path(), &link).unwrap();
            paths.push(link);
        }
        for source in paths {
            assert!(
                uploads
                    .import_generated_image(&source, root.path(), "key")
                    .is_err(),
                "accepted {source:?}"
            );
        }
        assert_eq!(std::fs::read_dir(store.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn generated_image_changed_during_copy_leaves_no_partial_final_or_temp() {
        let root = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        let source = root.path().join("source.png");
        for replace in [false, true] {
            std::fs::write(&source, PNG).unwrap();
            let result =
                uploads.import_generated_image_after_copy(&source, root.path(), "key", || {
                    if replace {
                        let replacement = root.path().join("replacement.png");
                        std::fs::write(&replacement, PNG).unwrap();
                        std::fs::rename(replacement, &source).unwrap();
                    } else {
                        std::fs::write(&source, b"changed").unwrap();
                    }
                });
            assert!(result.is_err());
            assert_eq!(std::fs::read_dir(store.path()).unwrap().count(), 0);
        }
    }
    /// Another chat's picture is stored while a purge holds the folder: the
    /// rename into it goes through, and the folder still stays in its place.
    #[cfg(windows)]
    #[test]
    fn a_pinned_folder_takes_files_and_stays_in_place() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("uploads");
        std::fs::create_dir(&dir).unwrap();
        let uploads = Uploads::from_root(&dir);
        let pinned = pin_directory(&dir).unwrap();
        let stored = uploads.store_shown_image("an-id", "1.png", PNG).unwrap();
        assert_eq!(std::fs::read(&stored.path).unwrap(), PNG);
        assert!(std::fs::rename(&dir, root.path().join("moved")).is_err());
        std::fs::remove_file(&stored.path).unwrap();
        assert!(std::fs::remove_dir(&dir).is_err());
        drop(pinned);
        std::fs::rename(&dir, root.path().join("moved")).unwrap();
    }

    /// The folder of a run's own home is one its agent may swap for a link: what
    /// the link leads to is never taken, however late it is put there.
    #[cfg(unix)]
    #[test]
    fn a_runs_own_folder_swapped_for_a_link_is_not_followed() {
        let home = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        let (own, others) = (home.path().join("generated_images"), home.path().join("others"));
        for folder in [&own, &others] {
            std::fs::create_dir(folder).unwrap();
        }
        std::fs::write(others.join("p.png"), PNG).unwrap();
        let source = own.join("p.png");
        let swap = || {
            std::fs::rename(&own, home.path().join("moved")).unwrap();
            std::os::unix::fs::symlink(&others, &own).unwrap();
        };
        // While it is looked at, then with a picture of the same name in the first
        // one, then from the start.
        assert!(uploads.import_own_generated_image_after_open("chat", &source, &own, "key", swap).is_err());
        std::fs::remove_file(&own).unwrap();
        std::fs::rename(home.path().join("moved"), &own).unwrap();
        std::fs::write(&source, PNG).unwrap();
        assert!(uploads.import_own_generated_image_after_open("chat", &source, &own, "key", swap).is_err());
        assert!(uploads.import_own_generated_image("chat", &source, &own, "key").is_err());
        assert!(uploads.import_own_generated_image("chat", &source, Path::new("generated_images"), "key").is_err());
        assert_eq!(std::fs::read_dir(store.path()).unwrap().count(), 0);
        std::fs::remove_file(&own).unwrap();
        std::fs::rename(home.path().join("moved"), &own).unwrap();
        uploads.import_own_generated_image("chat", &source, &own, "key").unwrap();
        // Named by its chat, it goes with it and with no other.
        assert_eq!([uploads.purge_chat_images("other").files, uploads.purge_chat_images("chat").files], [0, 1]);
    }

    /// As above on Windows: a junction, which needs no right, is refused, and the
    /// folder cannot be swapped for one while it is looked at.
    #[cfg(windows)]
    #[test]
    fn a_runs_own_folder_swapped_for_a_junction_is_not_followed() {
        let home = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        let (own, others) = (home.path().join("generated_images"), home.path().join("others"));
        for folder in [&own, &others] {
            std::fs::create_dir(folder).unwrap();
            std::fs::write(folder.join("p.png"), PNG).unwrap();
        }
        let source = own.join("p.png");
        uploads
            .import_own_generated_image_after_open("chat", &source, &own, "key", || {
                assert!(std::fs::rename(&own, home.path().join("moved")).is_err());
            })
            .unwrap();
        let junction = home.path().join("junction");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&junction)
            .arg(&others)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        assert!(uploads.import_own_generated_image("chat", &junction.join("p.png"), &junction, "other").is_err());
        assert_eq!(std::fs::read_dir(store.path()).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn generated_image_copy_locks_source_and_parent_against_mutation() {
        let root = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let parent = root.path().join("nested");
        std::fs::create_dir(&parent).unwrap();
        let source = parent.join("source.png");
        let replacement = root.path().join("replacement.png");
        std::fs::write(&source, PNG).unwrap();
        std::fs::write(&replacement, PNG).unwrap();
        let uploads = Uploads::from_root(store.path());
        let result = uploads
            .import_generated_image_after_copy(&source, root.path(), "key", || {
                assert!(std::fs::write(&source, b"changed").is_err());
                assert!(std::fs::rename(&replacement, &source).is_err());
                assert!(std::fs::rename(&parent, root.path().join("moved")).is_err());
            })
            .unwrap();
        assert_eq!(std::fs::read(&result.path).unwrap(), PNG);
        assert_eq!(std::fs::read_dir(store.path()).unwrap().count(), 1);
        // All locks must be released after the operation.
        std::fs::write(&source, b"changed").unwrap();
        std::fs::rename(&parent, root.path().join("moved")).unwrap();
    }

    #[test]
    fn shown_image_is_sniffed_idempotent_and_readable_from_uploads() {
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        let png = BASE64
            .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==")
            .unwrap();
        let first = uploads.store_shown_image("same-id", "1.png", &png).unwrap();
        let again = uploads.store_shown_image("same-id", "1.png", &png).unwrap();
        assert_eq!(first, again);
        assert_eq!(first.mime_type, "image/png");
        assert!(first.path.ends_with("-image.png"));
        let chunk = uploads.read_chunk(&first.path, 0, &[]).unwrap();
        assert!(chunk.done);
        assert_eq!(BASE64.decode(chunk.data).unwrap(), png);
        assert!(
            uploads
                .store_shown_image("text", "x.bin", b"hello")
                .is_err()
        );
        assert!(
            uploads
                .store_shown_image("bad-png", "x.png", b"\x89PNG\r\n\x1a\nnot a png")
                .is_err()
        );
    }
}

#[cfg(test)]
mod chat_image_tests {
    use super::*;

    const EXTS: [&str; 4] = ["png", "jpg", "webp", "gif"];

    fn png() -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 2)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    /// The id tool pictures were stored under before it fit: 86 characters,
    /// cut to its last 80 as it was stored.
    fn old_tool_image_id(chat_id: &str, bytes: &[u8]) -> String {
        format!("tool-{}-{}", chat_image_tag(chat_id), sha256_hex(bytes))
    }

    fn names(dir: &Path) -> std::collections::BTreeSet<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    fn name_of(path: &str) -> &str {
        Path::new(path).file_name().unwrap().to_str().unwrap()
    }

    #[test]
    fn a_chats_image_ids_are_stored_whole() {
        let png = png();
        let uuid = "img:7f1f4ad2-3c3e-4a9e-9c39-0d8c5a0f7b11";
        let long = "x".repeat(300);
        let tool = tool_image_id("chat-a", &png);
        assert_eq!(tool.len(), 70);
        assert_ne!(tool, tool_image_id("chat-b", &png));
        let shown = shown_image_id("chat-a", uuid);
        assert_eq!(shown.len(), 59);
        assert!(shown.ends_with("-7f1f4ad2-3c3e-4a9e-9c39-0d8c5a0f7b11"));
        assert_eq!(shown_image_id("chat-a", &long).len(), MAX_STORED_ID);
        let tag = chat_image_tag("chat-a");
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        for id in [
            tool,
            shown,
            shown_image_id("chat-a", &long),
            shown_image_id("chat-a", "img:../../etc/pass wd"),
            shown_image_id("chat-a", "img:"),
            shown_image_id("chat-a", ""),
        ] {
            assert!(id.len() <= MAX_STORED_ID, "{id}");
            assert_eq!(sanitize(&id), id);
            let image = uploads.store_shown_image(&id, "1.png", &png).unwrap();
            assert_eq!(name_of(&image.path), format!("{id}-image.png"));
            assert!(is_chat_image_file(name_of(&image.path), &tag), "{id}");
        }
    }

    #[test]
    fn a_chats_generated_image_is_named_by_it_and_as_guarded() {
        let root = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        let source = root.path().join("made.png");
        std::fs::write(&source, png()).unwrap();
        let import = |source: &Path| {
            uploads.import_chat_generated_image("chat-a", source, root.path(), "chat-a\0i:image")
        };
        let image = import(&source).unwrap();
        assert_eq!(image, import(&source).unwrap());
        assert_eq!(image.name, "generated.png");
        assert_eq!(
            name_of(&image.path),
            format!(
                "gen-{}-{}-generated.png",
                chat_image_tag("chat-a"),
                &sha256_hex(b"chat-a\0i:image")[..48]
            )
        );
        let outside = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(outside.path(), png()).unwrap();
        assert!(import(outside.path()).is_err());
        assert!(import(Path::new("made.png")).is_err());
        #[cfg(unix)]
        {
            let link = root.path().join("link.png");
            std::os::unix::fs::symlink(outside.path(), &link).unwrap();
            assert!(import(&link).is_err());
        }
        assert_eq!(names(store.path()).len(), 1);
        assert_eq!(uploads.purge_chat_images("chat-a").files, 1);
    }

    #[test]
    fn only_a_chats_exact_picture_names_are_its_own() {
        let tag = chat_image_tag("chat-a");
        let (h48, h64) = ("a1".repeat(24), "a1".repeat(32));
        for ext in EXTS {
            for name in [
                format!("tool-{tag}-{h48}-image.{ext}"),
                format!("shown-{tag}-7f1f-4ad2_x.y-image.{ext}"),
                format!("gen-{tag}-{h48}-generated.{ext}"),
                format!("{}-{h64}-image.{ext}", &tag[1..]),
            ] {
                assert!(is_chat_image_file(&name, &tag), "{name}");
                assert!(!is_chat_image_file(&name, &chat_image_tag("chat-b")));
                assert!(!is_chat_image_file(&format!("x{name}"), &tag));
                assert!(!is_chat_image_file(&format!("{name}.bak"), &tag));
                assert!(!is_chat_image_file(&name.to_uppercase(), &tag));
            }
        }
        for name in [
            String::new(),
            "-image.png".into(),
            "2fbd2b3b-image.png".into(),
            format!("2fbd2b3b-tool-{tag}-{h48}-image.png"),
            "v_abc-visual.luau".into(),
            "v_abc-assets.json".into(),
            "v_abc-asset-a-image.png".into(),
            format!("tool-{tag}-{h64}-image.png"),
            format!("tool-{tag}-{}-image.png", &h48[1..]),
            format!("tool-{tag}-{}-image.png", h48.to_uppercase()),
            format!("tool-{tag}-{h48}-image.jpeg"),
            format!("tool-{tag}-{h48}-image.svg"),
            format!("tool-{tag}-{h48}-generated.png"),
            format!("tool-{tag}-{h48}"),
            format!("shown-{tag}--image.png"),
            format!("shown-{tag}-a b-image.png"),
            format!("shown-{tag}-a/b-image.png"),
            format!("gen-{tag}-{h48}-image.png"),
            format!("{h64}-generated.png"),
            format!("{tag}-{h64}-image.png"),
            format!("{}-{h48}-image.png", &tag[1..]),
        ] {
            assert!(!is_chat_image_file(&name, &tag), "{name}");
        }
        assert!(!is_chat_image_file("tool--image.png", ""));
    }

    #[test]
    fn a_chats_purge_takes_its_pictures_and_nothing_else() {
        let store = tempfile::tempdir().unwrap();
        let legacy = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root_with_fallback(store.path(), Some(legacy.path()));
        let made = tempfile::tempdir().unwrap();
        let source = made.path().join("made.png");
        let png = png();
        std::fs::write(&source, &png).unwrap();
        // The same bytes in both chats, stored every way they are.
        let (mut mine, mut theirs) = (Vec::new(), Vec::new());
        for (chat, paths) in [("chat-a", &mut mine), ("chat-b", &mut theirs)] {
            for id in [
                tool_image_id(chat, &png),
                shown_image_id(chat, "img:7f1f4ad2-3c3e-4a9e-9c39-0d8c5a0f7b11"),
                old_tool_image_id(chat, &png),
            ] {
                paths.push(uploads.store_shown_image(&id, "1.png", &png).unwrap().path);
            }
            paths.push(
                uploads
                    .import_chat_generated_image(chat, &source, made.path(), "key")
                    .unwrap()
                    .path,
            );
        }
        // The old id lost its start as it was stored: what the purge knows.
        assert_eq!(
            name_of(&mine[2]),
            format!(
                "{}-{}-image.png",
                &chat_image_tag("chat-a")[1..],
                sha256_hex(&png)
            )
        );
        let tag = chat_image_tag("chat-a");
        for ext in ["jpg", "webp", "gif"] {
            for name in [
                format!("{}-{}-image.{ext}", &tag[1..], sha256_hex(b"other")),
                format!("{}-image.{ext}", tool_image_id("chat-a", b"other")),
            ] {
                std::fs::write(store.path().join(name), &png).unwrap();
            }
        }
        let own = format!("{}-image.png", tool_image_id("chat-a", &png));
        uploads.store_visual("v_abc", "script").unwrap();
        uploads
            .store_visual_assets("v_abc", &[("a.png".into(), png.clone())])
            .unwrap();
        std::fs::create_dir(store.path().join("tmp")).unwrap();
        for kept in [
            store.path().join("2fbd2b3b-image.png"),
            store.path().join("notes.txt"),
            store.path().join("tmp").join(&own),
            legacy.path().join(&own),
        ] {
            std::fs::write(kept, &png).unwrap();
        }
        let before = names(store.path());

        assert_eq!(uploads.purge_chat_images(""), PurgedImages::default());
        assert_eq!(names(store.path()), before);

        let purged = uploads.purge_chat_images("chat-a");
        assert_eq!(
            purged,
            PurgedImages {
                files: 10,
                bytes: 10 * png.len() as u64,
                errors: 0
            }
        );
        for path in &mine {
            assert!(!Path::new(path).exists(), "{path}");
        }
        for path in &theirs {
            let chunk = uploads.read_chunk(path, 0, &[]).unwrap();
            assert_eq!(BASE64.decode(chunk.data).unwrap(), png);
        }
        let left = names(store.path());
        assert_eq!(before.len() - left.len(), 10);
        for kept in [
            "2fbd2b3b-image.png",
            "notes.txt",
            "v_abc-visual.luau",
            "v_abc-assets.json",
            "v_abc-asset-a.png",
        ] {
            assert!(left.contains(kept), "{kept}");
        }
        assert!(store.path().join("tmp").join(&own).exists());
        assert!(legacy.path().join(&own).exists());

        assert_eq!(uploads.purge_chat_images("chat-a"), PurgedImages::default());
        assert_eq!(names(store.path()), left);
    }

    /// Chats purged together each lose their own alone, and are told apart.
    #[test]
    fn chats_purged_together_are_counted_apart() {
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        for (chat, pictures) in [("chat-a", 2), ("chat-b", 1), ("chat-c", 1)] {
            for n in 0..pictures {
                let id = tool_image_id(chat, &[n]);
                std::fs::write(store.path().join(format!("{id}-image.png")), b"four").unwrap();
            }
        }
        let purged = uploads.purge_chats_images(&["chat-a", "chat-b", "", "chat-a", "chat-d"]);
        let of = |files: usize| PurgedImages {
            files,
            bytes: 4 * files as u64,
            errors: 0,
        };
        assert_eq!(
            purged.into_iter().collect::<Vec<_>>(),
            [
                ("chat-a".to_owned(), of(2)),
                ("chat-b".to_owned(), of(1)),
                ("chat-d".to_owned(), of(0))
            ]
        );
        assert_eq!(names(store.path()).len(), 1);
        assert_eq!(uploads.purge_chat_images("chat-c").files, 1);
    }

    fn media(images: &[String], visuals: &[String]) -> zeron_doc::ChatMediaPaths {
        zeron_doc::ChatMediaPaths {
            images: images.to_vec(),
            visuals: visuals.to_vec(),
        }
    }

    /// `name` in `dir`, holding one byte.
    fn put(dir: &Path, name: &str) -> String {
        std::fs::write(dir.join(name), b"x").unwrap();
        dir.join(name).to_str().unwrap().to_owned()
    }

    fn purged(files: usize) -> PurgedImages {
        PurgedImages {
            files,
            bytes: files as u64,
            errors: 0,
        }
    }

    const UUID: &str = "7f1f4ad2-3c3e-4a9e-9c39-0d8c5a0f7b11";

    #[test]
    fn a_chats_visual_ids_are_stored_whole() {
        let id = visual_id("chat-a", &format!("v:{UUID}"));
        assert_eq!(id, format!("vis-{}-{UUID}", chat_image_tag("chat-a")));
        assert_eq!(id.len(), 57);
        assert_ne!(id, visual_id("chat-b", &format!("v:{UUID}")));
        let tag = chat_image_tag("chat-a");
        let long = "x".repeat(300);
        assert_eq!(visual_id("chat-a", &long).len(), MAX_STORED_ID);
        for id in [
            id,
            visual_id("chat-a", &long),
            visual_id("chat-a", "v:../../etc/pass wd"),
            visual_id("chat-a", "v:"),
            visual_id("chat-a", ""),
        ] {
            assert!(id.len() <= MAX_STORED_ID, "{id}");
            assert_eq!(sanitize(&id), id);
            let store = tempfile::tempdir().unwrap();
            let uploads = Uploads::from_root(store.path());
            let assets = [("a b.glb".to_owned(), b"x".to_vec())];
            uploads.store_visual_assets(&id, &assets).unwrap();
            let script = uploads.store_visual(&id, "x").unwrap();
            // What a client finds the files by: the script's own stem.
            let stem = script.strip_suffix("-visual.luau").unwrap();
            assert!(Path::new(&format!("{stem}-assets.json")).exists());
            assert!(Path::new(&format!("{stem}-asset-a_b.glb")).exists());
            for name in names(store.path()) {
                assert!(is_chat_visual_file(&name, &tag), "{name}");
                assert!(!is_chat_visual_file(&name, &chat_image_tag("chat-b")));
                assert!(!is_chat_image_file(&name, &tag), "{name}");
            }
            uploads.remove_visual(&id);
            assert!(names(store.path()).is_empty());
        }
    }

    #[test]
    fn only_a_chats_exact_visual_names_are_its_own() {
        let tag = chat_image_tag("chat-a");
        for name in [
            String::new(),
            format!("vis-{tag}--visual.luau"),
            format!("vis-{tag}-visual.luau"),
            format!("vis-{tag}-a b-visual.luau"),
            format!("vis-{tag}-a/b-visual.luau"),
            format!("vis-{tag}-a-visual.luau.bak"),
            format!("vis-{tag}-a-visual.lua"),
            format!("vis-{tag}--assets.json"),
            format!("vis-{tag}-a-asset-"),
            format!("vis-{tag}--asset-b"),
            format!("vis-{tag}-a-asset-b c"),
            format!("xvis-{tag}-a-visual.luau"),
            format!("2fbd2b3b-vis-{tag}-a-visual.luau"),
            format!("vis-{}-a-visual.luau", chat_image_tag("chat-b")),
            "v_a-visual.luau".into(),
            "v_a-assets.json".into(),
            "v_a-asset-b".into(),
        ] {
            assert!(!is_chat_media_file(&name, &tag), "{name}");
        }
        assert!(!is_chat_media_file("vis--a-visual.luau", ""));
        assert!(is_chat_media_file(&format!("vis-{tag}-a-visual.luau"), &tag));
    }

    /// Visuals named for their chat go with it, with no word of its
    /// messages; another chat's stay.
    #[test]
    fn a_chats_purge_takes_its_visuals_with_their_files() {
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        for chat in ["chat-a", "chat-b"] {
            let id = visual_id(chat, &format!("v:{UUID}"));
            let assets = [("prism.glb".to_owned(), b"x".to_vec())];
            uploads.store_visual_assets(&id, &assets).unwrap();
            uploads.store_visual(&id, "x").unwrap();
        }
        assert_eq!(uploads.purge_chat_images("chat-a").files, 3);
        let left = names(store.path());
        assert_eq!(left.len(), 3);
        let theirs = format!("vis-{}-", chat_image_tag("chat-b"));
        assert!(left.iter().all(|name| name.starts_with(&theirs)), "{left:?}");
    }

    /// Files stored before their names had their chat go by the paths its
    /// messages name: a visual's with its script, listed or not. Those of
    /// chats purged with it are counted apart, and those no message of
    /// theirs names stay.
    #[test]
    fn files_named_before_their_chat_go_by_its_messages() {
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        let dir = store.path();
        let h64 = "a1".repeat(32);
        let mut shown = Vec::new();
        for ext in EXTS {
            shown.push(put(dir, &format!("img_{UUID}-image.{ext}")));
        }
        // A generated picture is named by the folder's real path.
        put(dir, &format!("{h64}-generated.png"));
        let real = dir.canonicalize().unwrap().join(format!("{h64}-generated.png"));
        shown.push(real.to_str().unwrap().to_owned());
        let script = put(dir, "v_mine-visual.luau");
        put(dir, "v_mine-assets.json"); // No list: its files go all the same.
        put(dir, "v_mine-asset-prism.glb");
        put(dir, "v_mine-asset-a-asset-b.png");
        let theirs = put(dir, "v_theirs-visual.luau");
        for kept in ["img_other-image.png", "v_mine2-visual.luau", "v_mine2-asset-prism.glb", "v_mine-asset-a b", "v_mine-notes.txt"] {
            put(dir, kept);
        }
        // Kept for once its doc is gone: these alone, as they are written.
        let mut named = media(&shown, std::slice::from_ref(&script));
        let tagged = visual_id("chat-a", &format!("v:{UUID}"));
        named.images.push(dir.join(format!("{}-image.png", shown_image_id("chat-a", "img:a"))).to_str().unwrap().into());
        named.visuals.push(dir.join(format!("{tagged}-visual.luau")).to_str().unwrap().into());
        assert_eq!(uploads.filter_untagged_media(&named), media(&shown, std::slice::from_ref(&script)));
        named = media(&named.images[shown.len()..], &named.visuals[1..]);
        assert!(!named.is_empty() && uploads.filter_untagged_media(&named).is_empty(), "nothing of a chat of since");
        let went = uploads.purge_chats_media(&[
            ("chat-a", &media(&shown, std::slice::from_ref(&script))),
            ("chat-b", &media(&[], &[theirs])),
            // Said again, its files are looked for together.
            ("chat-a", &media(&[], &[script])),
            ("", &media(&[dir.join("img_other-image.png").to_str().unwrap().to_owned()], &[])),
        ]);
        assert_eq!(
            went.into_iter().collect::<Vec<_>>(),
            [("chat-a".to_owned(), purged(9)), ("chat-b".to_owned(), purged(1))]
        );
        assert_eq!(
            names(dir).into_iter().collect::<Vec<_>>(),
            ["img_other-image.png", "v_mine-asset-a b", "v_mine-notes.txt", "v_mine2-asset-prism.glb", "v_mine2-visual.luau"]
        );
    }

    /// A path in a doc is anyone's word: only one written as a file directly
    /// in the folder, in the exact form such a file had and under its own
    /// kind, is taken.
    #[test]
    fn a_path_a_message_names_takes_no_other_file() {
        let root = tempfile::tempdir().unwrap();
        let (dir, legacy) = (root.path().join("uploads"), root.path().join("legacy"));
        for folder in [&dir, &legacy, &dir.join("tmp"), &dir.join("sub")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let uploads = Uploads::from_root_with_fallback(&dir, Some(&legacy));
        let (image, script) = ("img_a-image.png", "v_a-visual.luau");
        let (h48, h64) = ("a1".repeat(24), "a1".repeat(32));
        let other = chat_image_tag("chat-b");
        let mut raw = vec![
            String::new(),
            "\0".into(),
            image.into(),
            script.into(),
            format!("./{image}"),
            dir.to_str().unwrap().into(),
            "/".into(),
        ];
        // Beside the folder, under it, in the folder read alone, or staged.
        for folder in [root.path(), &legacy, &dir.join("tmp"), &dir.join("sub")] {
            for name in [image, script] {
                raw.push(put(folder, name));
            }
        }
        let at = |name: &str| format!("{}/{name}", dir.display());
        // Roundabout ways to a file that is there.
        for name in ["img_b-image.png", "v_b-visual.luau"] {
            put(&dir, name);
            raw.extend([
                at(&format!("sub/../{name}")),
                at(&format!("../uploads/{name}")),
                at(&format!("{name}/")),
                at(&format!("{name}/.")),
                at(&format!("{name}\0")),
                at(&format!("..\\{name}")),
            ]);
        }
        // Files of the folder in no form of these: an upload, one that names
        // its chat, near misses.
        for name in [
            "2fbd2b3b-image.png".to_owned(),
            "2fbd2b3b-img_a-image.png".into(),
            "notes.txt".into(),
            "img_-image.png".into(),
            "img_a b-image.png".into(),
            "img_a-image.svg".into(),
            "img_a-image.jpeg".into(),
            "img_a-generated.png".into(),
            format!("{h48}-generated.png"),
            format!("{}-generated.png", h64.to_uppercase()),
            format!("{h64}-image.png"),
            format!("tool-{other}-{h48}-image.png"),
            format!("shown-{other}-{UUID}-image.png"),
            format!("gen-{other}-{h48}-generated.png"),
            format!("{}-{h64}-image.png", &other[1..]),
            format!("vis-{other}-{UUID}-visual.luau"),
            "v_-visual.luau".into(),
            "v_a-assets.json".into(),
            "v_a-asset-b.png".into(),
            "v_a b-visual.luau".into(),
        ] {
            raw.push(put(&dir, &name));
        }
        // Each kind's own form, named as the other kind.
        let (as_visual, as_image) = (put(&dir, "img_c-image.png"), put(&dir, "v_c-visual.luau"));
        let everything = |folder: &Path| names(folder);
        let folders = [root.path().to_owned(), dir.clone(), legacy.clone(), dir.join("tmp"), dir.join("sub")];
        let before: Vec<_> = folders.iter().map(|folder| everything(folder)).collect();
        let (mut images, mut visuals) = (raw.clone(), raw);
        images.push(as_image);
        visuals.push(as_visual);
        let went = uploads.purge_chats_media(&[("chat-a", &media(&images, &visuals))]);
        assert_eq!(went["chat-a"], PurgedImages::default());
        assert!(uploads.filter_untagged_media(&media(&images, &visuals)).is_empty(), "nor is one kept");
        let after: Vec<_> = folders.iter().map(|folder| everything(folder)).collect();
        assert_eq!(after, before);
    }

    #[test]
    fn a_purge_with_no_uploads_folder_finds_nothing_and_a_file_there_is_an_error() {
        let store = tempfile::tempdir().unwrap();
        let dir = store.path().join("uploads");
        let uploads = Uploads::from_root(&dir);
        assert_eq!(uploads.purge_chat_images("chat-a"), PurgedImages::default());
        assert!(!dir.exists());
        std::fs::write(&dir, b"a file").unwrap();
        assert_eq!(uploads.purge_chat_images("chat-a").errors, 1);
        assert!(dir.exists());
    }

    /// A folder under a picture's name is no picture: left, and no error.
    #[test]
    fn a_purge_leaves_a_folder_named_as_a_picture() {
        let store = tempfile::tempdir().unwrap();
        let uploads = Uploads::from_root(store.path());
        let folder = store
            .path()
            .join(format!("{}-image.png", tool_image_id("chat-a", b"x")));
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(uploads.purge_chat_images("chat-a"), PurgedImages::default());
        assert!(folder.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn a_purge_never_goes_through_a_link() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let name = format!("{}-image.png", tool_image_id("chat-a", b"x"));
        let target = real.join(&name);
        std::fs::write(&target, b"kept").unwrap();

        // The uploads folder itself a link: refused.
        let linked = root.path().join("linked");
        symlink(&real, &linked).unwrap();
        let purged = Uploads::from_root(&linked).purge_chat_images("chat-a");
        assert_eq!((purged.files, purged.bytes, purged.errors), (0, 0, 1));
        assert_eq!(std::fs::read(&target).unwrap(), b"kept");
        // An error of each chat asked for, so that each is tried again.
        let each = Uploads::from_root(&linked).purge_chats_images(&["chat-a", "chat-b", ""]);
        assert_eq!(each.len(), 2);
        assert!(each.values().all(|purged| purged.errors == 1), "{each:?}");
        assert!(target.exists());

        // Nor by a path a message names, through the link or not.
        let old = put(&real, "img_a-image.png");
        let script = put(&real, "v_a-visual.luau");
        let through = |path: &str| linked.join(name_of(path)).to_str().unwrap().to_owned();
        let named = media(&[old.clone(), through(&old)], &[script.clone(), through(&script)]);
        let went = Uploads::from_root(&linked).purge_chats_media(&[("chat-a", &named)]);
        assert_eq!((went["chat-a"].files, went["chat-a"].errors), (0, 1));
        assert!(Path::new(&old).exists() && Path::new(&script).exists());

        // A link in it under a picture's name: neither it nor its target goes.
        let dir = root.path().join("uploads");
        std::fs::create_dir(&dir).unwrap();
        symlink(&target, dir.join(&name)).unwrap();
        let purged = Uploads::from_root(&dir).purge_chat_images("chat-a");
        assert_eq!(purged, PurgedImages::default());
        assert!(dir.join(&name).symlink_metadata().unwrap().is_symlink());
        assert_eq!(std::fs::read(&target).unwrap(), b"kept");
        // One a message names is no different, nor one beside its script.
        for (link, to) in [("img_a-image.png", &old), ("v_a-visual.luau", &script), ("v_a-asset-b", &old)] {
            symlink(to, dir.join(link)).unwrap();
        }
        let at = |name: &str| dir.join(name).to_str().unwrap().to_owned();
        let named = media(&[at("img_a-image.png")], &[at("v_a-visual.luau")]);
        let went = Uploads::from_root(&dir).purge_chats_media(&[("chat-a", &named)]);
        assert_eq!(went["chat-a"], PurgedImages::default());
        assert_eq!(names(&dir).len(), 4);
        assert!(Path::new(&old).exists() && Path::new(&script).exists());
    }
}
