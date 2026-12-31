//! Download links (`files.download_link`): one file, streamed to a program
//! with no Pill and no cookies (`curl -O`, a cloud simulator pulling an
//! `.ipa`, a CI job) through the hub's pill.link relay, at
//! `<origin>/d/<hub_id>/<token>/<filename>` (pill-link's "Downloads",
//! `docs/protocol.md`). The origin is `https://dl.pillusercontent.com` for
//! the hosted relay, else the relay's own, or the one the owner names
//! ([`downloads_origin`]).
//!
//! A link is a grant held in memory alone: never written to disk or the
//! record, never logged (neither its token nor its file's name). Its token
//! (256 random bits, base64url) is the whole capability; the URL's last
//! segment only names the file, and must be the granted one (a different
//! one is not found, and spends nothing). A grant runs out after its time
//! (`ttl`), once its downloads are spent (one by default: each `GET` that
//! starts spends one, claimed under the store's lock before a byte is read,
//! so two racing on a one-shot link get one file and one 404), or when the
//! store is cleared ([`FileDownloads::clear`]: a device's access revoked, a
//! demotion, the hub stopping), which also cuts off every download under
//! way.
//!
//! Nothing is held whole in memory: a kept file is read in
//! [`KEPT_CHUNK`]s, a file on a machine (or a thread's cloud sandbox) in
//! [`NODE_PIECE`]s through its [`PieceReader`] (which holds a thread's
//! read to its walls piece by piece), each handed to the relay's stream,
//! which waits for the relay's credit, as the caller reads. The next piece
//! is asked for while one is sent, so at most two are held for a download.
//!
//! A download cut off after its head went out is said on the hub's log
//! ([`Sending::cut_off`]): why, how far it got and how long it took, never
//! which link or file.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use pill_link_client::{CardReply, CardRequest, CardResponseHead};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::watch;

use crate::file_stream::{Asked, Disposition, PieceReader};

/// The largest file a link is made for: the relay's own cap on a download's
/// body (2 GiB).
pub const MAX_DOWNLOAD_SIZE: u64 = pill_link_protocol::download::MAX_DOWNLOAD_RESPONSE;
/// The most links held at once.
pub const MAX_GRANTS: usize = 256;
/// What a kept file is read in.
pub const KEPT_CHUNK: usize = 64 << 10;
/// What a file on a machine is read in: a node's largest piece.
pub const NODE_PIECE: u64 = 1 << 20;
/// How long after a piece got no answer mid-download it is asked for once
/// more.
const PIECE_RETRY_WAIT: Duration = Duration::from_millis(250);
/// The longest URL segment naming the file (pill-link's asset segment).
const SEGMENT_MOST: usize = 128;
/// The longest file name a link is given, in characters.
const FILENAME_CHARS_MOST: usize = 255;
const OPAQUE: &str = pill_link_protocol::download::OPAQUE_CONTENT_TYPE;

/// Where a link's bytes come from.
#[derive(Clone)]
pub enum DownloadSource {
    /// A file the hub keeps: its path, checked again inside `uploads`
    /// (`visual_render::kept_file`) when it is opened.
    Kept { uploads: PathBuf, path: PathBuf },
    /// A file on a machine or a cloud sandbox, read a piece at a time.
    Pieces(Arc<dyn PieceReader>),
}

/// What a link is made for.
pub struct DownloadSpec {
    pub source: DownloadSource,
    /// The file's size when the link is made; a kept file not that size
    /// when opened is not served.
    pub size: u64,
    /// The type it was kept with or its name says; sent only when safe
    /// ([`safe_content_type`]).
    pub media_type: String,
    /// The name it is saved as ([`checked_filename`]).
    pub filename: String,
    /// A strong tag for its content, when it is kept by it.
    pub etag: Option<String>,
    pub ttl: Duration,
    /// How many `GET`s it allows, 1 to 5.
    pub max_downloads: u32,
}

/// A link made: its token and the URL segment naming its file.
#[derive(Clone, Debug)]
pub struct Minted {
    pub token: String,
    pub url_filename: String,
    pub content_type: String,
}

/// What a link serves, fixed when it is made.
struct Served {
    source: DownloadSource,
    size: u64,
    content_type: String,
    disposition: String,
    url_filename: String,
    etag: Option<String>,
    max_downloads: u32,
}

impl Served {
    /// How many of its downloads may be under way at once: one for a
    /// one-shot link, else two at most, so no link takes the hub's card
    /// slots alone.
    fn concurrent_most(&self) -> u32 {
        if self.max_downloads <= 1 { 1 } else { self.max_downloads.min(2) }
    }

    /// Whether it takes a byte range: only a link of more than one download
    /// (a one-shot one is never split).
    fn ranges(&self) -> bool {
        self.max_downloads > 1
    }
}

struct Grant {
    served: Arc<Served>,
    made: Instant,
    expires: Instant,
    remaining: u32,
    active: u32,
}

impl Grant {
    fn idle(&self) -> bool {
        self.active == 0
    }
}

/// Why a link is not served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No such link, run out, spent, or another file's name: 404.
    NotFound,
    /// As many of its downloads are under way as it allows at once: 429.
    Busy,
}

/// The links the hub holds.
pub struct FileDownloads {
    grants: Mutex<HashMap<String, Grant>>,
    /// Counts each [`FileDownloads::clear`]: a download watches it from
    /// when its link was claimed (under the same lock), and stops once it
    /// changes.
    cleared: watch::Sender<u64>,
}

impl Default for FileDownloads {
    fn default() -> FileDownloads {
        FileDownloads { grants: Mutex::default(), cleared: watch::channel(0).0 }
    }
}

impl FileDownloads {
    pub fn new() -> Arc<FileDownloads> {
        Arc::new(FileDownloads::default())
    }

    fn held(&self) -> std::sync::MutexGuard<'_, HashMap<String, Grant>> {
        self.grants.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// How many links are held now.
    pub fn len(&self) -> usize {
        self.held().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many times the links were cleared so far: taken before a file is
    /// looked for, so a link made while access is revoked never outlives it
    /// ([`FileDownloads::mint_since`]).
    pub fn generation(&self) -> u64 {
        *self.cleared.borrow()
    }

    /// Makes a link, unless the links were cleared since now.
    pub fn mint(&self, spec: DownloadSpec) -> Result<Minted, String> {
        self.mint_since(spec, self.generation())
    }

    /// Makes a link, unless the links were cleared since `generation`.
    pub fn mint_since(&self, spec: DownloadSpec, generation: u64) -> Result<Minted, String> {
        self.mint_at(spec, generation, Instant::now())
    }

    fn mint_at(&self, spec: DownloadSpec, generation: u64, now: Instant) -> Result<Minted, String> {
        if spec.size > MAX_DOWNLOAD_SIZE {
            return Err(format!("the file is {} bytes: a download link is for files of at most {MAX_DOWNLOAD_SIZE} bytes (2 GiB)", spec.size));
        }
        if !(1..=pill_proto::reads::DOWNLOAD_LINK_USES_MOST).contains(&spec.max_downloads) {
            return Err(format!("`max_downloads` is 1 to {}", pill_proto::reads::DOWNLOAD_LINK_USES_MOST));
        }
        let filename = checked_filename(&spec.filename)?;
        let token = new_token()?;
        let url_filename = url_filename(&filename);
        let content_type = safe_content_type(&spec.media_type, &filename);
        let served = Served {
            source: spec.source,
            size: spec.size,
            disposition: crate::file_stream::disposition_header(Disposition::Attachment, &filename),
            content_type: content_type.clone(),
            url_filename: url_filename.clone(),
            etag: spec.etag.map(|etag| etag.chars().filter(|c| !c.is_control()).collect()),
            max_downloads: spec.max_downloads,
        };
        let mut held = self.held();
        if self.generation() != generation {
            return Err("access changed while the file was looked for: ask again".into());
        }
        // The run out and the spent go first, then the oldest idle one; a
        // link under way is never dropped to make room.
        held.retain(|_, grant| !grant.idle() || (grant.expires > now && grant.remaining > 0));
        while held.len() >= MAX_GRANTS {
            let Some(oldest) = held.iter().filter(|(_, grant)| grant.idle()).min_by_key(|(_, grant)| grant.made).map(|(token, _)| token.clone()) else {
                return Err(format!("{MAX_GRANTS} download links are being downloaded now: try again shortly"));
            };
            held.remove(&oldest);
        }
        held.insert(token.clone(), Grant { served: Arc::new(served), made: now, expires: now + spec.ttl, remaining: spec.max_downloads, active: 0 });
        Ok(Minted { token, url_filename, content_type })
    }

    /// Drops every link, and stops every download under way: one not yet
    /// begun is not found, one mid-body is cut off.
    pub fn clear(&self) {
        let mut held = self.held();
        held.clear();
        self.cleared.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// A live link, spending nothing (a `HEAD`, and a `GET`'s range judged
    /// before it spends one), with what says the links were cleared since.
    fn look(&self, token: &str, asked: Option<&str>, now: Instant) -> Result<(Arc<Served>, watch::Receiver<u64>), Refused> {
        let held = self.held();
        let grant = held.get(token).ok_or(Refused::NotFound)?;
        if grant.expires <= now || grant.remaining == 0 || !filename_matches(&grant.served.url_filename, asked) {
            return Err(Refused::NotFound);
        }
        Ok((grant.served.clone(), self.cleared.subscribe()))
    }

    /// Claims one download of a live link: under the lock, it is checked,
    /// one of its downloads spent and its count under way raised, before a
    /// byte is read. The guard gives the place back when the download ends
    /// (and the download too, should it end before its head went out).
    fn claim(self: &Arc<Self>, token: &str, asked: Option<&str>, now: Instant) -> Result<(Arc<Served>, Claim, watch::Receiver<u64>), Refused> {
        let mut held = self.held();
        let grant = held.get_mut(token).ok_or(Refused::NotFound)?;
        if grant.expires <= now || grant.remaining == 0 || !filename_matches(&grant.served.url_filename, asked) {
            return Err(Refused::NotFound);
        }
        if grant.active >= grant.served.concurrent_most() {
            return Err(Refused::Busy);
        }
        grant.remaining -= 1;
        grant.active += 1;
        let served = grant.served.clone();
        // Under the lock a clear takes too: a clear after this is seen.
        let cleared = self.cleared.subscribe();
        Ok((served, Claim { downloads: self.clone(), token: token.to_owned(), sent: false }, cleared))
    }
}

/// One download under way of a link ([`FileDownloads::claim`]).
struct Claim {
    downloads: Arc<FileDownloads>,
    token: String,
    /// Its head went out: the download is spent, whatever follows.
    sent: bool,
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut held = self.downloads.held();
        let Some(grant) = held.get_mut(&self.token) else { return };
        grant.active = grant.active.saturating_sub(1);
        // Ended before anything was said (its file gone, its machine
        // away): the download it took is given back.
        if !self.sent {
            grant.remaining = (grant.remaining + 1).min(grant.served.max_downloads);
        }
        if grant.remaining == 0 && grant.active == 0 {
            held.remove(&self.token);
        }
    }
}

/// A new token: 256 random bits, base64url with no padding (43 characters).
fn new_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|err| format!("no random bytes for a download link: {err}"))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// A file name a link may be given: one plain name (no folder, no control
/// character, never `.` or `..`), trimmed.
pub fn checked_filename(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a download's `filename` is one plain file name".into());
    }
    if name.chars().count() > FILENAME_CHARS_MOST {
        return Err(format!("a download's `filename` is at most {FILENAME_CHARS_MOST} characters"));
    }
    if name == "." || name == ".." || name.contains(['/', '\\']) || name.chars().any(char::is_control) {
        return Err("a download's `filename` is one plain file name, with no folder, `.` or `..`".into());
    }
    Ok(name.to_owned())
}

/// The URL segment naming `name`: each byte but `A-Z a-z 0-9 - . _ ~`
/// percent-encoded, at most 128 bytes (its extension kept when it is cut),
/// always one the relay takes (`pill_link_protocol::download::parse_download_path`).
pub fn url_filename(name: &str) -> String {
    let full = percent_encode(name);
    if full.len() <= SEGMENT_MOST && segment_ok(&full) {
        return full;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 16 => (stem, format!(".{}", percent_encode(ext))),
        _ => (name, String::new()),
    };
    let mut cut = String::new();
    for c in stem.chars() {
        let encoded = percent_encode(c.encode_utf8(&mut [0u8; 4]));
        if cut.len() + encoded.len() + ext.len() > SEGMENT_MOST {
            break;
        }
        cut.push_str(&encoded);
    }
    let segment = format!("{}{ext}", if cut.is_empty() { "file" } else { &cut });
    if segment.len() <= SEGMENT_MOST && segment_ok(&segment) { segment } else { "file".to_owned() }
}

/// `text` with everything but RFC 3986's unreserved characters
/// percent-encoded, as a part of an address holds it.
pub(crate) fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The bytes a percent-encoded segment names; `None` for one not written
/// right.
fn percent_decode(segment: &str) -> Option<Vec<u8>> {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

/// Whether the relay takes `segment` as a download's file name.
fn segment_ok(segment: &str) -> bool {
    let head = pill_link_protocol::card::CardRequestHead {
        method: "GET".into(),
        token: String::new(),
        path: pill_link_protocol::download::download_subpath(Some(segment)),
        query: String::new(),
        origin: String::new(),
        headers: Vec::new(),
    };
    head.download_filename() == Some(Some(segment))
}

/// Whether a request's file name (`/d/…/<token>/<asked>`) names the
/// granted one: none at all, the same segment, or one that decodes to the
/// same bytes (`%41` for `A`). Never used to find or name the file.
fn filename_matches(granted: &str, asked: Option<&str>) -> bool {
    match asked {
        None => true,
        Some(asked) if asked == granted => true,
        Some(asked) => matches!((percent_decode(asked), percent_decode(granted)), (Some(a), Some(b)) if a == b),
    }
}

/// The `Content-Type` a link sends: the type given, cleaned, when it is
/// one well-formed type that cannot run script (nor can the name's
/// extension), and one the relay passes on as it is; else
/// `application/octet-stream`.
pub fn safe_content_type(media_type: &str, filename: &str) -> String {
    let clean: String = media_type.chars().filter(|c| !c.is_control()).collect();
    let clean = clean.trim();
    let safe = !clean.is_empty()
        && !clean.contains(',')
        && crate::file_stream::well_formed(clean)
        && !crate::file_stream::is_active(clean)
        && !crate::file_stream::is_active(crate::file_stream::media_type_of(filename));
    if !safe {
        return OPAQUE.to_owned();
    }
    pill_link_protocol::download::download_content_type(Some(clean))
}

/// What `work` comes to, unless the links are cleared first: then none,
/// and `work` is dropped where it is.
async fn unless_cleared<F: Future>(cleared: &mut watch::Receiver<u64>, work: F) -> Option<F::Output> {
    tokio::select! {
        biased;
        // The sender is the store's own, which outlives every download.
        _ = cleared.changed() => None,
        done = work => Some(done),
    }
}

/// The head of a link's answer: its type and name as granted, its length,
/// whether it takes ranges, its tag, and the range sent.
fn file_head(served: &Served, status: u16, start: u64, len: u64) -> CardResponseHead {
    let mut headers = vec![
        ("content-type".to_owned(), served.content_type.clone()),
        ("content-length".to_owned(), len.to_string()),
        ("accept-ranges".to_owned(), if served.ranges() { "bytes" } else { "none" }.to_owned()),
        ("content-disposition".to_owned(), served.disposition.clone()),
    ];
    if status == 206 {
        headers.push(("content-range".to_owned(), format!("bytes {start}-{}/{}", start + len - 1, served.size)));
    }
    if let Some(etag) = &served.etag {
        headers.push(("etag".to_owned(), etag.clone()));
    }
    CardResponseHead { headers }
}

/// An answer with no file: plain, empty, with `extra` headers.
async fn plain(reply: CardReply, status: u16, extra: &[(&str, String)]) {
    let mut headers = vec![("content-type".to_owned(), "text/plain; charset=utf-8".to_owned()), ("content-length".to_owned(), "0".to_owned())];
    headers.extend(extra.iter().map(|(name, value)| ((*name).to_owned(), value.clone())));
    // Dropped unanswered (past its time), the reply ends the request as
    // failed.
    let _ = tokio::time::timeout(crate::relay::CARD_ANSWER_TIMEOUT, reply.respond(status, &CardResponseHead { headers }, b"")).await;
}

/// The first value of a request header (names come lower case).
fn header<'a>(head: &'a pill_link_protocol::card::CardRequestHead, name: &str) -> Option<&'a str> {
    head.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

/// The range a `GET` asks of a link that takes ranges: honoured only with
/// no `If-Range`, or one that is the file's own strong tag.
fn asked_range(head: &pill_link_protocol::card::CardRequestHead, served: &Served) -> Asked {
    if !served.ranges() {
        return Asked::Whole;
    }
    if let Some(validator) = header(head, "if-range") {
        let validator = validator.trim();
        let same = served.etag.as_deref().is_some_and(|etag| !etag.starts_with("W/") && etag == validator);
        if !same {
            return Asked::Whole;
        }
    }
    crate::file_stream::parse_range(header(head, "range"), served.size)
}

/// Answers one download request through the relay: a `HEAD` from the
/// link as it stands, spending nothing; a `GET` claims one download, then
/// streams the file (whole, or one range of a link that takes them). Up to
/// its head it has [`crate::relay::CARD_ANSWER_TIMEOUT`]; its body runs as
/// long as the relay lets it, until the file ends, its caller goes, or
/// the links are cleared.
pub async fn serve_download(downloads: Arc<FileDownloads>, request: CardRequest) {
    let CardRequest { head, reply, .. } = request;
    let Some(asked) = head.download_filename() else {
        return plain(reply, 404, &[]).await;
    };
    let asked = asked.map(str::to_owned);
    let head_only = head.method.eq_ignore_ascii_case("HEAD");
    if !head_only && !head.method.eq_ignore_ascii_case("GET") {
        // The relay answers any other method itself (405); and it passes on
        // only a download's own answer headers (`content-length`,
        // `content-range`, `accept-ranges`, `etag`, besides the type and
        // disposition it forces), so none is said here.
        return plain(reply, 405, &[]).await;
    }
    if !pill_link_protocol::card::is_card_token(&head.token) {
        return plain(reply, 404, &[]).await;
    }
    let deadline = tokio::time::Instant::now() + crate::relay::CARD_ANSWER_TIMEOUT;
    let Ok((served, _)) = downloads.look(&head.token, asked.as_deref(), Instant::now()) else {
        return plain(reply, 404, &[]).await;
    };
    if head_only {
        let mut reply = reply;
        if let Ok(Ok(())) = tokio::time::timeout_at(deadline, reply.head(200, &file_head(&served, 200, 0, served.size))).await {
            reply.finish();
        } else {
            reply.abort("the answer's head was not sent");
        }
        return;
    }
    // Judged before a download is spent: a range none of the file is in
    // spends none.
    let (status, start, len) = match asked_range(&head, &served) {
        Asked::Whole => (200, 0, served.size),
        Asked::Part { start, end } => (206, start, end - start + 1),
        Asked::Unsatisfiable => return plain(reply, 416, &[("content-range", format!("bytes */{}", served.size))]).await,
    };
    let (served, claim, cleared) = match downloads.claim(&head.token, asked.as_deref(), Instant::now()) {
        Ok(claimed) => claimed,
        // No `Retry-After`: the relay would drop it (only a download's own
        // answer headers pass).
        Err(Refused::Busy) => return plain(reply, 429, &[]).await,
        Err(Refused::NotFound) => return plain(reply, 404, &[]).await,
    };
    let source = served.source.clone();
    match source {
        DownloadSource::Kept { uploads, path } => stream_kept(served, claim, cleared, reply, uploads, path, (status, start, len), deadline).await,
        DownloadSource::Pieces(reader) => stream_pieces(served, claim, cleared, reply, reader, (status, start, len), deadline).await,
    }
}

/// Sends the head of a claimed download within its time, unless the links
/// are cleared first. `Err` once the reply was ended.
async fn send_head(reply: &mut CardReply, cleared: &mut watch::Receiver<u64>, head: CardResponseHead, status: u16, deadline: tokio::time::Instant) -> Result<(), &'static str> {
    if cleared.has_changed().unwrap_or(true) {
        return Err("access changed");
    }
    match unless_cleared(cleared, tokio::time::timeout_at(deadline, reply.head(status, &head))).await {
        Some(Ok(Ok(()))) => Ok(()),
        Some(Ok(Err(_))) => Err("the answer's head was not sent"),
        Some(Err(_)) => Err("timed out"),
        None => Err("access changed"),
    }
}

/// A download whose head went out: what the hub's log says of it should it
/// be cut off.
struct Sending {
    /// `kept` or `pieces` ([`DownloadSource`]).
    source: &'static str,
    /// The `content-length` its head said.
    declared: u64,
    /// What the relay's stream took of it: whole reads (a [`KEPT_CHUNK`] or
    /// a [`NODE_PIECE`]), so one cut off part way is not counted.
    sent: u64,
    /// When its head had gone out.
    since: Instant,
}

impl Sending {
    fn new(source: &'static str, declared: u64) -> Sending {
        Sending { source, declared, sent: 0, since: Instant::now() }
    }

    /// Cuts it off, and says so on the hub's log, as the hub's other lines
    /// are (it keeps no `tracing` subscriber). Only words of the hub's own
    /// and numbers can be in it: never the link's token or address, the
    /// file's name or path, or what a machine or the relay answered.
    fn cut_off(&self, reply: CardReply, reason: &'static str) {
        let Sending { source, declared, sent, since } = self;
        eprintln!("pill-hub: a download was cut off: reason={reason:?} source={source} bytes_sent={sent} declared_len={declared} elapsed_ms={}", since.elapsed().as_millis());
        reply.abort(reason);
    }
}

/// Why a piece that failed cuts its download off, in the hub's own words:
/// what the read said is matched against what the hub says itself, never
/// passed on (a machine's own words may name the file).
fn unread(why: &str) -> &'static str {
    use crate::files::{FILE_CHANGED, MACHINE_DID_NOT_ANSWER, MACHINE_WENT_AWAY};
    [FILE_CHANGED, MACHINE_DID_NOT_ANSWER, MACHINE_WENT_AWAY].into_iter().find(|said| *said == why).unwrap_or("read failed")
}

/// Whether a piece failed for want of an answer ([`stream_pieces`] asks for it
/// once more), not for something its machine or the hub said of the file.
fn unanswered(why: &str) -> bool {
    [crate::files::MACHINE_DID_NOT_ANSWER, crate::files::MACHINE_WENT_AWAY].contains(&why)
}

/// Why a download whose stream takes no more is cut off: the relay ended it
/// (its caller went, a limit), or gave no room for the next frame in time.
fn unsent(err: &pill_link_client::ClientError) -> &'static str {
    match err {
        pill_link_client::ClientError::Timeout(_) => "the relay gave no room in time",
        _ => "the download's stream ended",
    }
}

/// A kept file, opened as `attachment.file` opens it, its range streamed
/// in [`KEPT_CHUNK`]s.
#[allow(clippy::too_many_arguments)]
async fn stream_kept(served: Arc<Served>, mut claim: Claim, mut cleared: watch::Receiver<u64>, mut reply: CardReply, uploads: PathBuf, path: PathBuf, (status, start, len): (u16, u64, u64), deadline: tokio::time::Instant) {
    let opened = unless_cleared(&mut cleared, tokio::time::timeout_at(deadline, tokio::task::spawn_blocking(move || crate::visual_render::kept_file(&uploads, &path)))).await;
    // Kept by its content, so never changed: one gone or not the size it
    // was is not there now.
    let file = match opened {
        Some(Ok(Ok(Ok((file, size))))) if size == served.size => file,
        Some(Err(_)) => return reply.abort("timed out"),
        _ => return plain(reply, 404, &[]).await,
    };
    let mut file = tokio::fs::File::from_std(file);
    if start > 0 && file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return plain(reply, 404, &[]).await;
    }
    if let Err(why) = send_head(&mut reply, &mut cleared, file_head(&served, status, start, len), status, deadline).await {
        return reply.abort(why);
    }
    claim.sent = true;
    let mut sending = Sending::new("kept", len);
    let mut body = file.take(len);
    let mut buf = vec![0u8; KEPT_CHUNK];
    while sending.sent < len {
        let n = match unless_cleared(&mut cleared, body.read(&mut buf)).await {
            None => return sending.cut_off(reply, "access changed"),
            Some(Err(_)) => return sending.cut_off(reply, "read failed"),
            Some(Ok(0)) => return sending.cut_off(reply, crate::files::FILE_CHANGED),
            Some(Ok(n)) => n,
        };
        match unless_cleared(&mut cleared, reply.body(&buf[..n])).await {
            None => return sending.cut_off(reply, "access changed"),
            Some(Err(err)) => return sending.cut_off(reply, unsent(&err)),
            Some(Ok(())) => sending.sent += n as u64,
        }
    }
    drop(claim);
    reply.finish();
}

/// A file on a machine: its first piece read before anything is said (a
/// machine away is a 502, never a cut-off 200), then each piece sent while
/// the next is read, at most two in memory. One its machine gave no answer to
/// mid-download ([`unanswered`]) is asked for once more
/// ([`PIECE_RETRY_WAIT`]), while its caller is there and the links stand;
/// never one that failed any other way, nor one that came empty: the file is
/// gone, changed or not to be read.
async fn stream_pieces(served: Arc<Served>, mut claim: Claim, mut cleared: watch::Receiver<u64>, mut reply: CardReply, reader: Arc<dyn PieceReader>, (status, start, len): (u16, u64, u64), deadline: tokio::time::Instant) {
    let mut piece = if len == 0 {
        Vec::new()
    } else {
        match unless_cleared(&mut cleared, tokio::time::timeout_at(deadline, reader.piece(start, len.min(NODE_PIECE)))).await {
            None => return plain(reply, 404, &[]).await,
            Some(Ok(Ok(bytes))) if !bytes.is_empty() => bytes,
            Some(Err(_)) => return reply.abort("timed out"),
            Some(Ok(_)) => return plain(reply, 502, &[]).await,
        }
    };
    if let Err(why) = send_head(&mut reply, &mut cleared, file_head(&served, status, start, len), status, deadline).await {
        return reply.abort(why);
    }
    claim.sent = true;
    let mut sending = Sending::new("pieces", len);
    let end = start + len;
    let mut cursor = start;
    while cursor < end {
        let this = std::mem::take(&mut piece);
        let take = this.len().min(usize::try_from(end - cursor).unwrap_or(usize::MAX));
        cursor += take as u64;
        let ask = || reader.piece(cursor, (end - cursor).min(NODE_PIECE));
        // The stream's end ends both, the read of the next piece dropped
        // where it is; that read failing does not end this piece's sending.
        let (stream, sent) = (&mut reply, &mut sending.sent);
        let both = futures_util::future::try_join(
            async move {
                stream.body(&this[..take]).await?;
                *sent += take as u64;
                // Let go once sent, not once the next has come.
                drop(this);
                Ok::<(), pill_link_client::ClientError>(())
            },
            async { Ok(if cursor < end { Some(ask().await) } else { None }) },
        );
        let mut next = match unless_cleared(&mut cleared, both).await {
            None => return sending.cut_off(reply, "access changed"),
            Some(Err(err)) => return sending.cut_off(reply, unsent(&err)),
            Some(Ok(((), None))) => break,
            Some(Ok(((), Some(next)))) => next,
        };
        // A file that could not be read, or was seen to change, is not read
        // again: another may be in its place by then, at its size, the new
        // bytes after the old ones.
        if next.as_ref().is_err_and(|why| unanswered(why)) {
            let again = async {
                if !reply.is_closed() {
                    tokio::time::sleep(PIECE_RETRY_WAIT).await;
                }
                if reply.is_closed() { None } else { Some(ask().await) }
            };
            next = match unless_cleared(&mut cleared, again).await {
                None => return sending.cut_off(reply, "access changed"),
                Some(None) => return sending.cut_off(reply, "the download's stream ended"),
                Some(Some(next)) => next,
            };
        }
        // Cut off, never passed off as whole.
        piece = match next {
            Ok(bytes) if !bytes.is_empty() => bytes,
            Ok(_) => return sending.cut_off(reply, crate::files::FILE_CHANGED),
            Err(why) => return sending.cut_off(reply, unread(&why)),
        };
    }
    drop(claim);
    reply.finish();
}

/// Why a link is not made with the relay off, away or unable to serve it.
pub const RELAY_NEEDED: &str = "a download link goes through pill.link, which is off or not connected on this hub now: turn it on in Settings (Connection), or wait for it to connect, and ask again";
/// Why a link is not made through a relay that is connected but serves no
/// download links from this hub (a copy that does not run here, or one
/// still starting).
pub const DOWNLOADS_NOT_SERVED: &str = "pill.link is connected, but this hub serves no download links through it now: ask again shortly";

/// `files.download_link`: a link to a file, made for the caller as its own
/// read of it decides (a thread's walls, a kept file only one it may
/// send), through the hub's relay while it is connected. The caller is held
/// as `Held::Writes` before this (`board::read`).
pub(crate) async fn link(record: &crate::record::Record, with: &crate::registry::ReadWith<'_>, actor: &pill_proto::Actor, args: serde_json::Value) -> Result<serde_json::Value, String> {
    let way = with.way.ok_or("a download link is made on the hub")?;
    let relay = way.places.relay.get().cloned();
    link_through(record, with, way, relay.as_deref(), actor, args).await
}

/// [`link`], through `relay` (the hub's own, or none).
async fn link_through(record: &crate::record::Record, with: &crate::registry::ReadWith<'_>, way: &crate::way_in::WayIn, relay: Option<&crate::relay::Relay>, actor: &pill_proto::Actor, args: serde_json::Value) -> Result<serde_json::Value, String> {
    use pill_proto::Actor;
    // What was asked, checked before anything else is looked at.
    let asked: pill_proto::reads::DownloadLinkArgs = crate::tool_args::from_args(if args.is_null() { serde_json::json!({}) } else { args }).map_err(|err| format!("the arguments of `{}`: {err}", pill_proto::reads::DOWNLOAD_LINK_READ))?;
    let (ttl, uses) = (asked.ttl()?, asked.uses()?);
    let renamed = asked.filename.as_deref().map(checked_filename).transpose()?;
    match (asked.path.as_deref(), &asked.attachment) {
        (Some(_), Some(_)) | (None, None) => return Err("name either the file's `path` or a kept `attachment`".into()),
        (None, Some(_)) if asked.node.is_some() || asked.place.is_some() => return Err("a kept `attachment` is the hub's: name no `node` or `place` with it".into()),
        _ => {}
    }
    // Then the machine it names, where the caller reads on the hub's alone.
    let mut machines = with.machines(record, actor).await?;
    if asked.path.is_some() {
        machines = machines.owners(record, actor).await?;
    }
    if let (Some(_), Some(files)) = (&asked.path, way.files.get()) {
        files.names_one_of(record, actor, &machines, asked.node.as_deref(), asked.place.as_ref()).await?;
    }
    // Then the relay: connected, and serving this hub's links.
    let relay = relay.ok_or(RELAY_NEEDED)?;
    let status = relay.status();
    let (crate::relay::RelayState::Connected, Some(origin), Some(hub_id)) = (status.state, status.relay, status.hub_id) else {
        return Err(RELAY_NEEDED.into());
    };
    if !relay.serves_downloads() {
        return Err(DOWNLOADS_NOT_SERVED.into());
    }
    let downloads = way.downloads.clone();
    // Taken before the file is looked for: a clear meanwhile is seen.
    let generation = downloads.generation();
    let (source, size, media_type, name, etag) = match (asked.path.as_deref(), &asked.attachment) {
        (None, Some(attachment)) => kept_source(with, actor, attachment).await?,
        (Some(path), _) => {
            if !matches!(actor, Actor::Thread { .. } | Actor::Member { .. } | Actor::Hub) {
                return Err("a download link is made by the member or a thread".into());
            }
            let files = way.files.get().ok_or("this hub reads no files yet")?.clone();
            let (pieces, size) = files.agent_pieces(record, actor, &machines, path, asked.node.as_deref(), asked.place.as_ref()).await?;
            let name = pieces.name.clone();
            let media_type = crate::file_stream::media_type_of(&name).to_owned();
            (DownloadSource::Pieces(Arc::new(pieces)), size, media_type, name, None)
        }
        (None, None) => return Err("name either the file's `path` or a kept `attachment`".into()),
    };
    let filename = match renamed {
        Some(name) => name,
        None => checked_filename(&name).unwrap_or_else(|_| "download".to_owned()),
    };
    let minted = downloads.mint_since(DownloadSpec { source, size, media_type, filename: filename.clone(), etag, ttl: Duration::from_secs(u64::from(ttl)), max_downloads: uses }, generation)?;
    let origin = downloads_origin(&origin, configured_downloads_origin().as_deref());
    let path = format!("/d/{hub_id}/{}/{}", minted.token, minted.url_filename);
    if pill_link_protocol::download::parse_download_path(&path).is_none() {
        return Err("the link could not be made for this hub".into());
    }
    Ok(serde_json::json!({
        "url": format!("{origin}{path}"),
        "filename": filename,
        "size": size,
        "media_type": minted.content_type,
        "max_downloads": uses,
        "ttl_seconds": ttl,
        "expires_at": with.now + pill_proto::Millis::from(ttl) * 1_000,
    }))
}

/// The relay's origin as a browser fetches it: `https://` for a `wss://`
/// one, `http://` for `ws://`, no trailing `/`.
fn public_origin(origin: &str) -> String {
    let origin = origin.trim_end_matches('/');
    if let Some(rest) = origin.strip_prefix("wss://") {
        format!("https://{rest}")
    } else if let Some(rest) = origin.strip_prefix("ws://") {
        format!("http://{rest}")
    } else {
        origin.to_owned()
    }
}

/// The origin download links are on: `configured` when it is a good one
/// ([`checked_downloads_origin`]); else, for the hosted relay, its downloads
/// domain ([`pill_proto::places::DEFAULT_DOWNLOADS_ORIGIN`]); else the
/// relay's own.
fn downloads_origin(relay_origin: &str, configured: Option<&str>) -> String {
    if let Some(origin) = configured.and_then(checked_downloads_origin) {
        return origin;
    }
    let base = public_origin(relay_origin);
    if pill_link_protocol::parse_origin(&base).is_ok_and(|origin| origin == pill_proto::places::DEFAULT_RELAY) {
        return pill_proto::places::DEFAULT_DOWNLOADS_ORIGIN.to_owned();
    }
    base
}

/// The downloads origin the owner set (`PILL_LINK_DOWNLOADS_ORIGIN`), when
/// it is one a link may be on. One that is not is said, without its value
/// (it may hold a password), and left out.
fn configured_downloads_origin() -> Option<String> {
    let set = std::env::var("PILL_LINK_DOWNLOADS_ORIGIN").ok().filter(|set| !set.trim().is_empty())?;
    let origin = checked_downloads_origin(&set);
    if origin.is_none() {
        eprintln!("pill-hub: PILL_LINK_DOWNLOADS_ORIGIN is not an https:// origin (a host and nothing after it): left out of download links");
    }
    origin
}

/// `set` as a canonical origin a link may be on: `https://` and a host (and
/// a port), or `http://` on this machine alone, with no user, path, query or
/// fragment. None for anything else.
fn checked_downloads_origin(set: &str) -> Option<String> {
    let set = set.trim().trim_end_matches('/');
    let (scheme, _) = set.split_once("://")?;
    // The relay's rule takes `wss://` for `https://`; a link's address is
    // written as a browser takes it.
    if !["https", "http"].iter().any(|ok| scheme.eq_ignore_ascii_case(ok)) {
        return None;
    }
    let origin = pill_link_protocol::parse_origin(set).ok()?;
    let (scheme, authority) = origin.split_once("://")?;
    // The host without its port, which an IPv6 one's brackets hold apart.
    let host = match authority.rfind(']') {
        Some(end) => &authority[..=end],
        None => authority.split(':').next()?,
    };
    let real = match host.strip_prefix('[').and_then(|host| host.strip_suffix(']')) {
        Some(address) => address.parse::<std::net::Ipv6Addr>().is_ok(),
        None => host.split('.').all(|label| !label.is_empty()),
    };
    let allowed = scheme == "https" || matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    (real && allowed).then_some(origin)
}

/// A kept file's link: only one the caller may read, as `attachment.file`
/// decides it (a thread only one it may send; never one kept on another
/// machine).
async fn kept_source(with: &crate::registry::ReadWith<'_>, actor: &pill_proto::Actor, id: &pill_proto::AttachmentId) -> Result<(DownloadSource, u64, String, String, Option<String>), String> {
    use pill_proto::Actor;
    const NOT_KEPT: &str = "no file is kept under that id";
    let thread = match actor {
        Actor::Thread { thread } => Some(thread.clone()),
        Actor::Member { .. } | Actor::Hub => None,
        _ => return Err("a kept file is linked by the member or a thread".into()),
    };
    let stores = with.stores.or_else(|| with.way.and_then(|way| way.stores.get())).ok_or(NOT_KEPT)?;
    let uploads = stores.uploads.clone();
    crate::visual_render::shown_in(with, &uploads, id, thread.as_ref(), thread.is_some(), NOT_KEPT).await?;
    let meta = crate::attachments::recall(&uploads, id).ok_or(NOT_KEPT)?;
    if meta.runs_at.is_some() {
        return Err("that file is kept on another machine".into());
    }
    let path = PathBuf::from(&meta.path);
    let (at, file) = (uploads.clone(), path.clone());
    let (_, size) = tokio::task::spawn_blocking(move || crate::visual_render::kept_file(&at, &file)).await.map_err(|err| err.to_string())??;
    // Kept by its content: its hash is its tag.
    let etag = pill_proto::node_files::strong_etag_of(&meta.sha256);
    Ok((DownloadSource::Kept { uploads, path }, size, meta.mime, meta.name, etag))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::Pin;

    struct Nothing;

    impl PieceReader for Nothing {
        fn piece(&self, _offset: u64, _length: u64) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + '_>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    fn spec(name: &str, uses: u32) -> DownloadSpec {
        DownloadSpec { source: DownloadSource::Pieces(Arc::new(Nothing)), size: 10, media_type: "application/zip".into(), filename: name.into(), etag: None, ttl: Duration::from_secs(300), max_downloads: uses }
    }

    /// The log's reasons are the hub's own words: a machine's, which may
    /// name the file, are never among them.
    #[test]
    fn a_cut_off_downloads_reason_is_the_hubs_own_words() {
        use crate::files::{FILE_CHANGED, MACHINE_DID_NOT_ANSWER, MACHINE_WENT_AWAY};
        for said in [FILE_CHANGED, MACHINE_DID_NOT_ANSWER, MACHINE_WENT_AWAY] {
            assert_eq!(unread(said), said);
        }
        for said in ["", "/srv/private/a.zip: no such file", "the machine went away: /srv/private/a.zip"] {
            assert_eq!(unread(said), "read failed", "{said}");
        }
        assert_eq!(unsent(&pill_link_client::ClientError::Timeout("waiting for the relay to grant room")), "the relay gave no room in time");
        assert_eq!(unsent(&pill_link_client::ClientError::Closed { code: 4012, reason: "the stream ended".into() }), "the download's stream ended");
    }

    #[test]
    fn a_token_is_256_random_bits_in_base64url() {
        let (a, b) = (new_token().unwrap(), new_token().unwrap());
        assert_eq!(a.len(), 43);
        assert_ne!(a, b);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
        assert!(pill_link_protocol::card::is_card_token(&a));
    }

    #[test]
    fn a_url_filename_always_passes_the_relays_path_check() {
        let hub = pill_link_client::HubIdentity::from_secret_bytes(&[7; 32]).hub_id().to_string();
        let token = new_token().unwrap();
        let long = format!("{}.ipa", "x".repeat(300));
        let accents = format!("{}.zip", "é".repeat(80));
        for (name, wanted) in [
            ("app.zip", Some("app.zip")),
            ("Pill Build@2x.ipa", Some("Pill%20Build%402x.ipa")),
            ("100% done.tar.gz", Some("100%25%20done.tar.gz")),
            ("..hidden", Some("..hidden")),
            ("ünïcode.mp4", None),
            (long.as_str(), None),
            (accents.as_str(), None),
            ("a\"b';<c>.txt", None),
        ] {
            let segment = url_filename(name);
            assert!(segment.len() <= SEGMENT_MOST, "{name}: {segment}");
            assert!(segment_ok(&segment), "{name}: {segment}");
            if let Some(wanted) = wanted {
                assert_eq!(segment, wanted);
            }
            // As a whole link too.
            let path = format!("/d/{hub}/{token}/{segment}");
            assert!(pill_link_protocol::download::parse_download_path(&path).is_some(), "{path}");
        }
        assert!(url_filename(&long).ends_with(".ipa"), "the extension is kept");
        assert!(url_filename(&accents).ends_with(".zip"), "the extension is kept");
    }

    #[test]
    fn a_link_is_on_the_relays_https_origin() {
        assert_eq!(public_origin("https://pill.link/"), "https://pill.link");
        assert_eq!(public_origin("wss://relay.example"), "https://relay.example");
        assert_eq!(public_origin("ws://127.0.0.1:9"), "http://127.0.0.1:9");
    }

    #[test]
    fn the_hosted_relays_links_are_on_its_downloads_domain() {
        for hosted in ["https://pill.link", "wss://pill.link", "https://pill.link/", "wss://pill.link/", "https://pill.link:443", "wss://pill.link:443", "HTTPS://Pill.Link"] {
            assert_eq!(downloads_origin(hosted, None), "https://dl.pillusercontent.com", "{hosted}");
        }
    }

    #[test]
    fn a_relay_of_the_owners_own_keeps_its_links() {
        for (relay, wanted) in [
            ("https://relay.example", "https://relay.example"),
            ("wss://relay.example/", "https://relay.example"),
            ("https://relay.example:8443", "https://relay.example:8443"),
            ("ws://127.0.0.1:9", "http://127.0.0.1:9"),
            // Like the hosted relay's address, and not it.
            ("https://pill.link:8443", "https://pill.link:8443"),
            ("http://pill.link", "http://pill.link"),
            ("https://pill.link.example", "https://pill.link.example"),
            ("https://relay.pill.link", "https://relay.pill.link"),
        ] {
            assert_eq!(downloads_origin(relay, None), wanted, "{relay}");
        }
    }

    #[test]
    fn the_owners_downloads_origin_comes_first() {
        for (set, wanted) in [
            ("https://dl.example.com/", "https://dl.example.com"),
            ("  https://dl.example.com\n", "https://dl.example.com"),
            ("HTTPS://DL.Example.COM:443/", "https://dl.example.com"),
            ("https://dl.example.com:8443", "https://dl.example.com:8443"),
            ("https://[2001:DB8::1]:8443", "https://[2001:db8::1]:8443"),
            ("http://127.0.0.1:8080", "http://127.0.0.1:8080"),
            ("http://localhost:80", "http://localhost"),
            ("http://[::1]:8080/", "http://[::1]:8080"),
        ] {
            for relay in ["https://pill.link", "https://relay.example"] {
                assert_eq!(downloads_origin(relay, Some(set)), wanted, "{set:?} with {relay}");
            }
        }
    }

    #[test]
    fn a_bad_downloads_origin_is_left_out() {
        for set in [
            "",
            "  ",
            "/",
            "dl.example.com",
            "https://",
            "http://dl.example.com",
            "http://127.0.0.1.example.com",
            "http://localhost.example.com:8080",
            "http://127.0.0.1@dl.example.com",
            "https://u:p@dl.example.com",
            "https://u@dl.example.com",
            "https://dl.example.com/path",
            "https://dl.example.com/path/",
            "https://dl.example.com\\path",
            "https://dl.example.com?q=1",
            "https://dl.example.com/?",
            "https://dl.example.com#f",
            "https://dl.example.com:0",
            "https://dl.example.com:port",
            "https://dl.exa mple.com",
            "https://dl.example\n.com",
            "https://dl.example\u{7}.com",
            "https://dl..example.com",
            "https://...",
            "https://[:::]",
            "wss://dl.example.com",
            "ws://127.0.0.1:9",
            "ftp://dl.example.com",
            "javascript:alert(1)",
            "javascript://dl.example.com",
        ] {
            assert_eq!(downloads_origin("https://pill.link", Some(set)), "https://dl.pillusercontent.com", "{set:?}");
            assert_eq!(downloads_origin("wss://relay.example", Some(set)), "https://relay.example", "{set:?}");
        }
    }

    #[test]
    fn a_filename_is_one_plain_name() {
        for bad in ["", "  ", ".", "..", "a/b", "a\\b", "a\nb", "a\u{7}b"] {
            assert!(checked_filename(bad).is_err(), "{bad:?}");
        }
        assert!(checked_filename(&"x".repeat(256)).is_err());
        assert_eq!(checked_filename("  app.ipa ").unwrap(), "app.ipa");
    }

    #[test]
    fn only_the_granted_name_matches_encoded_or_not() {
        assert!(filename_matches("Pill%20Build.ipa", None));
        assert!(filename_matches("Pill%20Build.ipa", Some("Pill%20Build.ipa")));
        assert!(filename_matches("Pill%20Build.ipa", Some("Pill%20Buil%64.ipa")));
        assert!(filename_matches("app.zip", Some("%61pp.zip")));
        assert!(!filename_matches("app.zip", Some("other.zip")));
        assert!(!filename_matches("app.zip", Some("app.zip%")));
        assert!(!filename_matches("app.zip", Some("App.zip")));
    }

    #[test]
    fn an_active_or_malformed_type_goes_opaque() {
        for (media, name) in [("text/html", "a.bin"), ("image/svg+xml", "a.svg"), ("text/javascript", "a.js"), ("application/zip", "a.html"), ("application/zip", "a.svg"), ("text/plain, text/html", "a.txt"), ("nonsense", "a.bin"), ("", "a.bin"), ("application/xml", "a.xml")] {
            assert_eq!(safe_content_type(media, name), OPAQUE, "{media} {name}");
        }
        assert_eq!(safe_content_type("application/zip", "a.zip"), "application/zip");
        assert_eq!(safe_content_type("video/mp4", "clip.mp4"), "video/mp4");
        assert_eq!(safe_content_type("text/plain; charset=utf-8", "log.txt"), "text/plain; charset=utf-8");
    }

    #[test]
    fn a_link_over_2_gib_is_refused_when_made() {
        let downloads = FileDownloads::new();
        let mut big = spec("big.bin", 1);
        big.size = MAX_DOWNLOAD_SIZE + 1;
        assert!(downloads.mint(big).unwrap_err().contains("2 GiB"));
        let mut edge = spec("edge.bin", 1);
        edge.size = MAX_DOWNLOAD_SIZE;
        assert!(downloads.mint(edge).is_ok());
        assert!(downloads.mint(spec("x", 0)).is_err() && downloads.mint(spec("x", 6)).is_err());
        assert!(downloads.mint(spec("a/b", 1)).is_err());
    }

    #[test]
    fn a_one_shot_link_is_claimed_once_and_looked_at_for_free() {
        let downloads = FileDownloads::new();
        let minted = downloads.mint(spec("app.zip", 1)).unwrap();
        let now = Instant::now();
        // Looking spends nothing, as often as asked.
        for _ in 0..3 {
            assert!(downloads.look(&minted.token, Some("app.zip"), now).is_ok());
        }
        // Another file's name is not found, and spends nothing.
        assert_eq!(downloads.claim(&minted.token, Some("other.zip"), now).err(), Some(Refused::NotFound));
        let (served, mut claim, _) = downloads.claim(&minted.token, Some("app.zip"), now).ok().unwrap();
        assert_eq!(served.concurrent_most(), 1);
        // A second, racing: not found (spent), never a second file.
        assert_eq!(downloads.claim(&minted.token, None, now).err(), Some(Refused::NotFound));
        assert_eq!(downloads.look(&minted.token, None, now).err(), Some(Refused::NotFound));
        claim.sent = true;
        drop(claim);
        assert!(downloads.is_empty(), "spent and idle: let go");
    }

    #[test]
    fn a_download_that_ends_before_its_head_gives_its_place_back() {
        let downloads = FileDownloads::new();
        let minted = downloads.mint(spec("app.zip", 1)).unwrap();
        let now = Instant::now();
        let (_, claim, _) = downloads.claim(&minted.token, None, now).ok().unwrap();
        drop(claim);
        assert!(downloads.claim(&minted.token, None, now).is_ok(), "nothing went out: the download is given back");
    }

    #[test]
    fn many_downloads_go_at_most_two_at_once() {
        let downloads = FileDownloads::new();
        let minted = downloads.mint(spec("app.zip", 5)).unwrap();
        let now = Instant::now();
        let (_, mut a, _) = downloads.claim(&minted.token, None, now).ok().unwrap();
        let (_, mut b, _) = downloads.claim(&minted.token, None, now).ok().unwrap();
        assert_eq!(downloads.claim(&minted.token, None, now).err(), Some(Refused::Busy));
        a.sent = true;
        b.sent = true;
        drop(a);
        let (_, mut c, _) = downloads.claim(&minted.token, None, now).ok().unwrap();
        c.sent = true;
        drop((b, c));
        let (_, mut d, _) = downloads.claim(&minted.token, None, now).ok().unwrap();
        d.sent = true;
        drop(d);
        let (_, mut e, _) = downloads.claim(&minted.token, None, now).ok().unwrap();
        e.sent = true;
        drop(e);
        assert_eq!(downloads.claim(&minted.token, None, now).err(), Some(Refused::NotFound), "five spent");
        assert!(downloads.is_empty());
    }

    #[test]
    fn a_link_runs_out_with_its_time() {
        let downloads = FileDownloads::new();
        let start = Instant::now();
        let minted = downloads.mint_at(spec("app.zip", 1), downloads.generation(), start).unwrap();
        assert!(downloads.look(&minted.token, None, start + Duration::from_secs(299)).is_ok());
        assert_eq!(downloads.look(&minted.token, None, start + Duration::from_secs(300)).err(), Some(Refused::NotFound));
        assert_eq!(downloads.claim(&minted.token, None, start + Duration::from_secs(301)).err(), Some(Refused::NotFound));
    }

    #[tokio::test]
    async fn a_clear_drops_every_link_and_tells_those_under_way() {
        let downloads = FileDownloads::new();
        let minted = downloads.mint(spec("app.zip", 2)).unwrap();
        let generation = downloads.generation();
        let (_, _claim, mut cleared) = downloads.claim(&minted.token, None, Instant::now()).ok().unwrap();
        downloads.clear();
        assert!(downloads.is_empty());
        assert!(unless_cleared(&mut cleared, std::future::pending::<()>()).await.is_none(), "a download under way is stopped");
        // A link being made across the clear is never kept.
        assert!(downloads.mint_since(spec("late.zip", 1), generation).is_err());
        assert!(downloads.is_empty());
    }

    #[test]
    fn the_oldest_idle_link_makes_room_never_one_under_way() {
        let downloads = FileDownloads::new();
        let now = Instant::now();
        let first = downloads.mint_at(spec("first.zip", 1), 0, now).unwrap();
        let (_, busy, _) = downloads.claim(&first.token, None, now).ok().unwrap();
        let second = downloads.mint_at(spec("second.zip", 1), 0, now + Duration::from_millis(1)).unwrap();
        for i in 2..MAX_GRANTS {
            downloads.mint_at(spec("more.zip", 1), 0, now + Duration::from_millis(1 + i as u64)).unwrap();
        }
        assert_eq!(downloads.len(), MAX_GRANTS);
        downloads.mint_at(spec("one-more.zip", 1), 0, now + Duration::from_secs(1)).unwrap();
        assert_eq!(downloads.len(), MAX_GRANTS);
        assert!(downloads.held().contains_key(&first.token), "under way: kept");
        assert!(!downloads.held().contains_key(&second.token), "the oldest idle: let go");
        drop(busy);
        // Run out ones go first, before any live one.
        let later = now + Duration::from_secs(301);
        downloads.mint_at(spec("fresh.zip", 1), 0, later).unwrap();
        assert_eq!(downloads.len(), 1);
    }

    #[test]
    fn a_full_store_of_downloads_under_way_refuses_a_new_link() {
        let downloads = FileDownloads::new();
        let now = Instant::now();
        let mut claims = Vec::new();
        for _ in 0..MAX_GRANTS {
            let minted = downloads.mint_at(spec("a.zip", 1), 0, now).unwrap();
            claims.push(downloads.claim(&minted.token, None, now).ok().unwrap());
        }
        assert!(downloads.mint_at(spec("b.zip", 1), 0, now).unwrap_err().contains("try again shortly"));
    }

    #[test]
    fn a_ranged_link_honours_one_range_and_a_one_shot_link_none() {
        let mut head = pill_link_protocol::card::CardRequestHead { method: "GET".into(), token: String::new(), path: "/d".into(), query: String::new(), origin: String::new(), headers: vec![("range".into(), "bytes=2-4".into())] };
        let served = |uses: u32, etag: Option<&str>| Served { source: DownloadSource::Pieces(Arc::new(Nothing)), size: 10, content_type: OPAQUE.into(), disposition: String::new(), url_filename: "a".into(), etag: etag.map(str::to_owned), max_downloads: uses };
        assert_eq!(asked_range(&head, &served(1, None)), Asked::Whole);
        assert_eq!(asked_range(&head, &served(2, None)), Asked::Part { start: 2, end: 4 });
        head.headers.push(("if-range".into(), "\"sha256:ab\"".into()));
        assert_eq!(asked_range(&head, &served(2, None)), Asked::Whole, "no tag: the whole file");
        assert_eq!(asked_range(&head, &served(2, Some("\"sha256:ab\""))), Asked::Part { start: 2, end: 4 });
        head.headers = vec![("range".into(), "bytes=20-30".into())];
        assert_eq!(asked_range(&head, &served(2, None)), Asked::Unsatisfiable);
        head.headers = vec![("range".into(), "bytes=0-1,4-5".into())];
        assert_eq!(asked_range(&head, &served(2, None)), Asked::Whole, "never multipart");
        let ranged = served(2, Some("\"t\""));
        let partial = file_head(&ranged, 206, 2, 3);
        assert!(partial.headers.contains(&("content-range".into(), "bytes 2-4/10".into())));
        assert!(partial.headers.contains(&("accept-ranges".into(), "bytes".into())));
        assert!(partial.headers.contains(&("etag".into(), "\"t\"".into())));
        let whole = file_head(&served(1, None), 200, 0, 10);
        assert!(whole.headers.contains(&("accept-ranges".into(), "none".into())) && whole.headers.contains(&("content-length".into(), "10".into())));
    }
}

#[cfg(test)]
mod link_tests {
    //! `files.download_link` itself ([`link_through`]): its arguments
    //! checked first, then the relay (connected, and serving this hub's
    //! links), then the file as the caller's own read of it decides; the
    //! link it gives is one the relay takes, on its `https://` origin (the
    //! hosted relay's, on its downloads domain).
    use super::*;
    use pill_proto::{Actor, Command, Envelope, ProjectId, ThreadId};
    use serde_json::json;

    struct World {
        hub: crate::Hub,
        me: Actor,
        dir: PathBuf,
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl World {
        async fn start(name: &str) -> World {
            let dir = std::env::temp_dir().join(format!("pill-download-link-{name}-{}-{}", std::process::id(), crate::now_ms()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let config = crate::Config::at(&dir);
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            World { hub, me: Actor::Member { member: owner }, dir }
        }

        async fn made(&self, id: &str, command: serde_json::Value) -> String {
            let command: Command = serde_json::from_value(command).unwrap();
            match self.hub.record.apply(Envelope::new(id.to_owned(), self.me.clone(), command)).await.unwrap().output {
                pill_proto::Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            }
        }

        fn with(&self) -> crate::registry::ReadWith<'_> {
            crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: Some(&self.hub.way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid }
        }

        async fn link(&self, relay: Option<&crate::relay::Relay>, actor: &Actor, args: serde_json::Value) -> Result<serde_json::Value, String> {
            link_through(&self.hub.record, &self.with(), &self.hub.way, relay, actor, args).await
        }

        fn stores(&self) -> &crate::attachments::Stores {
            self.hub.way.stores.get().expect("the hub keeps files")
        }

        /// A file the member kept.
        fn kept(&self, bytes: &[u8], name: &str) -> pill_proto::AttachmentId {
            crate::attachments::keep_upload(self.stores(), bytes, Some(name), Some("application/zip"), crate::now_ms()).unwrap().id
        }
    }

    /// The hub's local key alone, once a device is paired, links no file of
    /// another machine's, whether the relay is there or not; a paired device
    /// may, and what the hub keeps itself is linked all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_local_key_links_no_file_of_another_machine() {
        use pill_proto::Shown;
        let w = World::start("local-key").await;
        let relay = relay();
        relay.connected_for_test("wss://relay.example");
        relay.set_downloads(w.hub.way.downloads.clone());
        // Through the hub's way in, which tells its key store of them.
        let node = |name: &'static str, n: u8| {
            let args = json!({ "name": name, "public_key": format!("sha256:{}", format!("{n:02x}").repeat(32)) });
            let w = &w;
            async move {
                match w.hub.way.send(w.me.clone(), None, "node.pair", args, Vec::new()).await.unwrap().output {
                    pill_proto::Output::Created { row } => row.id,
                    other => panic!("{other:?}"),
                }
            }
        };
        let own = node("this machine", 1).await;
        let studio = node("studio", 2).await;
        let link = |shown: Shown, relay: Option<Arc<crate::relay::Relay>>, args: serde_json::Value| {
            let w = &w;
            async move { link_through(&w.hub.record, &crate::registry::ReadWith { shown, ..w.with() }, &w.hub.way, relay.as_deref(), &w.me, args).await }
        };
        let there = |node: &str| json!({ "path": "/srv/a.zip", "node": node });
        let away = |got: Result<serde_json::Value, String>| got.unwrap_err();
        // None paired: the machine is only away.
        assert_eq!(away(link(Shown::LocalKey, Some(relay.clone()), there("studio")).await), "studio is away");
        let phone = w.made("phone", json!({ "name": "device.pair", "args": { "name": "A phone", "public_key": format!("sha256:{}", "5d".repeat(32)) } })).await;
        // The hub runs no node of its own: no machine at all.
        for node in ["studio", "this machine"] {
            assert_eq!(away(link(Shown::LocalKey, Some(relay.clone()), there(node)).await), pill_record::DEVICE_ONLY);
        }
        w.hub.record.hub("own-node", Command::HubLocalNode(pill_proto::command::HubLocalNode { node: own.parse().unwrap() })).await.unwrap();
        for relay in [None, Some(relay.clone())] {
            for node in ["studio", studio.as_str()] {
                assert_eq!(away(link(Shown::LocalKey, relay.clone(), there(node)).await), pill_record::DEVICE_ONLY, "{node}");
            }
        }
        assert_eq!(away(link(Shown::LocalKey, Some(relay.clone()), there(&own)).await), "this machine is away", "its own, let through");
        assert_eq!(away(link(Shown::Device(phone.parse().unwrap()), Some(relay.clone()), there("studio")).await), "studio is away", "a device's, let through");
        let kept = w.kept(b"bytes", "a.bin");
        assert!(link(Shown::LocalKey, Some(relay.clone()), json!({ "attachment": kept })).await.is_ok());
    }

    /// A relay of this hub's own key, not connected.
    fn relay() -> Arc<crate::relay::Relay> {
        let identity = Arc::new(pill_link_client::HubIdentity::from_secret_bytes(&[5; 32]));
        crate::relay::Relay::new(Some(identity), Arc::default(), Duration::from_secs(5), 4)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_link_needs_the_relay_connected_and_serving_this_hubs_links() {
        let w = World::start("relay").await;
        let id = w.kept(b"PK\x03\x04 a build", "app.zip");
        let asked = json!({ "attachment": id });
        assert_eq!(w.link(None, &w.me, asked.clone()).await.unwrap_err(), RELAY_NEEDED, "no relay");
        let relay = relay();
        assert_eq!(w.link(Some(&*relay), &w.me, asked.clone()).await.unwrap_err(), RELAY_NEEDED, "off");
        relay.connected_for_test("wss://relay.example");
        assert_eq!(w.link(Some(&*relay), &w.me, asked.clone()).await.unwrap_err(), DOWNLOADS_NOT_SERVED, "connected, serving none");
        assert!(w.hub.way.downloads.is_empty(), "no link made");
        relay.set_downloads(w.hub.way.downloads.clone());
        assert!(w.link(Some(&*relay), &w.me, asked).await.is_ok());
        assert_eq!(w.hub.way.downloads.len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_link_through_the_hosted_relay_is_on_its_downloads_domain() {
        let w = World::start("hosted").await;
        let id = w.kept(b"bytes", "a.bin");
        let relay = relay();
        relay.connected_for_test("https://pill.link");
        relay.set_downloads(w.hub.way.downloads.clone());
        let got = w.link(Some(&*relay), &w.me, json!({ "attachment": id })).await.unwrap();
        let url = got["url"].as_str().unwrap();
        let path = url.strip_prefix("https://dl.pillusercontent.com").unwrap_or_else(|| panic!("not on the downloads domain: {url}"));
        let parsed = pill_link_protocol::download::parse_download_path(path).unwrap_or_else(|| panic!("the relay refuses {path}"));
        assert_eq!(parsed.hub_id, relay.status().hub_id.unwrap());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn its_arguments_are_checked_before_anything_else() {
        let w = World::start("args").await;
        let id = w.kept(b"bytes", "a.bin");
        for (asked, said) in [
            (json!({ "path": "/srv/a.bin", "attachment": id }), "either the file's `path` or a kept `attachment`"),
            (json!({}), "either the file's `path` or a kept `attachment`"),
            (json!({ "attachment": id, "node": "studio" }), "name no `node` or `place`"),
            (json!({ "attachment": id, "place": "plc_01JD0000000000000000000006" }), "name no `node` or `place`"),
            (json!({ "attachment": id, "ttl_seconds": 10 }), "`ttl_seconds`"),
            (json!({ "attachment": id, "max_downloads": 9 }), "`max_downloads`"),
            (json!({ "attachment": id, "filename": "../a.bin" }), "one plain file name"),
            (json!({ "attachment": id, "token": "x" }), "the arguments of `files.download_link`"),
        ] {
            // No relay at all: what was asked is refused first.
            let why = w.link(None, &w.me, asked.clone()).await.unwrap_err();
            assert!(why.contains(said), "{asked}: {why}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_file_is_linked_only_where_the_caller_may_read_it() {
        let w = World::start("kept").await;
        let relay = relay();
        relay.connected_for_test("wss://relay.example");
        relay.set_downloads(w.hub.way.downloads.clone());
        let project: ProjectId = w.made("p", json!({ "name": "project.create", "args": { "name": "Builds" } })).await.parse().unwrap();
        let thread: ThreadId = w.made("t", json!({ "name": "thread.create", "args": { "project": project, "title": "Ship" } })).await.parse().unwrap();
        let worker = Actor::Thread { thread };
        let contents = b"PK\x03\x04 the build itself";
        let id = w.kept(contents, "Pill Build@2x.zip");

        // Never carried into the thread's project: not one it may send.
        let why = w.link(Some(&*relay), &worker, json!({ "attachment": id })).await.unwrap_err();
        assert_eq!(why, "no file is kept under that id");
        assert!(w.hub.way.downloads.is_empty());

        // Carried there: linked, on the relay's https origin.
        crate::attachments::carry(&w.stores().uploads, &id, &project);
        let got = w.link(Some(&*relay), &worker, json!({ "attachment": id, "ttl_seconds": 60, "max_downloads": 2 })).await.unwrap();
        let url = got["url"].as_str().unwrap();
        let path = url.strip_prefix("https://relay.example").unwrap_or_else(|| panic!("not on the https origin: {url}"));
        let parsed = pill_link_protocol::download::parse_download_path(path).unwrap_or_else(|| panic!("the relay refuses {path}"));
        assert_eq!(parsed.hub_id, relay.status().hub_id.unwrap());
        // Named as the hub kept it (its uploads clean a name as they keep
        // it), never as anything asked.
        let kept_name = crate::attachments::recall(&w.stores().uploads, &id).unwrap().name;
        assert_eq!(parsed.filename, Some(url_filename(&kept_name).as_str()));
        assert_eq!((got["filename"].as_str(), got["size"].as_u64()), (Some(kept_name.as_str()), Some(contents.len() as u64)));
        let media_type = got["media_type"].as_str().unwrap_or_default();
        assert!(!media_type.is_empty() && !crate::file_stream::is_active(media_type), "{media_type}");
        assert_eq!((got["max_downloads"].as_u64(), got["ttl_seconds"].as_u64()), (Some(2), Some(60)));
        assert_eq!(w.hub.way.downloads.len(), 1);

        // Kept on another machine: refused, to the member too.
        let elsewhere = w.kept(b"elsewhere", "far.bin");
        let uploads = &w.stores().uploads;
        let mut meta = crate::attachments::recall(uploads, &elsewhere).unwrap();
        meta.runs_at = Some(pill_proto::RunsAt::Node(pill_proto::IdGen::new().id(4)));
        crate::attachments::remember(uploads, &meta).unwrap();
        let why = w.link(Some(&*relay), &w.me, json!({ "attachment": elsewhere })).await.unwrap_err();
        assert_eq!(why, "that file is kept on another machine");
        assert_eq!(w.hub.way.downloads.len(), 1);
    }
}
