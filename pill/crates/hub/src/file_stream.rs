//! A file's raw bytes over plain HTTP, for a screen that reaches the hub
//! directly (on this machine or the tailnet): `GET`, `HEAD`
//! and `OPTIONS /files/stream/<ticket>` on the clients' address, with one
//! byte `Range` (`206 Partial Content`), so a `<video>` or `<audio>` seeks
//! at once, a download is saved by the browser with no copy in the page's
//! memory, and a large PDF or picture loads without base64 over the feed.
//!
//! A screen asks for a ticket first, over its line, with the app's own read
//! `files.stream_ticket` (`pill_proto::reads::APP_ONLY_READS`): never a
//! thread's tool, and refused to anyone but the member. The ticket is the
//! only thing the address takes, so no device token is ever put in a URL:
//!
//! - It is 256 random bits, in hex, and names one file. Everything about
//!   who may read it is settled when it is made, with the same checks as
//!   the reads of the same file over the line: a kept file as
//!   `attachment.file` checks it (a thread named only sees what that
//!   thread may send, an unknown thread sees nothing, and every refusal is
//!   the same words so none says another conversation's file exists; a
//!   file kept on another machine is refused); a file on a node as the
//!   member's own read of it (`Files::read`), its first byte read to know
//!   it is there, how big it is, and which machine answered.
//! - It lasts [`TTL`] from its last use, never past [`HARD_CAP`] from when
//!   it was made, and at most [`MOST`] are held (the expired dropped first,
//!   then the oldest). Bytes made in memory (an inline patch replayed) are
//!   held for at most [`BYTES_HELD_MOST`] across every ticket, one copy per
//!   deliverable's revision shared by its tickets, the oldest let go first.
//! - It is never written to a log.
//! - Every one goes when a device's access is revoked, and when the hub or
//!   its clients' address stops ([`FileStream::clear`]): a file being read
//!   with one then stops at once, mid-answer or not.
//!
//! Only a peer on this machine (a screen here, or a TLS proxy here such as
//! `tailscale serve`) or on the tailnet (WireGuard, so encrypted on the way)
//! is answered ([`allowed_peer`]), the tailnet told by the interface the
//! connection came in on, not by the peer's address alone
//! ([`peer_taken_on`]). On the local network a screen talks to
//! the hub only end to end encrypted (`/e2e`), so a ticket and a file's
//! bytes are never sent there in the clear: any other peer is told the
//! path is not found, with nothing looked up and no CORS.
//!
//! A file kept by its content (a kept attachment) carries a strong `ETag`
//! (`"sha256:<hex>"`), and the conditional headers are honoured against it
//! (RFC 9110 §13): `If-Match` that does not match is `412 Precondition
//! Failed`, `If-None-Match` that does is `304 Not Modified` with no body, and
//! a `Range` under an `If-Range` that is not the file's own tag is answered
//! whole (`200`), never a piece of another revision for a player to stitch
//! into the one it has. A file on a node can change under its ticket, so it
//! names no tag: an `If-Range` there always gets the whole file.
//!
//! Every answer is `private, no-store`, `nosniff`, `no-referrer`, readable
//! from any origin (a screen loaded from app.pill.link reads the hub's
//! address; no credentials are allowed, and none are needed), and under
//! `default-src 'none'; sandbox`, so a file opened in a tab of its own runs
//! nothing. A file whose type can run script (HTML, XHTML, SVG, XML,
//! JavaScript), by the type it was kept with or by its name's extension, or
//! whose type is not plainly one well-formed `type/subtype` (malformed, or a
//! `,`-separated list Fetch would split), is always sent as an `attachment`
//! of type `application/octet-stream`: saved,
//! never shown, and never run by a `<script src>`, a stylesheet or a frame on
//! the hub's own origin (`nosniff` keeps a browser from guessing otherwise).
//! The ticket still says the type it was kept with, for the app to choose how
//! to show the bytes it reads.
//! The one exception to `no-store` is a grant marked immutable, with a
//! content-addressed tag (a derived asset or a revision, kept by its hash):
//! `private, max-age=3600, immutable`, every other header the same.
//!
//! Nothing is held whole: a kept file is copied from its place in 64 KiB
//! pieces, a node's in pieces of at most 1 MiB, each written as it comes.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::IpAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pill_proto::client::Wanted;
use pill_proto::deliverable::{Deliverable, DeliverableRevision, DeliverableSource, RevisionContentRef};
use pill_proto::{Actor, AttachmentId, DeliverableId, DeliverableRevisionId, NodeId, PlaceId, ProjectId, ThreadId};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::watch;

use crate::derived_assets::OPAQUE;
use crate::front::Head;
use crate::record::Record;
use crate::registry::Machines;

/// The app's read that makes a ticket.
pub const TICKET_READ: &str = "files.stream_ticket";
/// The app's read that makes an upload ticket: a file sent up whole by
/// plain HTTP, never as base64 over the line.
pub const UPLOAD_TICKET_READ: &str = "files.upload_ticket";
/// Where a file is sent up with an upload ticket, the ticket after it.
pub const UPLOAD_PREFIX: &str = "/files/upload/";
/// The largest file sent up with one ticket.
pub const UPLOAD_MOST: u64 = 64 << 30;
/// How long an upload ticket lasts unused; it is spent by its first use.
pub const UPLOAD_TTL: Duration = Duration::from_secs(120);
/// How long an upload may send nothing before it is given up.
const UPLOAD_IDLE: Duration = Duration::from_secs(30);
/// How much of an upload's body is read at once.
const UPLOAD_CHUNK: usize = 256 << 10;
/// Where a ticket's file is read, the ticket after it.
pub const PATH_PREFIX: &str = "/files/stream/";
/// How long a ticket lasts from its last use.
pub const TTL: Duration = Duration::from_secs(120);
/// How long a ticket lasts at most, however much it is used.
pub const HARD_CAP: Duration = Duration::from_secs(15 * 60);
/// The most tickets held at once.
pub const MOST: usize = 512;
/// The most bytes made in memory ([`Source::Bytes`]) held by every ticket
/// together, each copy counted once however many tickets share it.
pub const BYTES_HELD_MOST: u64 = 128 << 20;
/// How much of a kept file is copied at once.
const KEPT_CHUNK: usize = 64 << 10;
/// The most of a node's file asked for at once: the most a node gives.
const NODE_PIECE: u64 = 1 << 20;
/// The words of every refusal of a kept file: nothing says another
/// conversation's file exists. As `attachment.file`'s.
const NOT_KEPT: &str = "no file is kept under that id";
/// What every answer of the address says, beside its own.
const ANY_ORIGIN: (&str, &str) = ("access-control-allow-origin", "*");
const EXPOSED: (&str, &str) = ("access-control-expose-headers", "Content-Length, Content-Range, Accept-Ranges, Content-Disposition, Content-Type, ETag");
/// The request headers a screen may send from another origin: a byte range
/// and the conditional headers that pin it to one revision.
const ALLOWED_HEADERS: &str = "Range, If-Range, If-None-Match, If-Match";
/// How long a screen may keep a grant marked immutable (content-addressed).
const IMMUTABLE_CACHE: &str = "private, max-age=3600, immutable";
const NO_STORE: &str = "private, no-store";
/// A file's own policy: it fetches nothing, runs nothing, and is framed by
/// the hub's own pages alone (as every answer of the hub's, `front`).
const FILE_CSP: &str = "default-src 'none'; sandbox; frame-ancestors 'self'";
/// What every answer of the address says of itself, whoever asked.
const EVERY: [(&str, &str); 3] = [("cache-control", "private, no-store"), ("referrer-policy", "no-referrer"), ("content-security-policy", FILE_CSP)];

/// Whether a peer (one [`peer_taken_on`] gives) may be answered at all: this
/// machine (loopback, an IPv4-mapped one too) or the tailnet (Tailscale's `100.64.0.0/10` and
/// `fd7a:115c:a1e0::/48`, over WireGuard). Never the plain local network,
/// where a screen talks to the hub end to end encrypted alone, nor
/// anywhere else.
pub fn allowed_peer(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback() || crate::tailnet::in_its_ranges(ip)
}

/// The peer of a connection taken in on `local`, as [`allowed_peer`] is to
/// weigh it: none for one with an address of the tailnet's that did not come
/// in over it ([`crate::tailnet`]). A carrier's network gives its customers the
/// same addresses, in the clear.
pub fn peer_taken_on(peer: IpAddr, local: Option<IpAddr>) -> Option<IpAddr> {
    let came_over_it = || local.is_some_and(crate::tailnet::over_it);
    (!crate::tailnet::in_its_ranges(peer) || came_over_it()).then_some(peer)
}

/// What the app asks a ticket for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketArgs {
    pub target: Target,
    #[serde(default)]
    pub disposition: Disposition,
}

/// The file a ticket names.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    /// A file the hub keeps, by its id; with `thread`, only one that thread
    /// may send.
    Attachment {
        attachment: AttachmentId,
        #[serde(default)]
        thread: Option<ThreadId>,
    },
    /// A file on a machine, read as the member's own read of it
    /// (`Wanted::File`).
    Node {
        #[serde(default)]
        node: Option<NodeId>,
        #[serde(default)]
        place: Option<PlaceId>,
        #[serde(default)]
        project: Option<ProjectId>,
        #[serde(default)]
        thread: Option<ThreadId>,
        path: String,
    },
    /// A file derived from a deliverable's revision (a thumbnail, waveform
    /// peaks, a video proxy, a CAD model's GLB), by its key in the hub's
    /// derived asset cache ([`crate::derived_assets`]). Kept by its
    /// content, so its grant is immutable. Its type and name come from the
    /// cache's own record of it, never from the asking. Only of a revision
    /// of a deliverable the member may see; one not kept is not found.
    DerivedAsset { asset_key: String, revision: String },
    /// A deliverable's bytes, as the member's own read of it
    /// (`deliverables.get`): its head, or with `revision` that revision,
    /// which is then content-addressed for good (immutable).
    DeliverableRevision {
        deliverable: DeliverableId,
        #[serde(default)]
        revision: Option<DeliverableRevisionId>,
    },
}

/// How a browser is told to take the file.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    /// Shown, where its type is safe to show.
    #[default]
    Inline,
    /// Saved.
    Attachment,
}

/// Reads a piece of a file on a node: at most `length` bytes from
/// `offset`. Fewer than asked only at the file's end.
pub trait PieceReader: Send + Sync {
    fn piece(&self, offset: u64, length: u64) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + '_>>;
}

/// Where a ticket's bytes come from.
#[derive(Clone)]
pub(crate) enum Source {
    /// A file the hub keeps: its path, checked again inside `uploads` when
    /// it is opened.
    Kept { uploads: PathBuf, path: PathBuf },
    /// A file on a node, read in pieces.
    Node(Arc<dyn PieceReader>),
    /// Bytes made in memory and checked against the hash that names them
    /// (an accepted inline patch replayed on its base), at most
    /// [`crate::deliverables::BYTES_MOST`].
    Bytes(Arc<[u8]>),
}

/// What a ticket lets be read.
#[derive(Clone)]
struct Grant {
    source: Source,
    size: u64,
    media_type: String,
    name: String,
    disposition: Disposition,
    /// A strong entity tag for its content (`"sha256:<hex>"`), when the file
    /// is kept by its content and so cannot change under the ticket.
    etag: Option<String>,
    /// Kept by its content for good (a derived asset, a revision): a screen
    /// may keep it ([`IMMUTABLE_CACHE`]). Only with an `etag`.
    immutable: bool,
    made: Instant,
    expires: Instant,
    /// The deliverable and revision hash bytes made in memory are for:
    /// another ticket for the same revision shares them.
    shared: Option<(DeliverableId, String)>,
}

impl Grant {
    /// The `Content-Type` this file may be sent as and shown under, when it
    /// is safe to: the type it was kept with, cleaned as it goes on the wire
    /// ([`header_safe`]) and judged as cleaned. `None` (sent as
    /// [`OPAQUE`], saved never shown) for a type that can run script, by
    /// itself or by the name's extension, one not a single well-formed
    /// `type/subtype`, or one with a `,` (which Fetch splits, the last type
    /// winning).
    fn safe_type(&self) -> Option<String> {
        let clean = header_safe(&self.media_type);
        let safe = !clean.contains(',') && well_formed(&clean) && !is_active(&clean) && !is_active(media_type_of(&self.name));
        safe.then_some(clean)
    }

    /// What it says of being kept: [`IMMUTABLE_CACHE`] for a grant kept by
    /// its content for good, else [`NO_STORE`].
    fn cache_control(&self) -> &'static str {
        if self.immutable && self.etag.is_some() { IMMUTABLE_CACHE } else { NO_STORE }
    }
}

/// The bytes made in memory `held` holds, each copy counted once, with
/// `incoming` too when no grant shares it yet.
///
/// Each copy is told apart by where its bytes are (a set of addresses), so
/// counting under the tickets' lock is one pass over the tickets.
fn bytes_held(held: &HashMap<String, Grant>, incoming: Option<&Arc<[u8]>>) -> u64 {
    let mut seen: HashSet<usize> = HashSet::new();
    let mut total = 0u64;
    let held_bytes = held.values().filter_map(|grant| match &grant.source {
        Source::Bytes(bytes) => Some(bytes),
        _ => None,
    });
    for bytes in held_bytes.chain(incoming) {
        if seen.insert(bytes.as_ptr() as usize) {
            total += bytes.len() as u64;
        }
    }
    total
}

/// What an upload ticket lets its holder do: send the whole of upload
/// `upload_id` into the hub's uploads, once, before `expires`.
#[derive(Clone)]
struct UploadGrant {
    stores: crate::attachments::Stores,
    upload_id: String,
    expires: Instant,
}

/// What the app asks an upload ticket for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadTicketArgs {
    pub upload_id: String,
}

/// The tickets the hub holds.
pub struct FileStream {
    grants: Mutex<HashMap<String, Grant>>,
    uploads: Mutex<HashMap<String, UploadGrant>>,
    /// Counts each [`FileStream::clear`]: a file being read with a ticket
    /// watches it from when its ticket was looked up, and stops once it
    /// changes. Changed and looked up under the tickets' lock alone, so no
    /// clear falls between a ticket found and its read watching.
    cleared: watch::Sender<u64>,
}

impl Default for FileStream {
    fn default() -> FileStream {
        FileStream { grants: Mutex::default(), uploads: Mutex::default(), cleared: watch::channel(0).0 }
    }
}

impl FileStream {
    pub fn new() -> Arc<FileStream> {
        Arc::new(FileStream::default())
    }

    /// How many tickets are held now.
    pub fn len(&self) -> usize {
        self.held().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn held(&self) -> std::sync::MutexGuard<'_, HashMap<String, Grant>> {
        self.grants.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// How many times the tickets were cleared so far: taken before a
    /// ticket is made, for [`FileStream::keep_if_unchanged`].
    fn generation(&self) -> u64 {
        *self.cleared.borrow()
    }

    /// Keeps a grant under a new ticket, room made for it.
    #[cfg(test)]
    fn keep(&self, grant: Grant, now: Instant) -> Result<String, String> {
        self.keep_if_unchanged(grant, now, self.generation())
    }

    /// Keeps a grant under a new ticket, room made for it, unless the
    /// tickets were cleared since `generation` was taken: a ticket being
    /// made when access is revoked or the hub stops never outlives it.
    /// Checked under the lock a clear takes, so none falls in between.
    fn keep_if_unchanged(&self, grant: Grant, now: Instant, generation: u64) -> Result<String, String> {
        let ticket = new_ticket()?;
        let mut held = self.held();
        if self.generation() != generation {
            return Err("access changed while preparing the file: try again".into());
        }
        // The expired go every time: a ticket's bytes made in memory are
        // never held past it.
        held.retain(|_, grant| grant.expires > now);
        while held.len() >= MOST {
            let Some(oldest) = held.iter().min_by_key(|(_, grant)| grant.made).map(|(ticket, _)| ticket.clone()) else { break };
            held.remove(&oldest);
        }
        // Bytes made in memory: at most `BYTES_HELD_MOST` together, the
        // oldest grant holding them let go first (a read under way keeps
        // its own copy until it ends).
        if let Source::Bytes(incoming) = &grant.source {
            while bytes_held(&held, Some(incoming)) > BYTES_HELD_MOST {
                let oldest = held.iter().filter(|(_, kept)| matches!(&kept.source, Source::Bytes(bytes) if !Arc::ptr_eq(bytes, incoming))).min_by_key(|(_, kept)| kept.made).map(|(ticket, _)| ticket.clone());
                let Some(oldest) = oldest else { break };
                held.remove(&oldest);
            }
        }
        held.insert(ticket.clone(), grant);
        Ok(ticket)
    }

    /// Bytes a live ticket holds already for `deliverable`'s revision named
    /// by `sha256`: shared by a new ticket for it, never made again.
    pub(crate) fn shared_bytes(&self, deliverable: &DeliverableId, sha256: &str, now: Instant) -> Option<Arc<[u8]>> {
        let held = self.held();
        held.values().filter(|grant| grant.expires > now).find_map(|grant| match (&grant.source, &grant.shared) {
            (Source::Bytes(bytes), Some((of, sha))) if of == deliverable && sha.eq_ignore_ascii_case(sha256) => Some(bytes.clone()),
            _ => None,
        })
    }

    /// How many bytes made in memory the tickets hold now, each copy once.
    #[cfg(test)]
    fn bytes_held_now(&self) -> u64 {
        bytes_held(&self.held(), None)
    }

    /// Drops every ticket, and stops every file being read with one now:
    /// one not yet begun is not found, one mid-answer is cut off. For a
    /// device whose access was revoked, and a stop.
    pub fn clear(&self) {
        let mut held = self.held();
        held.clear();
        self.uploads.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
        self.cleared.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// The grant a ticket names, if it has not run out, and what says the
    /// tickets were cleared since; its time is renewed as it is used, never
    /// past [`HARD_CAP`].
    fn used(&self, ticket: &str, now: Instant) -> Option<(Grant, watch::Receiver<u64>)> {
        let mut held = self.held();
        let grant = held.get_mut(ticket)?;
        if grant.expires <= now {
            held.remove(ticket);
            return None;
        }
        grant.expires = (now + TTL).min(grant.made + HARD_CAP);
        let grant = grant.clone();
        // Under the lock a clear takes too: a clear after this is seen.
        Some((grant, self.cleared.subscribe()))
    }

    /// Makes a ticket for one file a member reads ([`TICKET_READ`]).
    pub async fn ticket(&self, record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
        if !matches!(actor, Actor::Member { .. } | Actor::Hub) {
            return Err("a file is streamed to the member's app".into());
        }
        let machines = with.machines(record, actor).await?;
        // Taken before the file is looked for: a clear meanwhile is seen.
        let generation = self.generation();
        let asked: TicketArgs = crate::tool_args::from_args(if args.is_null() { json!({}) } else { args }).map_err(|err| format!("the arguments of `{TICKET_READ}`: {err}"))?;
        // A kept attachment is tagged, not immutable: its ticket is revoked
        // with a device's access, so its bytes are never left in a cache. A
        // derived asset and a pinned revision are kept by their content for
        // good: immutable.
        let mut shared = None;
        let (source, size, media_type, name, etag, immutable) = match asked.target {
            Target::Attachment { attachment, thread } => {
                let (source, size, media_type, name, etag) = kept_source(with, &attachment, thread.as_ref()).await?;
                (source, size, media_type, name, etag, false)
            }
            Target::Node { node, place, project, thread, path } => {
                let files = with.way.and_then(|way| way.files.get()).ok_or("this hub reads no files yet")?.clone();
                let machines = machines.owners(record, actor).await?;
                let (source, size, media_type, name) = node_source(NodePieces { files, record: record.clone(), machines, node, place, project, thread, path }).await?;
                (source, size, media_type, name, None, false)
            }
            Target::DerivedAsset { asset_key, revision } => {
                let way = with.way.ok_or(NO_ASSET)?;
                let machines = machines.owners(record, actor).await?;
                let (source, size, media_type, name, etag) = derived_source(way, record, actor, &machines, &revision, &asset_key).await?;
                (source, size, media_type, name, etag, true)
            }
            Target::DeliverableRevision { deliverable, revision } => {
                let way = with.way.ok_or("a deliverable is streamed from the hub")?;
                // What the hub keeps of it is its members' to open; the file
                // on its machine is the owner's.
                let machines = machines.owners(record, actor).await?;
                let (found, head) = deliverable_seen(record, actor, &deliverable).await?;
                let pinned = match &revision {
                    Some(id) => Some(revision_of(record, &found, id).await?),
                    None => head,
                };
                let bytes = deliverable_bytes(way, record, &found, pinned.as_ref(), &machines).await?;
                let etag = bytes.sha256.as_deref().and_then(pill_proto::node_files::strong_etag_of);
                // Pinned to a revision kept by its hash: the same bytes for good.
                let immutable = revision.is_some() && etag.is_some();
                if let (Source::Bytes(_), Some(sha256)) = (&bytes.source, &bytes.sha256) {
                    shared = Some((found.id.clone(), sha256.clone()));
                }
                (bytes.source, bytes.size, found.media_type.clone(), found.name.clone(), etag, immutable)
            }
        };
        let now = Instant::now();
        let ttl = TTL.as_millis() as pill_proto::Millis;
        let grant = Grant { source, size, media_type: media_type.clone(), name: name.clone(), disposition: asked.disposition, etag: etag.clone(), immutable, made: now, expires: now + TTL, shared };
        let ticket = self.keep_if_unchanged(grant, now, generation)?;
        Ok(json!({
            "url_path": format!("{PATH_PREFIX}{ticket}"),
            "ticket": ticket,
            "expires_at": with.now + ttl,
            "size": size,
            "media_type": media_type,
            "name": name,
            "etag": etag,
        }))
    }

    /// Makes an upload ticket ([`UPLOAD_TICKET_READ`]): the member's app
    /// sends the whole file with it to [`UPLOAD_PREFIX`]`<ticket>`, then
    /// keeps it with `attachment.upload` (`upload_id`, `offset` its size,
    /// `done`, no bytes). Members only; spent by its first use.
    pub async fn upload_ticket(&self, with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
        if !matches!(actor, Actor::Member { .. }) {
            return Err("a file is sent up from the member's app".into());
        }
        let generation = self.generation();
        let asked: UploadTicketArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `{UPLOAD_TICKET_READ}`: {err}"))?;
        crate::attachments::upload_id_ok(&asked.upload_id)?;
        let stores = with.stores.or_else(|| with.way.and_then(|way| way.stores.get())).ok_or("this hub keeps no files")?.clone();
        let ticket = new_ticket()?;
        let now = Instant::now();
        {
            let mut uploads = self.uploads.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if self.generation() != generation {
                return Err("access changed while preparing the upload: try again".into());
            }
            uploads.retain(|_, grant| grant.expires > now);
            while uploads.len() >= MOST {
                let Some(first) = uploads.iter().min_by_key(|(_, grant)| grant.expires).map(|(ticket, _)| ticket.clone()) else { break };
                uploads.remove(&first);
            }
            uploads.insert(ticket.clone(), UploadGrant { stores, upload_id: asked.upload_id.clone(), expires: now + UPLOAD_TTL });
        }
        Ok(json!({
            "url_path": format!("{UPLOAD_PREFIX}{ticket}"),
            "ticket": ticket,
            "upload_id": asked.upload_id,
            "expires_at": with.now + UPLOAD_TTL.as_millis() as pill_proto::Millis,
            "most": UPLOAD_MOST,
        }))
    }

    /// Whether `head`, from `peer`, shows a ticket that is good now, to read a
    /// file by or to send one with. A look: nothing is spent or renewed.
    pub(crate) fn knows(&self, head: &Head, peer: Option<IpAddr>) -> bool {
        if !peer.is_some_and(allowed_peer) {
            return false;
        }
        let path = head.path.split(['?', '#']).next().unwrap_or("");
        let now = Instant::now();
        if let Some(ticket) = path.strip_prefix(PATH_PREFIX) {
            return self.held().get(ticket).is_some_and(|grant| grant.expires > now);
        }
        path.strip_prefix(UPLOAD_PREFIX).is_some_and(|ticket| self.uploads.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(ticket).is_some_and(|grant| grant.expires > now))
    }

    /// Answers one request for `UPLOAD_PREFIX…` from `peer`: `PUT` with the
    /// whole file as its body (its `Content-Length` said, at most
    /// [`UPLOAD_MOST`]), written where the upload's pieces would wait, its
    /// ticket spent. 201 with `{upload_id, size}` once all of it is
    /// written; the member then keeps it with `attachment.upload`. Only
    /// this machine and the tailnet are answered at all, as for reads.
    pub async fn serve_upload<S: AsyncRead + AsyncWrite + Unpin>(&self, head: &Head, peer: Option<IpAddr>, stream: &mut S) {
        if !peer.is_some_and(allowed_peer) {
            return not_found(stream, false, false).await;
        }
        if head.method == "OPTIONS" {
            let allowed = [("access-control-allow-methods", "PUT, OPTIONS"), ("access-control-allow-headers", "Content-Type"), ("access-control-max-age", "600"), ("allow", "PUT, OPTIONS")];
            return plain(stream, 204, &allowed, true, true).await;
        }
        if head.method != "PUT" {
            return plain(stream, 405, &[("allow", "PUT, OPTIONS")], true, false).await;
        }
        let path = head.path.split(['?', '#']).next().unwrap_or("");
        let ticket = path.strip_prefix(UPLOAD_PREFIX).unwrap_or("");
        if !ticket_shape_ok(ticket) {
            return not_found(stream, true, false).await;
        }
        // Spent by this use, whatever comes of it.
        let grant = {
            let mut uploads = self.uploads.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            uploads.remove(ticket).filter(|grant| grant.expires > Instant::now())
        };
        let Some(grant) = grant else { return not_found(stream, true, false).await };
        if head.header("transfer-encoding").is_some() {
            return plain(stream, 411, &[], true, false).await;
        }
        let Some(size) = head.header("content-length").and_then(|v| v.parse::<u64>().ok()) else {
            return plain(stream, 411, &[], true, false).await;
        };
        if size == 0 || size > UPLOAD_MOST {
            return plain(stream, 413, &[], true, false).await;
        }
        if head.header("expect").is_some_and(|v| v.eq_ignore_ascii_case("100-continue")) && stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await.is_err() {
            return;
        }
        let (stores, upload_id) = (grant.stores.clone(), grant.upload_id.clone());
        let staged = match tokio::task::spawn_blocking(move || crate::attachments::stage_whole(&stores, &upload_id)).await {
            Ok(Ok(staged)) => staged,
            _ => return plain(stream, 409, &[], true, false).await,
        };
        let part = staged.path.clone();
        let written = self.write_body(stream, &staged, size).await;
        // Held busy until a failed upload's bytes are let go: no piece of the same upload is written meanwhile.
        if written.is_err() {
            let _ = tokio::fs::remove_file(&part).await;
        }
        drop(staged);
        match written {
            Ok(()) => {
                let body = json!({ "upload_id": grant.upload_id, "size": size }).to_string();
                let mut headers: Vec<(&str, &str)> = EVERY.to_vec();
                headers.extend([ANY_ORIGIN, EXPOSED]);
                crate::front::respond(stream, 201, "application/json", &headers, body.as_bytes(), false).await;
            }
            Err(status) => {
                if status != 0 {
                    plain(stream, status, &[], true, false).await;
                }
            }
        }
    }

    /// Copies `size` bytes of the request body into `staged`, each read
    /// given [`UPLOAD_IDLE`], stopped by a clear. Err(status): what to
    /// answer (0: the connection is gone, answer nothing).
    async fn write_body<S: AsyncRead + Unpin>(&self, stream: &mut S, staged: &crate::attachments::Staged, size: u64) -> Result<(), u16> {
        let mut file = tokio::fs::File::from_std(staged.file.try_clone().map_err(|_| 500u16)?);
        let mut cleared = self.cleared.subscribe();
        let mut buf = vec![0u8; UPLOAD_CHUNK];
        let mut left = size;
        while left > 0 {
            let want = (left as usize).min(buf.len());
            let read = tokio::select! {
                read = tokio::time::timeout(UPLOAD_IDLE, stream.read(&mut buf[..want])) => read,
                _ = cleared.changed() => return Err(0),
            };
            let n = match read {
                Ok(Ok(0)) | Ok(Err(_)) => return Err(0),
                Ok(Ok(n)) => n,
                Err(_) => return Err(408),
            };
            file.write_all(&buf[..n]).await.map_err(|_| 507u16)?;
            left -= n as u64;
        }
        file.flush().await.map_err(|_| 507u16)?;
        file.sync_data().await.map_err(|_| 507u16)?;
        Ok(())
    }

    /// Answers one request for `PATH_PREFIX…` from `peer` (none: not
    /// known), its head already read.
    pub async fn serve<S: AsyncRead + AsyncWrite + Unpin>(&self, head: &Head, peer: Option<IpAddr>, stream: &mut S) {
        let head_only = head.method == "HEAD";
        // Off this machine and the tailnet: as if there were no such path,
        // before any ticket is looked up (or kept alive) or CORS said.
        if !peer.is_some_and(allowed_peer) {
            return not_found(stream, false, head_only).await;
        }
        if head.method == "OPTIONS" {
            let allowed = [("access-control-allow-methods", "GET, HEAD, OPTIONS"), ("access-control-allow-headers", ALLOWED_HEADERS), ("access-control-max-age", "600"), ("allow", "GET, HEAD, OPTIONS")];
            return plain(stream, 204, &allowed, true, true).await;
        }
        if head.method != "GET" && !head_only {
            return plain(stream, 405, &[("allow", "GET, HEAD, OPTIONS")], true, false).await;
        }
        let path = head.path.split(['?', '#']).next().unwrap_or("");
        let grant = path.strip_prefix(PATH_PREFIX).filter(|ticket| ticket_shape_ok(ticket)).and_then(|ticket| self.used(ticket, Instant::now()));
        let Some((grant, mut cleared)) = grant else {
            return not_found(stream, true, head_only).await;
        };
        // The conditions, in RFC 9110 §13.2.2's order, before a byte is read.
        // A `304` or `412` says the file's tag: never once the tickets were
        // cleared since it was looked up.
        let range_ok = match answer_of(preconditions(head, &grant), || cleared.has_changed().unwrap_or(true)) {
            Ok(range_ok) => range_ok,
            Err(404) => return not_found(stream, true, head_only).await,
            Err(status) => return bare(stream, &grant, status).await,
        };
        // A range is a `GET`'s alone (RFC 9110 §14.2), and only under an
        // `If-Range` that is the file's own tag.
        let range = if head_only || !range_ok { Asked::Whole } else { parse_range(head.header("range"), grant.size) };
        let (status, start, len) = match range {
            Asked::Whole => (200, 0, grant.size),
            Asked::Part { start, end } => (206, start, end - start + 1),
            Asked::Unsatisfiable => {
                let all = format!("bytes */{}", grant.size);
                return plain(stream, 416, &[("content-range", all.as_str())], true, head_only).await;
            }
        };
        // Cleared before anything is said: not found (checked again just
        // before the head). After: the answer is cut off where it is, the
        // connection closed by its caller.
        match &grant.source {
            Source::Kept { uploads, path } => {
                let (uploads, path) = (uploads.clone(), path.clone());
                let Some(opened) = unless_cleared(&mut cleared, tokio::task::spawn_blocking(move || crate::visual_render::kept_file(&uploads, &path))).await else {
                    return not_found(stream, true, head_only).await;
                };
                // Kept by its content, so never changed: one gone or not the
                // size it was is not there now.
                let Some((file, _)) = opened.ok().and_then(Result::ok).filter(|(_, size)| *size == grant.size) else {
                    return not_found(stream, true, head_only).await;
                };
                if cleared.has_changed().unwrap_or(true) {
                    return not_found(stream, true, head_only).await;
                }
                match unless_cleared(&mut cleared, write_head(stream, &grant, status, start, len)).await {
                    None => return,
                    Some(Err(_)) => return finish(stream).await,
                    Some(Ok(())) if head_only => return finish(stream).await,
                    Some(Ok(())) => {}
                }
                let mut file = tokio::fs::File::from_std(file);
                if len > 0 && file.seek(std::io::SeekFrom::Start(start)).await.is_ok() {
                    let mut body = tokio::io::BufReader::with_capacity(KEPT_CHUNK, file.take(len));
                    if unless_cleared(&mut cleared, tokio::io::copy_buf(&mut body, stream)).await.is_none() {
                        return;
                    }
                }
            }
            Source::Node(reader) => {
                // Its first piece read before anything is said, so a machine
                // that went away is a 502, not a cut-off 200.
                let first = if head_only || len == 0 {
                    Ok(Vec::new())
                } else {
                    match unless_cleared(&mut cleared, reader.piece(start, len.min(NODE_PIECE))).await {
                        Some(first) => first,
                        None => return not_found(stream, true, head_only).await,
                    }
                };
                let first = match first {
                    Ok(bytes) if head_only || len == 0 || !bytes.is_empty() => bytes,
                    _ => return plain(stream, 502, &[], true, head_only).await,
                };
                if cleared.has_changed().unwrap_or(true) {
                    return not_found(stream, true, head_only).await;
                }
                match unless_cleared(&mut cleared, write_head(stream, &grant, status, start, len)).await {
                    None => return,
                    Some(Err(_)) => return finish(stream).await,
                    Some(Ok(())) if head_only => return finish(stream).await,
                    Some(Ok(())) => {}
                }
                if unless_cleared(&mut cleared, copy_node(reader.as_ref(), first, start, len, stream)).await.is_none() {
                    return;
                }
            }
            Source::Bytes(all) => {
                // Made once, never changed: bytes not the size the ticket
                // was given are not there.
                let Some(part) = usize::try_from(start).ok().zip(usize::try_from(start + len).ok()).and_then(|(from, to)| all.get(from..to)).filter(|_| all.len() as u64 == grant.size) else {
                    return not_found(stream, true, head_only).await;
                };
                if cleared.has_changed().unwrap_or(true) {
                    return not_found(stream, true, head_only).await;
                }
                match unless_cleared(&mut cleared, write_head(stream, &grant, status, start, len)).await {
                    None => return,
                    Some(Err(_)) => return finish(stream).await,
                    Some(Ok(())) if head_only => return finish(stream).await,
                    Some(Ok(())) => {}
                }
                if !part.is_empty() && unless_cleared(&mut cleared, stream.write_all(part)).await.is_none() {
                    return;
                }
            }
        }
        finish(stream).await
    }
}

/// What `work` comes to, unless the tickets are cleared first ([`FileStream::clear`]):
/// then none, and `work` is dropped where it is.
async fn unless_cleared<F: Future>(cleared: &mut watch::Receiver<u64>, work: F) -> Option<F::Output> {
    tokio::select! {
        biased;
        // The sender is the tickets' own, so it outlives every read.
        _ = cleared.changed() => None,
        done = work => Some(done),
    }
}

/// A new ticket: 256 random bits, in hex.
pub(crate) fn new_ticket() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|err| format!("no random bytes for a ticket: {err}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether a path's last part could be a ticket at all: URL-safe, 32 to
/// 128 characters.
fn ticket_shape_ok(ticket: &str) -> bool {
    (32..=128).contains(&ticket.len()) && ticket.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A request's `Range`, against a file of `size` bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// None, or one the hub does not take (another unit, several ranges):
    /// the whole file.
    Whole,
    /// The bytes from `start` to `end`, both in.
    Part { start: u64, end: u64 },
    /// A byte range none of the file is in, or one not written right.
    Unsatisfiable,
}

/// Reads one `bytes=` range (RFC 9110 §14.1.2): `start-end`, `start-` or
/// `-suffix`.
pub fn parse_range(header: Option<&str>, size: u64) -> Asked {
    let Some(header) = header.map(str::trim) else { return Asked::Whole };
    let Some((unit, spec)) = header.split_once('=') else { return Asked::Unsatisfiable };
    if !unit.trim().eq_ignore_ascii_case("bytes") {
        return Asked::Whole;
    }
    if spec.contains(',') {
        return Asked::Whole;
    }
    let Some((from, to)) = spec.trim().split_once('-') else { return Asked::Unsatisfiable };
    let number = |text: &str| -> Option<u64> {
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse().ok()
    };
    let (from, to) = (from.trim(), to.trim());
    if size == 0 {
        return Asked::Unsatisfiable;
    }
    match (from.is_empty(), to.is_empty()) {
        // The last `suffix` bytes.
        (true, false) => match number(to) {
            Some(0) | None => Asked::Unsatisfiable,
            Some(suffix) => Asked::Part { start: size.saturating_sub(suffix), end: size - 1 },
        },
        (false, true) => match number(from) {
            Some(start) if start < size => Asked::Part { start, end: size - 1 },
            _ => Asked::Unsatisfiable,
        },
        (false, false) => match (number(from), number(to)) {
            (Some(start), Some(end)) if start <= end && start < size => Asked::Part { start, end: end.min(size - 1) },
            _ => Asked::Unsatisfiable,
        },
        (true, true) => Asked::Unsatisfiable,
    }
}

/// What a request's conditional headers come to, against a grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Precondition {
    /// `If-Match` names no tag the file has: `412`.
    Failed,
    /// `If-None-Match` names the file's tag: `304`, no body.
    NotModified,
    /// Answered; a `Range` honoured only when `range_ok` (no `If-Range`,
    /// or one that is the file's own strong tag).
    Proceed { range_ok: bool },
}

/// What the conditions come to: go on (a `Range` honoured when `Ok(true)`),
/// or answer with no body: `412`, `304`, or `404` when the tickets were
/// cleared since the ticket was looked up (`cleared`, asked only then), so
/// no tag is said for a ticket that is gone.
fn answer_of(precondition: Precondition, cleared: impl FnOnce() -> bool) -> Result<bool, u16> {
    match precondition {
        Precondition::Proceed { range_ok } => Ok(range_ok),
        _ if cleared() => Err(404),
        Precondition::Failed => Err(412),
        Precondition::NotModified => Err(304),
    }
}

/// A request's `If-Match`, `If-None-Match` and `If-Range`, in RFC 9110
/// §13.2.2's order, against the grant's tag (the file is always there).
fn preconditions(head: &Head, grant: &Grant) -> Precondition {
    let etag = grant.etag.as_deref();
    // `If-Match`: strong comparison (§13.1.1).
    if let Some(wanted) = header_list(head, "if-match") {
        if !etag_list_matches(&wanted, etag, false) {
            return Precondition::Failed;
        }
    }
    // `If-None-Match`: weak comparison (§13.1.2); for a `GET` or a `HEAD`, a
    // match is `304`.
    if let Some(unwanted) = header_list(head, "if-none-match") {
        if etag_list_matches(&unwanted, etag, true) {
            return Precondition::NotModified;
        }
    }
    // `If-Range`: one strong tag, the file's own (§13.1.5); a date (the
    // address names no `Last-Modified`), a weak tag or another tag is the
    // whole file.
    let range_ok = match head.header("if-range") {
        None => true,
        Some(validator) => {
            let validator = validator.trim();
            etag.is_some_and(|etag| !etag.starts_with("W/") && validator == etag)
        }
    };
    Precondition::Proceed { range_ok }
}

/// A list header as one list (RFC 9110 §5.3): every line of it, in order,
/// joined by commas. None when the request says none.
fn header_list(head: &Head, name: &str) -> Option<String> {
    let lines: Vec<&str> = head.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).collect();
    (!lines.is_empty()).then(|| lines.join(", "))
}

/// The entity tags of an `If-Match` / `If-None-Match` list (RFC 9110 §8.8.3):
/// each `(weak, "opaque")`, quotes kept; empty elements of the list are
/// passed over (§5.6.1). None for `*` or a list not written right.
fn parse_etags(list: &str) -> Option<Vec<(bool, &str)>> {
    let mut tags = Vec::new();
    let mut rest = list.trim();
    loop {
        rest = rest.trim_start_matches([',', ' ', '\t']);
        if rest.is_empty() {
            break;
        }
        let (weak, tag) = match rest.strip_prefix("W/") {
            Some(tag) => (true, tag),
            None => (false, rest),
        };
        let body = tag.strip_prefix('"')?;
        let end = body.find('"')?;
        let opaque = &tag[..end + 2];
        if !opaque[1..opaque.len() - 1].bytes().all(|b| b == 0x21 || (0x23..=0x7e).contains(&b) || b >= 0x80) {
            return None;
        }
        tags.push((weak, opaque));
        rest = tag[end + 2..].trim_start_matches([' ', '\t']);
        if !rest.is_empty() && !rest.starts_with(',') {
            return None;
        }
    }
    (!tags.is_empty()).then_some(tags)
}

/// Whether a conditional header's list matches the file's tag: `*` always
/// (the file is there), else one of its tags by strong comparison, or weak
/// when `weak_ok`. A file with no tag matches nothing but `*`; a list not
/// written right matches nothing.
fn etag_list_matches(list: &str, etag: Option<&str>, weak_ok: bool) -> bool {
    if list.trim() == "*" {
        return true;
    }
    let Some(etag) = etag else { return false };
    let (own_weak, own) = match etag.strip_prefix("W/") {
        Some(own) => (true, own),
        None => (false, etag),
    };
    parse_etags(list).is_some_and(|tags| tags.iter().any(|(weak, opaque)| *opaque == own && (weak_ok || (!weak && !own_weak))))
}

/// Whether a type can run script where a browser shows it: any one of a
/// `,`-separated list (Fetch takes the last of them).
pub fn is_active(media_type: &str) -> bool {
    media_type.split(',').any(|one| {
        let base = one.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        matches!(base.as_str(), "text/html" | "application/xhtml+xml" | "image/svg+xml" | "text/xml" | "application/xml" | "text/xsl")
            || base.ends_with("+xml")
            || is_javascript(&base)
    })
}

/// Whether a type's essence (before any `;`) is one `type/subtype` of
/// RFC 9110 token bytes.
pub(crate) fn well_formed(media_type: &str) -> bool {
    let essence = media_type.split(';').next().unwrap_or("").trim();
    let token = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b));
    matches!(essence.split_once('/'), Some((kind, sub)) if token(kind) && token(sub))
}

/// Whether a lowercased type's essence is one a browser runs as script
/// (WHATWG MIME Sniffing, "JavaScript MIME type").
fn is_javascript(essence: &str) -> bool {
    matches!(
        essence,
        "application/ecmascript"
            | "application/javascript"
            | "application/x-ecmascript"
            | "application/x-javascript"
            | "text/ecmascript"
            | "text/javascript"
            | "text/javascript1.0"
            | "text/javascript1.1"
            | "text/javascript1.2"
            | "text/javascript1.3"
            | "text/javascript1.4"
            | "text/javascript1.5"
            | "text/jscript"
            | "text/livescript"
            | "text/x-ecmascript"
            | "text/x-javascript"
    )
}

/// A file on a node's type, by its name's extension alone: never what its
/// bytes or a sender say.
pub fn media_type_of(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "heic" => "image/heic",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "flac" => "audio/flac",
        "caf" => "audio/x-caf",
        "pdf" => "application/pdf",
        "txt" | "md" | "log" | "csv" | "tsv" | "rs" | "py" | "ts" | "tsx" | "toml" | "yaml" | "yml" => "text/plain; charset=utf-8",
        "json" => "application/json",
        "html" | "htm" => "text/html; charset=utf-8",
        "xhtml" => "application/xhtml+xml",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "xml" => "application/xml",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        _ => "application/octet-stream",
    }
}

/// A path's last part, as a file's name.
fn name_of(path: &str) -> String {
    let name = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").trim();
    if name.is_empty() { "file".to_owned() } else { name.to_owned() }
}

/// `Content-Disposition` for a name (RFC 6266): a plain ASCII `filename`
/// with nothing that could end the header or the quotes, and the name
/// whole, percent-encoded, as `filename*`.
pub fn disposition_header(kind: Disposition, name: &str) -> String {
    let kind = match kind {
        Disposition::Inline => "inline",
        Disposition::Attachment => "attachment",
    };
    let clean: String = name.chars().filter(|c| !c.is_control()).collect();
    let plain: String = clean.chars().map(|c| if c.is_ascii() && c != '"' && c != '\\' && c != '/' { c } else { '_' }).collect();
    let plain = if plain.trim().is_empty() { "file".to_owned() } else { plain };
    let mut encoded = String::new();
    for byte in clean.replace(['/', '\\'], "_").bytes() {
        if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    if encoded.is_empty() {
        encoded.push_str("file");
    }
    format!("{kind}; filename=\"{plain}\"; filename*=UTF-8''{encoded}")
}

/// The head of a file's answer.
async fn write_head<S: AsyncWrite + Unpin>(stream: &mut S, grant: &Grant, status: u16, start: u64, len: u64) -> std::io::Result<()> {
    let reason = if status == 206 { "Partial Content" } else { "OK" };
    // A type that can run script, or that is not plainly one type, is sent
    // opaque and saved, never shown.
    let safe = grant.safe_type();
    let disposition = if safe.is_some() { grant.disposition } else { Disposition::Attachment };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\ncontent-type: {}\r\ncontent-length: {len}\r\naccept-ranges: bytes\r\n",
        safe.as_deref().unwrap_or(OPAQUE)
    );
    if status == 206 {
        head.push_str(&format!("content-range: bytes {start}-{}/{}\r\n", start + len - 1, grant.size));
    }
    head.push_str(&format!("content-disposition: {}\r\n", disposition_header(disposition, &grant.name)));
    if let Some(etag) = &grant.etag {
        head.push_str(&format!("etag: {}\r\n", header_safe(etag)));
    }
    head.push_str(&format!(
        "cache-control: {}\r\nx-content-type-options: nosniff\r\nx-frame-options: SAMEORIGIN\r\nreferrer-policy: no-referrer\r\ncontent-security-policy: {FILE_CSP}\r\n{}: {}\r\n{}: {}\r\nconnection: close\r\n\r\n",
        grant.cache_control(),
        ANY_ORIGIN.0, ANY_ORIGIN.1, EXPOSED.0, EXPOSED.1
    ));
    stream.write_all(head.as_bytes()).await
}

/// A `304 Not Modified` or a `412 Precondition Failed` for a grant: its tag,
/// every header a file's answer says, and no body. A `304` says no
/// `content-length` (RFC 9110 §15.4.5: one it said would have to be the
/// file's own); a `412` says its empty one.
async fn bare<S: AsyncWrite + Unpin>(stream: &mut S, grant: &Grant, status: u16) {
    let reason = if status == 304 { "Not Modified" } else { "Precondition Failed" };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\n");
    if status != 304 {
        head.push_str("content-type: text/plain\r\ncontent-length: 0\r\n");
    }
    if let Some(etag) = &grant.etag {
        head.push_str(&format!("etag: {}\r\n", header_safe(etag)));
    }
    head.push_str(&format!(
        "cache-control: {}\r\nx-content-type-options: nosniff\r\nx-frame-options: SAMEORIGIN\r\nreferrer-policy: no-referrer\r\ncontent-security-policy: {FILE_CSP}\r\n{}: {}\r\n{}: {}\r\nconnection: close\r\n\r\n",
        grant.cache_control(),
        ANY_ORIGIN.0, ANY_ORIGIN.1, EXPOSED.0, EXPOSED.1
    ));
    let _ = stream.write_all(head.as_bytes()).await;
    finish(stream).await
}

/// A header's value with nothing that could end it.
fn header_safe(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).collect()
}

/// An answer with no body: [`EVERY`] header, the CORS ones when `cors`,
/// and `own`.
async fn plain<S: AsyncWrite + Unpin>(stream: &mut S, status: u16, own: &[(&str, &str)], cors: bool, head_only: bool) {
    let mut headers: Vec<(&str, &str)> = EVERY.to_vec();
    if cors {
        headers.extend([ANY_ORIGIN, EXPOSED]);
    }
    headers.extend_from_slice(own);
    crate::front::respond(stream, status, "text/plain", &headers, b"", head_only).await
}

/// No such file: with CORS only for a peer that may be answered at all.
pub(crate) async fn not_found<S: AsyncWrite + Unpin>(stream: &mut S, cors: bool, head_only: bool) {
    plain(stream, 404, &[], cors, head_only).await
}

async fn finish<S: AsyncWrite + Unpin>(stream: &mut S) {
    let _ = stream.flush().await;
    let _ = stream.shutdown().await;
}

/// Copies `len` bytes of a node's file from `start`, `first` already read:
/// each piece written as it comes. Stops, saying nothing, at a piece that
/// does not come or a screen that went away.
async fn copy_node<S: AsyncWrite + Unpin>(reader: &dyn PieceReader, first: Vec<u8>, start: u64, len: u64, stream: &mut S) -> Result<(), ()> {
    let end = start + len;
    let mut cursor = start;
    let mut piece = first;
    loop {
        let take = piece.len().min((end - cursor) as usize);
        stream.write_all(&piece[..take]).await.map_err(|_| ())?;
        cursor += take as u64;
        if cursor >= end {
            return Ok(());
        }
        piece = reader.piece(cursor, (end - cursor).min(NODE_PIECE)).await.map_err(|_| ())?;
        if piece.is_empty() {
            return Err(());
        }
    }
}

/// A kept file's ticket: only one the member may see, as `attachment.file`
/// decides it.
async fn kept_source(with: &crate::registry::ReadWith<'_>, id: &AttachmentId, thread: Option<&ThreadId>) -> Result<(Source, u64, String, String, Option<String>), String> {
    let stores = with.stores.or_else(|| with.way.and_then(|way| way.stores.get())).ok_or(NOT_KEPT)?;
    let uploads = stores.uploads.clone();
    // The member's ticket, never a thread's own read.
    crate::visual_render::shown_in(with, &uploads, id, thread, false, NOT_KEPT).await?;
    let meta = crate::attachments::recall(&uploads, id).ok_or(NOT_KEPT)?;
    if meta.runs_at.is_some() {
        return Err("that file is kept on another machine".into());
    }
    let path = PathBuf::from(&meta.path);
    let (at, file) = (uploads.clone(), path.clone());
    let (_, size) = tokio::task::spawn_blocking(move || crate::visual_render::kept_file(&at, &file)).await.map_err(|err| err.to_string())??;
    // Kept by its content: its hash is its tag.
    let etag = pill_proto::node_files::strong_etag_of(&meta.sha256);
    Ok((Source::Kept { uploads, path }, size, meta.mime, meta.name, etag))
}

/// The words of every refusal of a derived asset: none says another
/// revision's asset exists.
const NO_ASSET: &str = "no derived asset is kept under that key";

/// A derived asset's ticket: one of a revision of a deliverable the
/// member may see, kept in the hub's derived asset cache. Its type and
/// name are the cache's.
async fn derived_source(way: &crate::way_in::WayIn, record: &Record, actor: &Actor, machines: &Machines, revision: &str, asset_key: &str) -> Result<(Source, u64, String, String, Option<String>), String> {
    let cache = way.derived_assets().ok_or(NO_ASSET)?.clone();
    if !crate::derived_assets::safe_name(revision) || !crate::derived_assets::safe_name(asset_key) {
        return Err(NO_ASSET.into());
    }
    // The revision is of a deliverable the asker may see.
    let id: DeliverableRevisionId = revision.parse().map_err(|_| NO_ASSET)?;
    let of = id.clone();
    let row = record.read(move |store| store.find::<DeliverableRevision>(of.as_str())).await.map_err(|_| NO_ASSET)?.ok_or(NO_ASSET)?;
    let (deliverable, _) = deliverable_seen(record, actor, &row.deliverable).await.map_err(|_| NO_ASSET)?;
    let (rev, key) = (revision.to_owned(), asset_key.to_owned());
    let lookup = cache.clone();
    let kept = tokio::task::spawn_blocking(move || lookup.get(&rev, &key)).await.map_err(|err| err.to_string())?;
    let asset = match kept {
        Some(asset) => asset,
        // An Office preview not drawn yet: drawn now from the revision's
        // own bytes, as its reader reads them, and kept as its.
        None => {
            let preview = crate::office_accel::PreviewKey::parse(asset_key).ok_or(NO_ASSET)?;
            // Where its bytes are, before any is read: a revision whose bytes
            // are gone (a provider's copy purged, a kept file let go) has no
            // preview, whatever was kept for the same bytes elsewhere.
            let read = deliverable_bytes(way, record, &deliverable, Some(&RevisionInfo::of_row(&row)), machines).await.map_err(|_| NO_ASSET)?;
            if read.size > crate::office_accel::ACCEL_BYTES_MOST {
                return Err(NO_ASSET.into());
            }
            // Its bytes named by the revision's own hash: the picture kept
            // for them is reused without reading them.
            let reused = match read.sha256.as_deref().filter(|sha| sha.eq_ignore_ascii_case(&row.sha256)) {
                Some(sha) => {
                    let (alias, rev, sha) = (cache.clone(), revision.to_owned(), sha.to_owned());
                    tokio::task::spawn_blocking(move || crate::office_accel::alias_thumbnail(&alias, &rev, preview, &sha)).await.map_err(|err| err.to_string())?
                }
                None => None,
            };
            match reused {
                Some(asset) => asset,
                None => crate::office_accel::ensure_thumbnail(cache.clone(), revision.to_owned(), preview, revision_bytes_whole(read, row.sha256.clone())).await.map_err(|_| NO_ASSET)?,
            }
        }
    };
    let etag = pill_proto::node_files::strong_etag_of(&asset.sha256);
    let source = Source::Kept { uploads: cache.objects_dir(), path: cache.object_path(&asset) };
    Ok((source, asset.byte_size, asset.media_type, asset.name, etag))
}

/// A revision's bytes whole, to draw a preview of, from where
/// [`deliverable_bytes`] found them (its confinement, its hash, an inline
/// patch replayed), at most [`crate::office_accel::ACCEL_BYTES_MOST`], and
/// only when they are the revision's own (`expected`, its SHA-256: a
/// machine's file changed since is not). None when they cannot be.
async fn revision_bytes_whole(read: DeliverableBytes, expected: String) -> Option<Arc<[u8]>> {
    if read.size > crate::office_accel::ACCEL_BYTES_MOST {
        return None;
    }
    let size = read.size;
    let bytes: Arc<[u8]> = match read.source {
        Source::Bytes(bytes) => bytes,
        Source::Kept { uploads, path } => tokio::task::spawn_blocking(move || -> Option<Vec<u8>> {
            let (file, kept) = crate::visual_render::kept_file(&uploads, &path).ok()?;
            if kept != size {
                return None;
            }
            let mut all = Vec::with_capacity(size as usize);
            std::io::Read::read_to_end(&mut std::io::Read::take(file, size + 1), &mut all).ok()?;
            Some(all)
        })
        .await
        .ok()??
        .into(),
        Source::Node(reader) => {
            let mut all = Vec::with_capacity(size as usize);
            while (all.len() as u64) < size {
                let piece = reader.piece(all.len() as u64, (size - all.len() as u64).min(NODE_PIECE)).await.ok()?;
                if piece.is_empty() {
                    return None;
                }
                all.extend_from_slice(&piece);
            }
            all.into()
        }
    };
    // Hashed off the runtime: up to 64 MiB.
    tokio::task::spawn_blocking(move || (bytes.len() as u64 == size && pill_proto::sha256_hex(&bytes).eq_ignore_ascii_case(&expected)).then_some(bytes)).await.ok()?
}

/// A revision as a deliverable's reader needs it.
#[derive(Clone, Debug)]
pub(crate) struct RevisionInfo {
    pub id: DeliverableRevisionId,
    pub sha256: String,
    /// None for an inline patch (its body is not said).
    pub content: Option<RevisionContentRef>,
}

impl RevisionInfo {
    fn of_row(row: &DeliverableRevision) -> RevisionInfo {
        RevisionInfo { id: row.id.clone(), sha256: row.sha256.clone(), content: Some(row.content_ref.clone()) }
    }

    fn of_view(view: &Value) -> Option<RevisionInfo> {
        Some(RevisionInfo {
            id: view.get("id")?.as_str()?.parse().ok()?,
            sha256: view.get("sha256")?.as_str()?.to_owned(),
            content: view.get("content_ref").and_then(|c| serde_json::from_value(c.clone()).ok()),
        })
    }
}

/// A deliverable as `actor`'s own read of it (`deliverables.get`): one
/// they may not see is not there. With its head revision.
pub(crate) async fn deliverable_seen(record: &Record, actor: &Actor, id: &DeliverableId) -> Result<(Deliverable, Option<RevisionInfo>), String> {
    let (who, args) = (actor.clone(), json!({ "deliverable": id }));
    let read = record.read(move |store| store.deliverables_read(&who, "deliverables.get", args)).await.map_err(|err| err.to_string())?;
    let deliverable: Deliverable = serde_json::from_value(read.get("deliverable").cloned().unwrap_or(Value::Null)).map_err(|err| format!("the deliverable could not be read: {err}"))?;
    let head = read.get("head").filter(|h| !h.is_null()).and_then(RevisionInfo::of_view);
    Ok((deliverable, head))
}

/// One revision of a deliverable already seen; another's is not there.
async fn revision_of(record: &Record, deliverable: &Deliverable, id: &DeliverableRevisionId) -> Result<RevisionInfo, String> {
    let of = id.clone();
    let row = record.read(move |store| store.find::<DeliverableRevision>(of.as_str())).await.map_err(|err| err.to_string())?;
    match row {
        Some(row) if row.deliverable == deliverable.id => Ok(RevisionInfo::of_row(&row)),
        _ => Err(format!("{} has no revision {id}", deliverable.id)),
    }
}

/// Where a deliverable's bytes are read from, how many there are, and
/// their SHA-256 when they are kept by it.
pub(crate) struct DeliverableBytes {
    pub source: Source,
    pub size: u64,
    pub sha256: Option<String>,
}

/// A kept attachment as a deliverable's bytes: the deliverable's ACL was
/// checked by its caller; `expected`, the revision's hash, must be the
/// kept file's.
fn kept_attachment(way: &crate::way_in::WayIn, attachment: &AttachmentId, expected: Option<&str>) -> Result<DeliverableBytes, String> {
    let stores = way.stores.get().cloned().unwrap_or_else(|| crate::attachments::Stores::sharing(&way.data, way.ids.clone()));
    let meta = crate::attachments::recall(&stores.uploads, attachment).ok_or(NOT_KEPT)?;
    if meta.runs_at.is_some() {
        return Err("that file is kept on another machine".into());
    }
    if expected.is_some_and(|sha| !sha.eq_ignore_ascii_case(&meta.sha256)) {
        return Err("the bytes kept for that revision are not the ones it names".into());
    }
    let (_, size) = crate::visual_render::kept_file(&stores.uploads, &meta.path)?;
    Ok(DeliverableBytes { source: Source::Kept { uploads: stores.uploads, path: PathBuf::from(&meta.path) }, size, sha256: Some(meta.sha256.to_ascii_lowercase()) })
}

/// The file on its machine as a deliverable's bytes, read as the member's
/// own read of it: it may change under its reader, so it is named by no
/// hash.
async fn live_node_file(way: &crate::way_in::WayIn, record: &Record, machines: &Machines, node: &NodeId, place: Option<&PlaceId>, path: &str) -> Result<DeliverableBytes, String> {
    let files = way.files.get().ok_or("this hub reads no files yet")?.clone();
    let pieces = NodePieces { files, record: record.clone(), machines: machines.clone(), node: Some(node.clone()), place: place.cloned(), project: None, thread: None, path: path.to_owned() };
    let (source, size, _, _) = node_source(pieces).await?;
    Ok(DeliverableBytes { source, size, sha256: None })
}

/// A deliverable's bytes at `revision` (its head, or a pinned one), or
/// with none its source's as they are. A revision kept as an attachment is
/// read there, by its hash; the head of a file on a machine is the file
/// there now; an inline patch (an accepted proposal, or one still under
/// review) is replayed on the bytes it was made against and checked
/// against its hash ([`crate::deliverables::materialized`]); an older
/// snapshot on a machine is not streamed. What a machine holds, or is made
/// from a file there, only from one of `machines`.
pub(crate) async fn deliverable_bytes(way: &crate::way_in::WayIn, record: &Record, deliverable: &Deliverable, revision: Option<&RevisionInfo>, machines: &Machines) -> Result<DeliverableBytes, String> {
    match deliverable_read(deliverable, revision)? {
        // A provider's synced copy let go of (its account disconnected):
        // pulled again, never shown as lost.
        DeliverableRead::Kept { attachment, expected } if matches!(deliverable.source, DeliverableSource::Provider { .. }) => kept_attachment(way, attachment, expected).map_err(|why| match &deliverable.source {
            DeliverableSource::Provider { provider, .. } if why == NOT_KEPT => format!("the synced copy was removed: {}", crate::deliverable_providers::no_copy_hint(provider)),
            _ => why,
        }),
        DeliverableRead::Kept { attachment, expected } => kept_attachment(way, attachment, expected),
        DeliverableRead::Node { node, place, path } => live_node_file(way, record, machines, node, place, path).await,
        DeliverableRead::Replayed(revision) => {
            if let DeliverableSource::Node { node, .. } = &deliverable.source {
                machines.allow(node)?;
            }
            inline_patch_bytes(way, record, deliverable, revision).await
        }
    }
}

/// Where [`deliverable_bytes`] reads a deliverable's bytes at `revision`
/// from.
#[derive(Debug)]
enum DeliverableRead<'d> {
    /// A kept file, checked against the revision's hash where there is one.
    Kept { attachment: &'d AttachmentId, expected: Option<&'d str> },
    /// The deliverable's own file on its machine, as it is now.
    Node { node: &'d NodeId, place: Option<&'d PlaceId>, path: &'d str },
    /// An inline patch's revision, replayed.
    Replayed(&'d RevisionInfo),
}

/// Where a deliverable's bytes at `revision` are read from, or why they
/// are not: see [`deliverable_bytes`].
fn deliverable_read<'d>(deliverable: &'d Deliverable, revision: Option<&'d RevisionInfo>) -> Result<DeliverableRead<'d>, String> {
    let is_head = revision.is_some_and(|r| deliverable.head_revision.as_ref() == Some(&r.id));
    match revision {
        None => match &deliverable.source {
            DeliverableSource::Artifact { attachment } => Ok(DeliverableRead::Kept { attachment, expected: None }),
            DeliverableSource::Node { node, place, path } => Ok(DeliverableRead::Node { node, place: place.as_ref(), path }),
            // Nothing pulled yet: its provider's own frame shows it.
            DeliverableSource::Provider { provider, .. } => Err(crate::deliverable_providers::no_copy_hint(provider)),
        },
        Some(revision) => match &revision.content {
            Some(RevisionContentRef::Attachment { attachment }) => Ok(DeliverableRead::Kept { attachment, expected: Some(&revision.sha256) }),
            // The head of a file on a machine is that file now: only ever the
            // deliverable's own file, never one a revision names elsewhere
            // (a revision is anyone's to commit; the file saved to is the
            // deliverable's source). The record refuses such a revision
            // now; one an older record kept is never followed either.
            Some(RevisionContentRef::NodeSnapshot { node, path, snapshot_id: None }) if is_head => match &deliverable.source {
                DeliverableSource::Node { node: at, place, path: own } if at == node && own.trim() == path.trim() => Ok(DeliverableRead::Node { node: at, place: place.as_ref(), path: own }),
                _ => Err("that revision names a file other than the deliverable's own: it is not streamed".into()),
            },
            Some(RevisionContentRef::NodeSnapshot { .. }) => Err("that revision's bytes are a snapshot kept on its machine: restore it to read it".into()),
            Some(RevisionContentRef::InlinePatch { .. }) | None => Ok(DeliverableRead::Replayed(revision)),
        },
    }
}

/// An inline patch revision's bytes, made from its base's and held in
/// memory: named by the revision's hash, which they were checked against.
async fn inline_patch_bytes(way: &crate::way_in::WayIn, record: &Record, deliverable: &Deliverable, revision: &RevisionInfo) -> Result<DeliverableBytes, String> {
    let of = revision.id.clone();
    let row = record.read(move |store| store.find::<DeliverableRevision>(of.as_str())).await.map_err(|err| err.to_string())?;
    let row = match row {
        Some(row) if row.deliverable == deliverable.id => row,
        _ => return Err(format!("{} has no revision {}", deliverable.id, revision.id)),
    };
    if !matches!(row.content_ref, RevisionContentRef::InlinePatch { .. }) {
        return Err("that revision's bytes are not said".into());
    }
    let sha256 = row.sha256.to_ascii_lowercase();
    // A live ticket for the same revision holds its bytes already: shared,
    // never replayed and held twice.
    if let Some(bytes) = way.file_streams().shared_bytes(&deliverable.id, &sha256, Instant::now()) {
        return Ok(DeliverableBytes { size: bytes.len() as u64, source: Source::Bytes(bytes), sha256: Some(sha256) });
    }
    let bytes = crate::deliverables::materialized(way, record, deliverable, row).await?;
    Ok(DeliverableBytes { size: bytes.len() as u64, source: Source::Bytes(bytes.into()), sha256: Some(sha256) })
}

/// A file on a node, read as the member's own read of it.
struct NodePieces {
    files: Arc<crate::files::Files>,
    record: Record,
    machines: Machines,
    node: Option<NodeId>,
    place: Option<PlaceId>,
    project: Option<ProjectId>,
    thread: Option<ThreadId>,
    path: String,
}

impl NodePieces {
    /// One piece, and the file's size and machine as the node said them.
    async fn read(&self, offset: u64, length: u64) -> Result<(Vec<u8>, u64, Option<NodeId>), String> {
        let wanted = Wanted::File { node: self.node.clone(), place: self.place.clone(), project: self.project.clone(), path: self.path.clone(), offset, length: Some(length), thread: self.thread.clone() };
        match self.files.read_on_any_of(&self.record, wanted, &self.machines).await? {
            pill_sync::Read::Piece(piece) => {
                if let Some(error) = piece.error {
                    return Err(error);
                }
                let bytes = match (piece.base64, piece.text) {
                    (Some(base64), _) => crate::pictures::base64_decode(&base64).map_err(|_| "the machine sent bytes that are not base64".to_owned())?,
                    (None, Some(text)) => text.into_bytes(),
                    (None, None) => Vec::new(),
                };
                Ok((bytes, piece.size, piece.node))
            }
            pill_sync::Read::Page(_) => Err("that is a folder, not a file".into()),
        }
    }
}

impl PieceReader for NodePieces {
    fn piece(&self, offset: u64, length: u64) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + '_>> {
        Box::pin(async move { self.read(offset, length).await.map(|(bytes, _, _)| bytes) })
    }
}

/// A node file's ticket: its first byte read, to know it is there, its
/// size, and the machine that has it; its later pieces are read there.
async fn node_source(mut pieces: NodePieces) -> Result<(Source, u64, String, String), String> {
    if pieces.path.trim().is_empty() {
        return Err("name the file's `path`".into());
    }
    let (_, size, node) = pieces.read(0, 1).await?;
    // Found by asking every machine (a thread with none of its own): its
    // pieces come from the one that answered.
    if pieces.node.is_none() {
        pieces.node = node;
    }
    let name = name_of(&pieces.path);
    let media_type = media_type_of(&name).to_owned();
    Ok((Source::Node(Arc::new(pieces)), size, media_type, name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// A file on a "node" held in memory, read in pieces of at most `most`.
    struct Memory {
        bytes: Vec<u8>,
        most: u64,
        asked: Mutex<Vec<(u64, u64)>>,
    }

    impl PieceReader for Memory {
        fn piece(&self, offset: u64, length: u64) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + '_>> {
            self.asked.lock().unwrap().push((offset, length));
            let from = (offset as usize).min(self.bytes.len());
            let to = (offset + length.min(self.most)).min(self.bytes.len() as u64) as usize;
            let piece = self.bytes[from..to].to_vec();
            Box::pin(async move { Ok(piece) })
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-file-stream-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn grant(source: Source, size: u64, media_type: &str, name: &str, disposition: Disposition) -> Grant {
        let now = Instant::now();
        Grant { source, size, media_type: media_type.into(), name: name.into(), disposition, etag: None, immutable: false, made: now, expires: now + TTL, shared: None }
    }

    fn bytes(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 % 251) as u8).collect()
    }

    /// What `streams` answers `request`: its head (lower case) and its
    /// body's bytes.
    async fn asked(streams: &FileStream, request: &str) -> (String, Vec<u8>) {
        asked_from(streams, Some(IpAddr::from([127, 0, 0, 1])), request).await
    }

    /// What `streams` answers `request` from `peer`.
    async fn asked_from(streams: &FileStream, peer: Option<IpAddr>, request: &str) -> (String, Vec<u8>) {
        let (mut client, mut server) = tokio::io::duplex(8 << 20);
        let head = crate::front::parse_head(request.as_bytes()).unwrap();
        streams.serve(&head, peer, &mut server).await;
        drop(server);
        let mut all = Vec::new();
        client.read_to_end(&mut all).await.unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8(all[..end].to_vec()).unwrap().to_ascii_lowercase(), all[end + 4..].to_vec())
    }

    fn get(method: &str, ticket: &str, extra: &str) -> String {
        format!("{method} {PATH_PREFIX}{ticket} HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\n{extra}\r\n")
    }

    fn has(head: &str, line: &str) -> bool {
        head.split("\r\n").any(|l| l == line)
    }

    fn kept(dir: &Path, name: &str, body: &[u8]) -> Source {
        let uploads = dir.join("uploads");
        std::fs::create_dir_all(uploads.join("ab")).unwrap();
        let path = uploads.join("ab").join(name);
        std::fs::write(&path, body).unwrap();
        Source::Kept { uploads, path }
    }

    #[test]
    fn a_range_is_read_as_rfc_9110_says_one_byte_range_is() {
        let size = 1000;
        assert_eq!(parse_range(None, size), Asked::Whole);
        assert_eq!(parse_range(Some("bytes=0-99"), size), Asked::Part { start: 0, end: 99 });
        assert_eq!(parse_range(Some("bytes=100-"), size), Asked::Part { start: 100, end: 999 });
        assert_eq!(parse_range(Some("bytes=-50"), size), Asked::Part { start: 950, end: 999 });
        assert_eq!(parse_range(Some("Bytes = 10-20 "), size), Asked::Part { start: 10, end: 20 });
        assert_eq!(parse_range(Some("bytes=-5000"), size), Asked::Part { start: 0, end: 999 }, "a suffix longer than the file: all of it");
        assert_eq!(parse_range(Some("bytes=990-5000"), size), Asked::Part { start: 990, end: 999 }, "an end past the file's: its last byte");
        assert_eq!(parse_range(Some("bytes=999-999"), size), Asked::Part { start: 999, end: 999 });
        for bad in ["bytes=1000-", "bytes=1000-1001", "bytes=20-10", "bytes=-0", "bytes=-", "bytes=a-b", "bytes=1-x", "bytes=+1-2", "bytes", "bytes=5"] {
            assert_eq!(parse_range(Some(bad), size), Asked::Unsatisfiable, "{bad}");
        }
        // Another unit, or several ranges: the whole file (ignored, as RFC
        // 9110 lets a server).
        assert_eq!(parse_range(Some("items=0-1"), size), Asked::Whole);
        assert_eq!(parse_range(Some("bytes=0-1,5-6"), size), Asked::Whole);
        // An empty file has no byte to range over.
        assert_eq!(parse_range(Some("bytes=0-"), 0), Asked::Unsatisfiable);
        assert_eq!(parse_range(None, 0), Asked::Whole);
    }

    #[test]
    fn a_ticket_is_256_random_bits_and_only_that_shape_is_looked_up() {
        let (a, b) = (new_ticket().unwrap(), new_ticket().unwrap());
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
        assert!(ticket_shape_ok(&a));
        assert!(ticket_shape_ok(&"A_-z".repeat(8)));
        for bad in ["", "short", &"a".repeat(31), &"a".repeat(129), &format!("{}%2e", "a".repeat(40)), &format!("{}/x", "a".repeat(40)), &format!("{}.", "a".repeat(40))] {
            assert!(!ticket_shape_ok(bad), "{bad}");
        }
    }

    #[test]
    fn a_ticket_runs_out_is_renewed_as_it_is_used_and_never_past_its_cap() {
        let streams = FileStream::default();
        let start = Instant::now();
        let made = |at: Instant| Grant { made: at, expires: at + TTL, ..grant(Source::Node(Arc::new(Memory { bytes: vec![], most: 1, asked: Mutex::default() })), 0, "text/plain", "a", Disposition::Inline) };
        let ticket = streams.keep(made(start), start).unwrap();
        // Used inside its time: renewed from then.
        let (used, _) = streams.used(&ticket, start + TTL - Duration::from_secs(1)).expect("still there");
        assert_eq!(used.expires, start + TTL - Duration::from_secs(1) + TTL);
        // Kept in use, never past its cap.
        let mut at = start;
        while at < start + HARD_CAP - TTL {
            at += Duration::from_secs(60);
            assert!(streams.used(&ticket, at).is_some(), "used every minute");
        }
        let (late, _) = streams.used(&ticket, start + HARD_CAP - Duration::from_secs(1)).expect("just inside its cap");
        assert_eq!(late.expires, start + HARD_CAP);
        assert!(streams.used(&ticket, start + HARD_CAP).is_none(), "past its cap");
        assert!(streams.is_empty(), "dropped once it ran out");
        // Not used in time: gone.
        let ticket = streams.keep(made(start), start).unwrap();
        assert!(streams.used(&ticket, start + TTL).is_none());
        assert!(streams.used("not-a-ticket", start).is_none());
    }

    #[test]
    fn at_most_so_many_tickets_are_held_the_expired_dropped_first_then_the_oldest() {
        let streams = FileStream::default();
        let start = Instant::now();
        let reader: Arc<dyn PieceReader> = Arc::new(Memory { bytes: vec![], most: 1, asked: Mutex::default() });
        let made_at = |at: Instant| Grant { source: Source::Node(reader.clone()), size: 0, media_type: "text/plain".into(), name: "a".into(), disposition: Disposition::Inline, etag: None, immutable: false, made: at, expires: at + TTL, shared: None };
        let first = streams.keep(made_at(start), start).unwrap();
        let mut rest = Vec::new();
        for n in 1..MOST {
            rest.push(streams.keep(made_at(start + Duration::from_millis(n as u64)), start).unwrap());
        }
        assert_eq!(streams.len(), MOST);
        // Full: the oldest goes.
        let newer = streams.keep(made_at(start + Duration::from_secs(1)), start + Duration::from_secs(1)).unwrap();
        assert_eq!(streams.len(), MOST);
        assert!(streams.used(&first, start + Duration::from_secs(1)).is_none(), "the oldest went");
        assert!(streams.used(&rest[0], start + Duration::from_secs(1)).is_some(), "the next oldest stays");
        assert!(streams.used(&newer, start + Duration::from_secs(1)).is_some());
        // Full once they all ran out: every one goes, not only the oldest.
        let late = start + TTL + Duration::from_secs(30);
        let last = streams.keep(made_at(late), late).unwrap();
        assert_eq!(streams.len(), 1, "only the new one stays");
        assert!(streams.used(&last, late).is_some());
    }

    #[test]
    fn expired_tickets_go_whenever_one_is_kept_with_their_bytes() {
        let streams = FileStream::default();
        let start = Instant::now();
        let made: Arc<[u8]> = vec![7u8; 4096].into();
        let old = streams.keep(Grant { made: start, expires: start + TTL, ..grant(Source::Bytes(made.clone()), 4096, "application/octet-stream", "a", Disposition::Inline) }, start).unwrap();
        assert_eq!(streams.bytes_held_now(), 4096);
        // Far from full: the expired one goes all the same, and its bytes.
        let late = start + TTL + Duration::from_secs(1);
        let fresh = streams.keep(Grant { made: late, expires: late + TTL, ..grant(Source::Kept { uploads: PathBuf::from("/nowhere"), path: PathBuf::from("/nowhere/a") }, 0, "text/plain", "b", Disposition::Inline) }, late).unwrap();
        assert_eq!((streams.len(), streams.bytes_held_now()), (1, 0));
        assert!(streams.used(&old, late).is_none() && streams.used(&fresh, late).is_some());
        assert_eq!(Arc::strong_count(&made), 1, "nothing holds the expired ticket's bytes");
    }

    #[test]
    fn bytes_made_in_memory_are_held_within_their_bound_shared_by_revision_the_oldest_let_go() {
        let streams = FileStream::default();
        let start = Instant::now();
        let deliverable: DeliverableId = pill_proto::IdGen::new().id(1);
        let chunk = (BYTES_HELD_MOST / 3 + 1) as usize;
        let keep = |bytes: &Arc<[u8]>, sha: &str, at: Instant| {
            let made = Grant { made: at, expires: at + TTL, shared: Some((deliverable.clone(), sha.to_owned())), ..grant(Source::Bytes(bytes.clone()), bytes.len() as u64, "application/octet-stream", "a", Disposition::Inline) };
            streams.keep(made, at).unwrap()
        };
        let one: Arc<[u8]> = vec![1u8; chunk].into();
        let two: Arc<[u8]> = vec![2u8; chunk].into();
        let first = keep(&one, "aa", start);
        let second = keep(&two, "bb", start + Duration::from_millis(1));
        // The same revision again: its bytes shared, counted once.
        let shared = streams.shared_bytes(&deliverable, "AA", start).expect("held already");
        assert!(Arc::ptr_eq(&shared, &one));
        let again = keep(&shared, "aa", start + Duration::from_millis(2));
        assert_eq!((streams.len(), streams.bytes_held_now()), (3, 2 * chunk as u64));
        assert!(streams.shared_bytes(&pill_proto::IdGen::new().id(2), "aa", start).is_none(), "never another deliverable's");
        // A third copy would pass the bound: the oldest grant holding other
        // bytes goes (the first), its copy still held by the ticket sharing it.
        let three: Arc<[u8]> = vec![3u8; chunk].into();
        let third = keep(&three, "cc", start + Duration::from_millis(3));
        let now = start + Duration::from_millis(4);
        assert!(streams.bytes_held_now() <= BYTES_HELD_MOST, "{}", streams.bytes_held_now());
        assert!(streams.used(&third, now).is_some());
        assert!(streams.used(&first, now).is_none() && streams.used(&second, now).is_none(), "the oldest let go until it fits");
        assert!(streams.used(&again, now).is_some(), "the newer ticket sharing the first's copy stays");
        assert_eq!(streams.bytes_held_now(), 2 * chunk as u64);
        // Expired: never shared.
        assert!(streams.shared_bytes(&deliverable, "cc", start + TTL + Duration::from_secs(1)).is_none());
    }

    #[test]
    fn a_type_that_can_run_script_is_known_in_any_case_or_with_parameters() {
        for active in [
            "text/html", "TEXT/HTML; charset=utf-8", "application/xhtml+xml", "image/svg+xml", "application/javascript", "text/javascript", "text/xml", "application/xml", "application/rss+xml",
            "application/x-javascript", "text/x-javascript", "application/x-ecmascript", "text/x-ecmascript", "text/jscript", "text/livescript", "text/javascript1.5", " Text/JavaScript ; charset=utf-8",
            "text/plain; a=b, text/javascript", "text/csv; x=\"a,b\", text/html", "image/png,image/svg+xml",
        ] {
            assert!(is_active(active), "{active}");
        }
        for plain in ["image/png", "video/mp4", "audio/mpeg", "application/pdf", "text/plain; charset=utf-8", "application/json", "application/octet-stream", "text/javascript2.0", "application/wasm"] {
            assert!(!is_active(plain), "{plain}");
        }
        assert!(!is_active("text/plain; a=b, text/plain"));
        for good in ["text/plain", "text/plain; charset=utf-8", "application/vnd.ms-excel", "image/svg+xml"] {
            assert!(well_formed(good), "{good}");
        }
        for bad in ["", "text", "text/", "/plain", "text/plain/x", "text /plain", "text/pl ain", "te(xt/plain"] {
            assert!(!well_formed(bad), "{bad}");
        }
        assert_eq!(media_type_of("Clip.MP4"), "video/mp4");
        assert_eq!(media_type_of("page.html"), "text/html; charset=utf-8");
        assert_eq!(media_type_of("noext"), "application/octet-stream");
        assert_eq!(name_of("/a/b/c.txt"), "c.txt");
        assert_eq!(name_of("C:\\a\\d.png"), "d.png");
        assert_eq!(name_of("/"), "file");
    }

    #[test]
    fn a_files_name_never_ends_its_header_or_its_quotes() {
        let said = disposition_header(Disposition::Inline, "a\"b\r\nset-cookie: x=1\\/é.png");
        assert!(!said.contains('\r') && !said.contains('\n'), "{said}");
        assert_eq!(said, "inline; filename=\"a_bset-cookie: x=1___.png\"; filename*=UTF-8''a%22bset-cookie%3A%20x%3D1__%C3%A9.png");
        assert_eq!(disposition_header(Disposition::Attachment, "report.pdf"), "attachment; filename=\"report.pdf\"; filename*=UTF-8''report.pdf");
        assert_eq!(disposition_header(Disposition::Attachment, "\u{7}"), "attachment; filename=\"file\"; filename*=UTF-8''file");
    }

    #[tokio::test]
    async fn a_kept_file_is_answered_whole_by_head_and_in_ranges_byte_for_byte() {
        let dir = scratch("kept");
        let body = bytes(300_000);
        let streams = FileStream::default();
        let ticket = streams.keep(grant(kept(&dir, "clip.mp4", &body), body.len() as u64, "video/mp4", "clip.mp4", Disposition::Inline), Instant::now()).unwrap();

        let (head, got) = asked(&streams, &get("GET", &ticket, "")).await;
        assert!(head.starts_with("http/1.1 200 "), "{head}");
        assert!(has(&head, "content-length: 300000") && has(&head, "accept-ranges: bytes") && has(&head, "content-type: video/mp4"), "{head}");
        assert!(has(&head, "content-disposition: inline; filename=\"clip.mp4\"; filename*=utf-8''clip.mp4"), "{head}");
        for line in ["cache-control: private, no-store", "x-content-type-options: nosniff", "referrer-policy: no-referrer", "content-security-policy: default-src 'none'; sandbox; frame-ancestors 'self'", "access-control-allow-origin: *", "x-frame-options: sameorigin"] {
            assert!(has(&head, line), "{line}: {head}");
        }
        assert!(head.contains("access-control-expose-headers: content-length, content-range, accept-ranges, content-disposition, content-type, etag"), "{head}");
        assert!(!head.contains("access-control-allow-credentials") && !head.contains("set-cookie"), "{head}");
        assert_eq!(got, body, "byte for byte across 64 KiB pieces");

        let (head, got) = asked(&streams, &get("HEAD", &ticket, "range: bytes=0-9\r\n")).await;
        assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-length: 300000") && got.is_empty(), "a HEAD ignores a range: {head}");

        for (range, start, end) in [("bytes=0-99", 0usize, 99usize), ("bytes=100-", 100, 299_999), ("bytes=-50", 299_950, 299_999), ("bytes=65530-131080", 65_530, 131_080)] {
            let (head, got) = asked(&streams, &get("GET", &ticket, &format!("Range: {range}\r\n"))).await;
            assert!(head.starts_with("http/1.1 206 partial content"), "{range}: {head}");
            assert!(has(&head, &format!("content-range: bytes {start}-{end}/300000")), "{range}: {head}");
            assert!(has(&head, &format!("content-length: {}", end - start + 1)), "{range}: {head}");
            assert_eq!(got, &body[start..=end], "{range}");
        }

        let (head, got) = asked(&streams, &get("GET", &ticket, "range: bytes=300000-\r\n")).await;
        assert!(head.starts_with("http/1.1 416 ") && has(&head, "content-range: bytes */300000") && got.is_empty(), "{head}");

        // The file gone from its place (or swapped for a link): not found.
        let Source::Kept { path, .. } = &streams.used(&ticket, Instant::now()).unwrap().0.source else { unreachable!() };
        std::fs::remove_file(path).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("elsewhere"), path).unwrap();
        std::fs::write(dir.join("elsewhere"), &body).unwrap();
        let (head, _) = asked(&streams, &get("GET", &ticket, "")).await;
        assert!(head.starts_with("http/1.1 404 ") && has(&head, "cache-control: private, no-store"), "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_unknown_or_badly_shaped_ticket_is_not_found_and_other_methods_are_refused() {
        let streams = FileStream::default();
        for ticket in ["f".repeat(64), "short".into(), "../../etc/passwd".into(), format!("{}%00", "a".repeat(40))] {
            let (head, body) = asked(&streams, &get("GET", &ticket, "")).await;
            assert!(head.starts_with("http/1.1 404 ") && has(&head, "cache-control: private, no-store") && body.is_empty(), "{ticket}: {head}");
        }
        let (head, _) = asked(&streams, &get("POST", &"f".repeat(64), "")).await;
        assert!(head.starts_with("http/1.1 405 method not allowed") && has(&head, "allow: get, head, options"), "{head}");
        let (head, body) = asked(&streams, &get("OPTIONS", &"f".repeat(64), "access-control-request-method: GET\r\naccess-control-request-headers: range\r\n")).await;
        assert!(head.starts_with("http/1.1 204 ") && body.is_empty(), "{head}");
        for line in ["access-control-allow-origin: *", "access-control-allow-methods: get, head, options", "access-control-allow-headers: range, if-range, if-none-match, if-match", "access-control-max-age: 600"] {
            assert!(has(&head, line), "{line}: {head}");
        }
        assert!(head.contains("access-control-expose-headers: content-length, content-range, accept-ranges, content-disposition, content-type, etag"), "{head}");
        assert!(!head.contains("access-control-allow-credentials"), "{head}");
    }

    #[tokio::test]
    async fn a_file_that_can_run_script_is_always_saved_never_shown() {
        let dir = scratch("active");
        let streams = FileStream::default();
        for (name, media_type) in [("page.html", "text/html"), ("x.svg", "image/svg+xml"), ("a.js", "text/javascript"), ("p.xhtml", "application/xhtml+xml")] {
            let body = b"<script>alert(1)</script>";
            let ticket = streams.keep(grant(kept(&dir, name, body), body.len() as u64, media_type, name, Disposition::Inline), Instant::now()).unwrap();
            let (head, _) = asked(&streams, &get("GET", &ticket, "")).await;
            assert!(head.starts_with("http/1.1 200 "), "{name}: {head}");
            assert!(head.contains(&format!("\r\ncontent-disposition: attachment; filename=\"{name}\"")), "{name}: {head}");
            assert!(has(&head, "content-security-policy: default-src 'none'; sandbox; frame-ancestors 'self'") && has(&head, "x-content-type-options: nosniff"), "{name}: {head}");
            assert!(has(&head, "content-type: application/octet-stream"), "{name}: {head}");
        }
        let _ = std::fs::remove_dir_all(&dir);
        // Kept as a type that can run, by its name or by its type alone, a
        // file is sent opaque, with `nosniff`, whole, by `HEAD` and in a range,
        // so a `<script src>` on the hub's own origin never runs it.
        let dir = scratch("active-opaque");
        let body = b"alert(document.domain)";
        let size = body.len() as u64;
        let cases = [
            ("a.js", "text/javascript; charset=utf-8"),
            ("a.mjs", "text/javascript"),
            ("a.cjs", "application/javascript"),
            ("legacy.js", "application/x-javascript"),
            ("page.htm", "text/html"),
            ("feed.xml", "application/xml"),
            // Its name can run, whatever type it was kept with.
            ("named.js", "text/plain; charset=utf-8"),
            ("named.html", "image/png"),
            ("named.svg", "application/octet-stream"),
            // Its type can run, whatever it is named.
            ("blob", "text/javascript"),
            ("notes.txt", "text/x-javascript"),
            ("shot.png", "image/svg+xml"),
            // More than one type, which Fetch splits at `,` (the last
            // winning, quotes or not), or none well formed.
            ("notes.txt", "text/plain; a=b, text/javascript"),
            ("d.csv", "text/csv; x=\"a,b\", text/html"),
            ("notes.txt", "text/plain; a=b, text/plain"),
            ("notes.txt", "not-a-mime"),
            ("notes.txt", "text/plain/x"),
            ("notes.txt", ""),
            // A type that runs once its control characters are dropped on
            // the wire is judged as it is sent.
            ("notes.txt", "text/java\x00script"),
            // Its name, in any case, by its last extension.
            ("PAGE.HTM", "text/plain"),
            ("app.min.js", "text/plain"),
        ];
        for (i, (name, media_type)) in cases.into_iter().enumerate() {
            let source = kept(&dir, &format!("{i}-{name}"), body);
            for disposition in [Disposition::Inline, Disposition::Attachment] {
                let ticket = streams.keep(grant(source.clone(), size, media_type, name, disposition), Instant::now()).unwrap();
                for (method, extra, status) in [("GET", "", "200"), ("HEAD", "", "200"), ("GET", "range: bytes=0-4\r\n", "206")] {
                    let (head, got) = asked(&streams, &get(method, &ticket, extra)).await;
                    let case = format!("{name} as {media_type}, {method} {extra:?}");
                    assert!(head.starts_with(&format!("http/1.1 {status} ")), "{case}: {head}");
                    assert!(has(&head, "content-type: application/octet-stream") && has(&head, "x-content-type-options: nosniff"), "{case}: {head}");
                    assert!(!head.contains("javascript") && !head.contains("text/html") && !head.contains("svg+xml") && !head.contains("application/xml"), "{case}: {head}");
                    assert!(head.contains("\r\ncontent-disposition: attachment; filename="), "{case}: {head}");
                    let want: &[u8] = match (method, status) {
                        ("HEAD", _) => b"",
                        (_, "206") => &body[..5],
                        _ => body,
                    };
                    assert_eq!(got, want, "{case}");
                }
            }
        }
        // A plain type keeps its own, shown when asked to be.
        for (name, media_type) in [("shot.png", "image/png"), ("notes.txt", "text/plain; charset=utf-8"), ("data.json", "application/json"), ("q3.pdf", "application/pdf"), ("x.js.txt", "text/plain; charset=utf-8")] {
            let ticket = streams.keep(grant(kept(&dir, name, body), size, media_type, name, Disposition::Inline), Instant::now()).unwrap();
            let (head, _) = asked(&streams, &get("GET", &ticket, "")).await;
            assert!(has(&head, &format!("content-type: {media_type}")) && has(&head, "x-content-type-options: nosniff"), "{name}: {head}");
            assert!(head.contains(&format!("\r\ncontent-disposition: inline; filename=\"{name}\"")), "{name}: {head}");
        }
        // Asked to be saved: saved, whatever its type.
        let ticket = streams.keep(grant(kept(&dir, "shot.png", b"png"), 3, "image/png", "shot.png", Disposition::Attachment), Instant::now()).unwrap();
        let (head, _) = asked(&streams, &get("GET", &ticket, "")).await;
        assert!(head.contains("\r\ncontent-disposition: attachment; filename=\"shot.png\""), "{head}");
        let _ = std::fs::remove_dir_all(&dir);
        // A node's file is judged the same: script is sent opaque and saved,
        // whole, by `HEAD` and in a range.
        let body = b"alert(document.domain)".to_vec();
        for (name, media_type) in [("app.js", "text/javascript"), ("page.html", media_type_of("page.html")), ("notes.txt", "text/plain; a=b, text/javascript")] {
            let reader = Arc::new(Memory { bytes: body.clone(), most: NODE_PIECE, asked: Mutex::default() });
            let ticket = streams.keep(grant(Source::Node(reader), body.len() as u64, media_type, name, Disposition::Inline), Instant::now()).unwrap();
            for (method, extra, status) in [("GET", "", "200"), ("HEAD", "", "200"), ("GET", "range: bytes=0-4\r\n", "206")] {
                let (head, got) = asked(&streams, &get(method, &ticket, extra)).await;
                let case = format!("node {name} as {media_type}, {method} {extra:?}");
                assert!(head.starts_with(&format!("http/1.1 {status} ")), "{case}: {head}");
                assert!(has(&head, "content-type: application/octet-stream") && has(&head, "x-content-type-options: nosniff"), "{case}: {head}");
                assert!(head.contains(&format!("\r\ncontent-disposition: attachment; filename=\"{name}\"")), "{case}: {head}");
                let want: &[u8] = match (method, status) {
                    ("HEAD", _) => b"",
                    (_, "206") => &body[..5],
                    _ => &body,
                };
                assert_eq!(got, want, "{case}");
            }
        }
    }

    #[tokio::test]
    async fn a_nodes_file_streams_in_pieces_across_their_edges_byte_for_byte() {
        let body = bytes(3 * (1 << 20) + 12_345);
        let reader = Arc::new(Memory { bytes: body.clone(), most: NODE_PIECE, asked: Mutex::default() });
        let streams = FileStream::default();
        let ticket = streams.keep(grant(Source::Node(reader.clone()), body.len() as u64, "video/mp4", "clip.mp4", Disposition::Inline), Instant::now()).unwrap();
        let (head, got) = asked(&streams, &get("GET", &ticket, "")).await;
        assert!(head.starts_with("http/1.1 200 ") && has(&head, &format!("content-length: {}", body.len())), "{head}");
        assert_eq!(got.len(), body.len());
        assert!(got == body, "byte for byte");
        let asked_for = reader.asked.lock().unwrap().clone();
        assert_eq!(asked_for.len(), 4, "1 MiB at a time: {asked_for:?}");
        assert!(asked_for.iter().all(|(_, length)| *length <= NODE_PIECE), "{asked_for:?}");

        let (start, end) = (NODE_PIECE as usize - 10, 2 * NODE_PIECE as usize + 10);
        let (head, got) = asked(&streams, &get("GET", &ticket, &format!("range: bytes={start}-{end}\r\n"))).await;
        assert!(head.starts_with("http/1.1 206 ") && has(&head, &format!("content-range: bytes {start}-{end}/{}", body.len())), "{head}");
        assert!(got == body[start..=end], "a range across two pieces' edges");

        // A node that gives less than it should: the answer is cut short,
        // never padded or made up.
        let short = Arc::new(Memory { bytes: body[..1000].to_vec(), most: 300, asked: Mutex::default() });
        let ticket = streams.keep(grant(Source::Node(short), body.len() as u64, "video/mp4", "clip.mp4", Disposition::Inline), Instant::now()).unwrap();
        let (head, got) = asked(&streams, &get("GET", &ticket, "")).await;
        assert!(head.starts_with("http/1.1 200 "), "{head}");
        assert_eq!(got, &body[..1000]);
        // One with nothing from the start: a 502, before anything is said.
        let gone = Arc::new(Memory { bytes: Vec::new(), most: 300, asked: Mutex::default() });
        let ticket = streams.keep(grant(Source::Node(gone), 10, "text/plain", "a.txt", Disposition::Inline), Instant::now()).unwrap();
        let (head, _) = asked(&streams, &get("GET", &ticket, "")).await;
        assert!(head.starts_with("http/1.1 502 ") && has(&head, "cache-control: private, no-store"), "{head}");
    }

    /// Says every header each answer of the address says, whatever its
    /// status, and CORS when `cors`.
    fn says_every_header(head: &str, cors: bool) {
        for line in ["cache-control: private, no-store", "referrer-policy: no-referrer", "content-security-policy: default-src 'none'; sandbox; frame-ancestors 'self'", "x-content-type-options: nosniff", "x-frame-options: sameorigin"] {
            assert!(has(head, line), "{line}: {head}");
        }
        assert_eq!(head.split("\r\n").filter(|l| l.starts_with("content-security-policy:")).count(), 1, "one policy alone: {head}");
        assert_eq!(has(head, "access-control-allow-origin: *"), cors, "{head}");
        assert_eq!(head.contains("access-control-expose-headers: content-length, content-range, accept-ranges, content-disposition, content-type, etag"), cors, "{head}");
        assert!(!head.contains("access-control-allow-credentials"), "{head}");
    }

    /// SEC-3A L-1: `100.64.0.0/10` is carrier-grade NAT's as well.
    #[test]
    fn an_address_of_the_tailnets_that_came_in_elsewhere_is_nobody_known() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        for peer in ["100.64.0.9", "fd7a:115c:a1e0::9", "::ffff:100.64.0.9"] {
            for local in [Some("192.168.1.4"), Some("127.0.0.1"), None] {
                assert_eq!(peer_taken_on(ip(peer), local.map(ip)), None, "{peer} on {local:?}");
            }
        }
        for peer in ["127.0.0.1", "::1", "192.168.1.9"] {
            assert_eq!(peer_taken_on(ip(peer), Some(ip("192.168.1.4"))), Some(ip(peer)), "weighed by its address, as ever");
        }
    }

    #[test]
    fn only_this_machine_and_the_tailnet_are_answered() {
        for ok in ["127.0.0.1", "127.8.9.10", "::1", "::ffff:127.0.0.1", "100.64.0.1", "100.100.100.100", "100.127.255.254", "fd7a:115c:a1e0::1", "fd7a:115c:a1e0:ab12::42", "::ffff:100.64.0.1"] {
            assert!(allowed_peer(ok.parse().unwrap()), "{ok}");
        }
        for no in ["100.63.255.255", "100.128.0.0", "192.168.1.2", "10.0.0.2", "172.16.0.2", "169.254.1.1", "fd12::1", "fd7a:115c:a1e1::1", "fe80::1", "203.0.113.5", "2001:db8::1", "0.0.0.0", "::", "::ffff:192.168.1.2"] {
            assert!(!allowed_peer(no.parse().unwrap()), "{no}");
        }
    }

    #[tokio::test]
    async fn a_peer_off_this_machine_and_the_tailnet_gets_not_found_and_keeps_no_ticket_alive() {
        let dir = scratch("peer");
        let streams = FileStream::default();
        let body = bytes(1000);
        let made = Instant::now();
        let ticket = streams.keep(grant(kept(&dir, "clip.mp4", &body), 1000, "video/mp4", "clip.mp4", Disposition::Inline), made).unwrap();
        let expires = || streams.held().get(&ticket).map(|grant| grant.expires);
        let before = expires().unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        for peer in [Some("192.168.1.2"), Some("10.0.0.2"), Some("fd12::1"), Some("203.0.113.5"), Some("::ffff:192.168.1.2"), None] {
            let peer = peer.map(|p| p.parse::<IpAddr>().unwrap());
            for (method, extra) in [("GET", ""), ("GET", "range: bytes=0-9\r\n"), ("HEAD", ""), ("OPTIONS", "access-control-request-method: GET\r\n"), ("POST", "")] {
                let (head, got) = asked_from(&streams, peer, &get(method, &ticket, extra)).await;
                assert!(head.starts_with("http/1.1 404 not found"), "{peer:?} {method}: {head}");
                says_every_header(&head, false);
                assert!(!head.contains("access-control-") && !head.contains("content-disposition") && got.is_empty(), "{peer:?} {method}: {head}");
            }
        }
        assert_eq!(expires(), Some(before), "never looked up, so never renewed");
        // The same ticket, from the tailnet: answered.
        let (head, got) = asked_from(&streams, Some("100.101.102.103".parse().unwrap()), &get("GET", &ticket, "")).await;
        assert!(head.starts_with("http/1.1 200 ") && got == body, "{head}");
        assert!(expires().unwrap() > before, "used, so renewed");
        let (head, got) = asked_from(&streams, Some("fd7a:115c:a1e0::9".parse().unwrap()), &get("GET", &ticket, "range: bytes=10-19\r\n")).await;
        assert!(head.starts_with("http/1.1 206 ") && got == body[10..20], "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn every_answer_says_the_same_headers_whatever_its_status() {
        let dir = scratch("every");
        let streams = FileStream::default();
        let ticket = streams.keep(grant(kept(&dir, "a.png", b"0123456789"), 10, "image/png", "a.png", Disposition::Inline), Instant::now()).unwrap();
        let gone = Arc::new(Memory { bytes: Vec::new(), most: 1, asked: Mutex::default() });
        let dead = streams.keep(grant(Source::Node(gone), 10, "text/plain", "a.txt", Disposition::Inline), Instant::now()).unwrap();
        let cases = [
            (get("GET", &ticket, ""), "http/1.1 200 "),
            (get("GET", &ticket, "range: bytes=2-3\r\n"), "http/1.1 206 "),
            (get("GET", &ticket, "range: bytes=50-\r\n"), "http/1.1 416 range not satisfiable"),
            (get("OPTIONS", &ticket, ""), "http/1.1 204 "),
            (get("PUT", &ticket, ""), "http/1.1 405 "),
            (get("GET", &"e".repeat(64), ""), "http/1.1 404 "),
            (get("GET", &dead, ""), "http/1.1 502 "),
        ];
        for (request, status) in cases {
            let (head, _) = asked(&streams, &request).await;
            assert!(head.starts_with(status), "{status}: {head}");
            says_every_header(&head, true);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A node whose pieces from `stalls_from` on never come: what it was
    /// asked is said on `asked`.
    struct Stalls {
        bytes: Vec<u8>,
        stalls_from: u64,
        asked: tokio::sync::mpsc::UnboundedSender<u64>,
    }

    impl PieceReader for Stalls {
        fn piece(&self, offset: u64, length: u64) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + '_>> {
            let _ = self.asked.send(offset);
            if offset >= self.stalls_from {
                return Box::pin(std::future::pending());
            }
            let to = (offset + length).min(self.bytes.len() as u64) as usize;
            let piece = self.bytes[offset as usize..to].to_vec();
            Box::pin(async move { Ok(piece) })
        }
    }

    /// `request` answered on a task of its own, over a pipe of `room`
    /// bytes: the task, and the screen's end.
    fn serving(streams: &Arc<FileStream>, request: &str, room: usize) -> (tokio::task::JoinHandle<()>, tokio::io::DuplexStream) {
        let (client, mut server) = tokio::io::duplex(room);
        let head = crate::front::parse_head(request.as_bytes()).unwrap();
        let streams = streams.clone();
        let task = tokio::spawn(async move {
            streams.serve(&head, Some(IpAddr::from([127, 0, 0, 1])), &mut server).await;
        });
        (task, client)
    }

    /// Everything the screen's end got: its head (lower case) and body.
    async fn read_all(mut client: tokio::io::DuplexStream) -> (String, Vec<u8>) {
        let mut all = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), client.read_to_end(&mut all)).await.expect("the answer ends").unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("a head");
        (String::from_utf8(all[..end].to_vec()).unwrap().to_ascii_lowercase(), all[end + 4..].to_vec())
    }

    /// A node whose pieces past the first come once they are let through.
    struct Slow {
        bytes: Vec<u8>,
        open: tokio::sync::watch::Receiver<bool>,
    }

    impl PieceReader for Slow {
        fn piece(&self, offset: u64, length: u64) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + '_>> {
            let mut open = self.open.clone();
            let to = (offset + length).min(self.bytes.len() as u64) as usize;
            let piece = self.bytes[offset as usize..to].to_vec();
            Box::pin(async move {
                if offset > 0 {
                    let _ = open.wait_for(|open| *open).await;
                }
                Ok(piece)
            })
        }
    }

    /// SEC-3A H-3: connections kept open that ask nothing gave up no place, so
    /// enough of them kept every screen from the app. They give way now; a
    /// download, whose ticket says whose it is, is never cut for another, and
    /// takes no place.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_idle_connection_gives_its_place_up_and_a_download_is_never_cut() {
        use crate::knocks::{Clock, Knocks, Room, GRACE};
        let streams = FileStream::new();
        let (let_through, open) = tokio::sync::watch::channel(false);
        let body = bytes(NODE_PIECE as usize + 1000);
        let ticket = streams.keep(grant(Source::Node(Arc::new(Slow { bytes: body.clone(), open })), body.len() as u64, "application/zip", "a.zip", Disposition::Attachment), Instant::now()).unwrap();
        let front = Arc::new(crate::front::Front { app: None, version: "0.0.0".into(), fleet: None, ids: crate::front::HubIds::default(), streams: Some(streams.clone()), gzipped: crate::front::GzipCache::default(), remote_mcp_oauth: None });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        // Its clock stands still but where it is moved on: a slow machine
        // makes no connection old.
        let clock = Clock::stopped();
        let knocks = Knocks::new("tests", Room { each: 2, elsewhere: 2, here: 2 }).on(&clock);
        let accepting = tokio::spawn(async move {
            loop {
                let (stream, peer) = listener.accept().await.unwrap();
                let Some(knock) = knocks.enter(peer.ip()) else { continue };
                let front = front.clone();
                tokio::spawn(async move { front.serve(stream, Some(knock)).await });
            }
        });
        // One request sent, and the start of its answer: none where it was
        // turned away.
        let ask = |request: String| async move {
            let mut stream = tokio::net::TcpStream::connect(at).await.unwrap();
            let _ = stream.write_all(request.as_bytes()).await;
            let mut said = vec![0u8; 4096];
            let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut said)).await.expect("answered, or closed").unwrap_or(0);
            said.truncate(n);
            (stream, said)
        };
        let idle = || ask("GET /pill.json HTTP/1.1\r\nhost: hub\r\n\r\n".into());

        let (mut download, mut got) = ask(get("GET", &ticket, "")).await;
        assert!(got.starts_with(b"HTTP/1.1 200 "), "{}", String::from_utf8_lossy(&got));
        let (mut first, said) = idle().await;
        assert!(said.starts_with(b"HTTP/1.1 200 "), "the download takes no place");
        let (_second, said) = idle().await;
        assert!(said.starts_with(b"HTTP/1.1 200 "));
        assert!(idle().await.1.is_empty(), "both places are taken, and young");
        clock.pass(GRACE);
        assert!(idle().await.1.starts_with(b"HTTP/1.1 200 "), "the idle ones keep nobody out");
        // What was left of its answer (its body may come after its head),
        // then its end: closed, or cut.
        let _ = tokio::time::timeout(Duration::from_secs(5), first.read_to_end(&mut Vec::new())).await.expect("the first idle one is closed");

        let_through.send(true).unwrap();
        tokio::time::timeout(Duration::from_secs(10), download.read_to_end(&mut got)).await.expect("the download ends").unwrap();
        assert!(got.ends_with(&body), "whole, though it began before any that was cut");
        accepting.abort();
    }

    #[tokio::test]
    async fn a_clear_drops_every_ticket_and_one_made_after_it_is_answered() {
        let dir = scratch("clear");
        let streams = FileStream::default();
        let body = bytes(1000);
        let tickets: Vec<String> = (0..3).map(|n| streams.keep(grant(kept(&dir, &format!("{n}.png"), &body), 1000, "image/png", "a.png", Disposition::Inline), Instant::now()).unwrap()).collect();
        assert_eq!(streams.len(), 3);
        streams.clear();
        assert!(streams.is_empty(), "every ticket goes");
        for ticket in &tickets {
            let (head, got) = asked(&streams, &get("GET", ticket, "")).await;
            assert!(head.starts_with("http/1.1 404 ") && got.is_empty(), "{head}");
        }
        // Cleared twice: still nothing, and the tickets made later are kept.
        streams.clear();
        let after = streams.keep(grant(kept(&dir, "after.png", &body), 1000, "image/png", "a.png", Disposition::Inline), Instant::now()).unwrap();
        let (head, got) = asked(&streams, &get("GET", &after, "")).await;
        assert!(head.starts_with("http/1.1 200 ") && got == body, "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A clear between a ticket looked up and its read watching is never
    /// missed: the watch is taken under the tickets' lock, from the count
    /// it was then.
    #[test]
    fn a_clear_after_a_ticket_is_looked_up_is_seen_by_its_read() {
        let streams = FileStream::default();
        let reader: Arc<dyn PieceReader> = Arc::new(Memory { bytes: vec![], most: 1, asked: Mutex::default() });
        let ticket = streams.keep(grant(Source::Node(reader), 0, "text/plain", "a", Disposition::Inline), Instant::now()).unwrap();
        let (_, cleared) = streams.used(&ticket, Instant::now()).unwrap();
        assert!(!cleared.has_changed().unwrap(), "nothing cleared since it was looked up");
        streams.clear();
        assert!(cleared.has_changed().unwrap(), "the clear after it is seen");
        assert!(streams.used(&ticket, Instant::now()).is_none());
    }

    /// A ticket being made when the tickets are cleared (its file still
    /// looked for) is never kept; one made from after the clear is.
    #[test]
    fn a_ticket_being_made_when_the_tickets_are_cleared_is_refused() {
        let streams = FileStream::default();
        let reader: Arc<dyn PieceReader> = Arc::new(Memory { bytes: vec![], most: 1, asked: Mutex::default() });
        let before = streams.generation();
        streams.clear();
        let refused = streams.keep_if_unchanged(grant(Source::Node(reader.clone()), 0, "text/plain", "a", Disposition::Inline), Instant::now(), before);
        assert_eq!(refused, Err("access changed while preparing the file: try again".to_string()));
        assert!(streams.is_empty(), "nothing kept");
        let after = streams.generation();
        assert_ne!(after, before);
        let ticket = streams.keep_if_unchanged(grant(Source::Node(reader), 0, "text/plain", "a", Disposition::Inline), Instant::now(), after).unwrap();
        assert!(streams.used(&ticket, Instant::now()).is_some(), "a ticket made after the clear is kept");
    }

    #[tokio::test]
    async fn a_clear_stops_a_nodes_file_being_read_before_or_after_its_head() {
        // Mid-answer: its first piece went out, the next never comes; the
        // clear cuts it off there, never padded, and the read ends.
        let body = bytes(3 * NODE_PIECE as usize);
        let (asked_tx, mut asked_rx) = tokio::sync::mpsc::unbounded_channel();
        let streams = FileStream::new();
        let reader = Arc::new(Stalls { bytes: body.clone(), stalls_from: NODE_PIECE, asked: asked_tx });
        let ticket = streams.keep(grant(Source::Node(reader), body.len() as u64, "video/mp4", "clip.mp4", Disposition::Inline), Instant::now()).unwrap();
        let (task, client) = serving(&streams, &get("GET", &ticket, ""), 8 << 20);
        assert_eq!(asked_rx.recv().await, Some(0));
        assert_eq!(asked_rx.recv().await, Some(NODE_PIECE), "the second piece asked for, and stalled");
        streams.clear();
        tokio::time::timeout(Duration::from_secs(5), task).await.expect("the read stops at once").unwrap();
        let (head, got) = read_all(client).await;
        assert!(head.starts_with("http/1.1 200 ") && has(&head, &format!("content-length: {}", body.len())), "{head}");
        assert!(got == body[..NODE_PIECE as usize], "cut off after the first piece, never padded");
        assert!(streams.is_empty());

        // Before its head: its first piece never comes; not found.
        let (asked_tx, mut asked_rx) = tokio::sync::mpsc::unbounded_channel();
        let reader = Arc::new(Stalls { bytes: body.clone(), stalls_from: 0, asked: asked_tx });
        let ticket = streams.keep(grant(Source::Node(reader), body.len() as u64, "video/mp4", "clip.mp4", Disposition::Inline), Instant::now()).unwrap();
        let (task, client) = serving(&streams, &get("GET", &ticket, ""), 8 << 20);
        assert_eq!(asked_rx.recv().await, Some(0), "the first piece asked for, and stalled");
        streams.clear();
        tokio::time::timeout(Duration::from_secs(5), task).await.expect("the read stops at once").unwrap();
        let (head, got) = read_all(client).await;
        assert!(head.starts_with("http/1.1 404 ") && has(&head, "cache-control: private, no-store") && got.is_empty(), "{head}");
    }

    #[tokio::test]
    async fn a_clear_stops_a_kept_file_being_copied_to_a_screen_that_reads_slowly() {
        let dir = scratch("clear-kept");
        let body = bytes(2_000_000);
        let streams = FileStream::new();
        let ticket = streams.keep(grant(kept(&dir, "clip.mp4", &body), body.len() as u64, "video/mp4", "clip.mp4", Disposition::Inline), Instant::now()).unwrap();
        // A pipe of 64 KiB the screen does not read yet: the copy waits on it.
        let (task, mut client) = serving(&streams, &get("GET", &ticket, ""), 64 << 10);
        // Its head has come, so the body is being copied (or is about to be).
        let mut all = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut piece = [0u8; 8 << 10];
            while !all.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = client.read(&mut piece).await.unwrap();
                assert!(n > 0, "the answer ended before its head");
                all.extend_from_slice(&piece[..n]);
            }
        })
        .await
        .expect("the head comes");
        streams.clear();
        tokio::time::timeout(Duration::from_secs(5), task).await.expect("the copy stops at once").unwrap();
        tokio::time::timeout(Duration::from_secs(5), client.read_to_end(&mut all)).await.expect("the answer ends").unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("a head");
        let head = String::from_utf8(all[..end].to_vec()).unwrap().to_ascii_lowercase();
        let got = all[end + 4..].to_vec();
        assert!(head.starts_with("http/1.1 200 "), "{head}");
        assert!(got.len() < body.len() && got == body[..got.len()], "cut off where it was: {} of {}", got.len(), body.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_ticket_is_asked_for_with_a_target_and_a_disposition_alone() {
        let asked: TicketArgs = serde_json::from_value(json!({ "target": { "kind": "attachment", "attachment": "att_01JD0000000000000000000099" } })).unwrap();
        assert!(matches!(asked.target, Target::Attachment { thread: None, .. }) && asked.disposition == Disposition::Inline);
        let asked: TicketArgs = serde_json::from_value(json!({ "target": { "kind": "node", "path": "/tmp/a.mp4" }, "disposition": "attachment" })).unwrap();
        assert!(matches!(asked.target, Target::Node { node: None, .. }) && asked.disposition == Disposition::Attachment);
        assert!(serde_json::from_value::<TicketArgs>(json!({ "target": { "kind": "node", "path": "/a" }, "token": "x" })).is_err());
        assert!(serde_json::from_value::<TicketArgs>(json!({ "target": { "kind": "elsewhere" } })).is_err());
        assert!(serde_json::from_value::<TicketArgs>(json!({ "target": { "kind": "node", "path": "/a" }, "disposition": "run" })).is_err());
    }

    /// A grant of a kept file tagged by its content.
    fn tagged(source: Source, body: &[u8], media_type: &str, name: &str) -> Grant {
        let sha: String = {
            use sha2::Digest;
            sha2::Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect()
        };
        Grant { etag: pill_proto::node_files::strong_etag_of(&sha), ..grant(source, body.len() as u64, media_type, name, Disposition::Inline) }
    }

    /// Whether a head says the header `name` at all (not merely names it
    /// in another header's value, as `access-control-expose-headers` does).
    fn says_header(head: &str, name: &str) -> bool {
        head.split("\r\n").any(|line| line.starts_with(&format!("{name}:")))
    }

    fn etag_of(head: &str) -> Option<String> {
        head.split("\r\n").find_map(|line| line.strip_prefix("etag: ")).map(str::to_owned)
    }

    #[test]
    fn entity_tags_are_compared_as_rfc_9110_says() {
        let own = "\"sha256:abc\"";
        assert!(etag_list_matches("*", None, false) && etag_list_matches(" * ", Some(own), false), "* : the file is there");
        assert!(etag_list_matches("\"sha256:abc\"", Some(own), false));
        assert!(etag_list_matches("\"x\", \"sha256:abc\"", Some(own), false), "one of a list");
        assert!(etag_list_matches("\"x\",\"sha256:abc\" ,\"y\"", Some(own), false));
        assert!(!etag_list_matches("W/\"sha256:abc\"", Some(own), false), "a weak tag never matches strongly");
        assert!(etag_list_matches("W/\"sha256:abc\"", Some(own), true), "but does weakly");
        assert!(!etag_list_matches("\"sha256:abd\"", Some(own), true));
        assert!(!etag_list_matches("\"sha256:abc\"", None, true), "no tag matches nothing but *");
        for bad in ["sha256:abc", "\"sha256:abc", "\"sha256:abc\" junk", "\"a b\"", "", ","] {
            assert!(!etag_list_matches(bad, Some(own), true), "{bad:?}");
        }
        assert_eq!(parse_etags("W/\"a\", \"b,c\""), Some(vec![(true, "\"a\""), (false, "\"b,c\"")]), "a comma inside a tag is the tag's");
        // Empty elements are passed over (RFC 9110 §5.6.1).
        assert_eq!(parse_etags(", \"a\", , \"b\",,"), Some(vec![(false, "\"a\""), (false, "\"b\"")]));
        assert!(etag_list_matches("\"x\", , \"sha256:abc\"", Some(own), false), "no false 412 for an empty element");
        assert_eq!(parse_etags(" , ,"), None, "nothing but empty elements: no list");
    }

    #[tokio::test]
    async fn a_kept_file_says_its_strong_tag_and_honours_if_none_match_with_a_304() {
        let dir = scratch("etag");
        let body = bytes(100_000);
        let streams = FileStream::default();
        let ticket = streams.keep(tagged(kept(&dir, "clip.mp4", &body), &body, "video/mp4", "clip.mp4"), Instant::now()).unwrap();
        let (head, got) = asked(&streams, &get("GET", &ticket, "")).await;
        let etag = etag_of(&head).expect("a tag");
        assert!(etag.starts_with("\"sha256:") && etag.len() == 64 + 9, "{etag}");
        assert!(head.starts_with("http/1.1 200 ") && got == body && has(&head, "cache-control: private, no-store"), "{head}");
        let (head, _) = asked(&streams, &get("HEAD", &ticket, "")).await;
        assert_eq!(etag_of(&head).as_deref(), Some(etag.as_str()), "a HEAD says it too");
        let (head, _) = asked(&streams, &get("GET", &ticket, "range: bytes=0-9\r\n")).await;
        assert!(head.starts_with("http/1.1 206 ") && etag_of(&head).as_deref() == Some(etag.as_str()), "{head}");

        for (method, matching) in [("GET", etag.clone()), ("HEAD", etag.clone()), ("GET", format!("W/{etag}")), ("GET", format!("\"other\", {etag}")), ("GET", "*".into())] {
            let (head, got) = asked(&streams, &get(method, &ticket, &format!("if-none-match: {matching}\r\nrange: bytes=0-9\r\n"))).await;
            assert!(head.starts_with("http/1.1 304 not modified"), "{method} {matching}: {head}");
            assert!(got.is_empty(), "no body");
            assert!(!says_header(&head, "content-length") && !says_header(&head, "content-type") && !says_header(&head, "content-disposition"), "{head}");
            assert_eq!(etag_of(&head).as_deref(), Some(etag.as_str()));
            says_every_header(&head, true);
        }
        let (head, got) = asked(&streams, &get("GET", &ticket, "if-none-match: \"sha256:0000\"\r\n")).await;
        assert!(head.starts_with("http/1.1 200 ") && got == body, "another tag: the file: {head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_range_under_an_if_range_that_is_not_the_files_tag_is_answered_whole() {
        let dir = scratch("if-range");
        let body = bytes(50_000);
        let streams = FileStream::default();
        let ticket = streams.keep(tagged(kept(&dir, "doc.pdf", &body), &body, "application/pdf", "doc.pdf"), Instant::now()).unwrap();
        let (head, _) = asked(&streams, &get("HEAD", &ticket, "")).await;
        let etag = etag_of(&head).unwrap();
        // Its own tag: the piece.
        let (head, got) = asked(&streams, &get("GET", &ticket, &format!("range: bytes=100-199\r\nif-range: {etag}\r\n"))).await;
        assert!(head.starts_with("http/1.1 206 ") && has(&head, "content-range: bytes 100-199/50000") && got == body[100..200], "{head}");
        // Another revision's tag, a weak one, or a date: the whole file, never a piece of it.
        for validator in ["\"sha256:0123\"".to_owned(), format!("W/{etag}"), "Wed, 21 Oct 2015 07:28:00 GMT".to_owned(), format!("{etag}, {etag}")] {
            let (head, got) = asked(&streams, &get("GET", &ticket, &format!("range: bytes=100-199\r\nif-range: {validator}\r\n"))).await;
            assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-length: 50000") && !says_header(&head, "content-range"), "{validator}: {head}");
            assert!(got == body, "{validator}: the whole file");
        }
        // An `If-Range` alone changes nothing.
        let (head, got) = asked(&streams, &get("GET", &ticket, &format!("if-range: {etag}\r\n"))).await;
        assert!(head.starts_with("http/1.1 200 ") && got == body, "{head}");
        // A file on a node names no tag: an `If-Range` there is always the whole file.
        let reader = Arc::new(Memory { bytes: body.clone(), most: NODE_PIECE, asked: Mutex::default() });
        let node = streams.keep(grant(Source::Node(reader), body.len() as u64, "application/pdf", "doc.pdf", Disposition::Inline), Instant::now()).unwrap();
        let (head, got) = asked(&streams, &get("GET", &node, &format!("range: bytes=0-9\r\nif-range: {etag}\r\n"))).await;
        assert!(head.starts_with("http/1.1 200 ") && etag_of(&head).is_none() && got == body, "{head}");
        let (head, got) = asked(&streams, &get("GET", &node, "range: bytes=0-9\r\n")).await;
        assert!(head.starts_with("http/1.1 206 ") && got == body[..10], "no If-Range: the piece: {head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_if_match_that_does_not_match_is_a_412_with_nothing_read() {
        let dir = scratch("if-match");
        let body = bytes(1000);
        let streams = FileStream::default();
        let ticket = streams.keep(tagged(kept(&dir, "a.png", &body), &body, "image/png", "a.png"), Instant::now()).unwrap();
        let (head, _) = asked(&streams, &get("HEAD", &ticket, "")).await;
        let etag = etag_of(&head).unwrap();
        for wanted in ["\"sha256:0123\"".to_owned(), format!("W/{etag}"), "garbage".into()] {
            let (head, got) = asked(&streams, &get("GET", &ticket, &format!("if-match: {wanted}\r\nrange: bytes=0-9\r\n"))).await;
            assert!(head.starts_with("http/1.1 412 precondition failed") && got.is_empty(), "{wanted}: {head}");
            assert!(has(&head, "content-length: 0") && !says_header(&head, "content-disposition"), "{head}");
            says_every_header(&head, true);
        }
        for wanted in [etag.clone(), "*".into(), format!("\"x\", {etag}")] {
            let (head, got) = asked(&streams, &get("GET", &ticket, &format!("if-match: {wanted}\r\n"))).await;
            assert!(head.starts_with("http/1.1 200 ") && got == body, "{wanted}: {head}");
        }
        // `If-Match` is weighed before `If-None-Match`.
        let (head, _) = asked(&streams, &get("GET", &ticket, &format!("if-match: \"no\"\r\nif-none-match: {etag}\r\n"))).await;
        assert!(head.starts_with("http/1.1 412 "), "{head}");
        // A file with no tag matches no tag.
        let reader = Arc::new(Memory { bytes: body.clone(), most: NODE_PIECE, asked: Mutex::default() });
        let node = streams.keep(grant(Source::Node(reader.clone()), 1000, "image/png", "a.png", Disposition::Inline), Instant::now()).unwrap();
        let (head, _) = asked(&streams, &get("GET", &node, &format!("if-match: {etag}\r\n"))).await;
        assert!(head.starts_with("http/1.1 412 ") && etag_of(&head).is_none(), "{head}");
        assert!(reader.asked.lock().unwrap().is_empty(), "nothing read from the machine");
        // Off this machine and the tailnet: not found, whatever it asks.
        let (head, _) = asked_from(&streams, Some("192.168.1.2".parse().unwrap()), &get("GET", &ticket, &format!("if-none-match: {etag}\r\n"))).await;
        assert!(head.starts_with("http/1.1 404 "), "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn only_an_immutable_tagged_grant_may_be_kept_and_every_other_guard_holds() {
        let dir = scratch("immutable");
        let streams = FileStream::default();
        let body = b"<svg onload=alert(1)>".to_vec();
        let immutable = |grant: Grant| Grant { immutable: true, ..grant };
        let svg = streams.keep(immutable(tagged(kept(&dir, "thumb.svg", &body), &body, "image/svg+xml", "thumb.svg")), Instant::now()).unwrap();
        for request in [get("GET", &svg, ""), get("GET", &svg, "range: bytes=0-3\r\n"), get("HEAD", &svg, "")] {
            let (head, _) = asked(&streams, &request).await;
            assert!(has(&head, "cache-control: private, max-age=3600, immutable") && !head.contains("no-store"), "{head}");
            assert!(head.contains("\r\ncontent-disposition: attachment; filename=\"thumb.svg\""), "script is still saved, never shown: {head}");
            for line in ["referrer-policy: no-referrer", "x-content-type-options: nosniff", "content-security-policy: default-src 'none'; sandbox; frame-ancestors 'self'", "access-control-allow-origin: *"] {
                assert!(has(&head, line), "{line}: {head}");
            }
        }
        let (head, _) = asked(&streams, &get("HEAD", &svg, "")).await;
        let etag = etag_of(&head).unwrap();
        let (head, _) = asked(&streams, &get("GET", &svg, &format!("if-none-match: {etag}\r\n"))).await;
        assert!(head.starts_with("http/1.1 304 ") && has(&head, "cache-control: private, max-age=3600, immutable"), "{head}");
        // Immutable with no tag (nothing addresses it): never kept.
        let untagged = streams.keep(immutable(grant(kept(&dir, "x.png", b"png"), 3, "image/png", "x.png", Disposition::Inline)), Instant::now()).unwrap();
        let (head, _) = asked(&streams, &get("GET", &untagged, "")).await;
        assert!(has(&head, "cache-control: private, no-store"), "{head}");
        // Tagged, not immutable: tagged, never kept.
        let plain = streams.keep(tagged(kept(&dir, "y.png", b"png"), b"png", "image/png", "y.png"), Instant::now()).unwrap();
        let (head, _) = asked(&streams, &get("GET", &plain, "")).await;
        assert!(has(&head, "cache-control: private, no-store") && etag_of(&head).is_some(), "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_derived_asset_is_named_by_its_key_and_revision() {
        let asked: TicketArgs = serde_json::from_value(json!({ "target": { "kind": "derived_asset", "asset_key": "thumb:rev_1:256", "revision": "rev_1" } })).unwrap();
        assert!(matches!(asked.target, Target::DerivedAsset { ref asset_key, ref revision } if asset_key == "thumb:rev_1:256" && revision == "rev_1"));
        assert!(serde_json::from_value::<TicketArgs>(json!({ "target": { "kind": "derived_asset", "asset_key": "k" } })).is_err(), "its revision named");
        // Its type and name are the cache's to say, never the asker's: a
        // ticket that names them keeps neither (the variant has no room for
        // them; the match below names every field it has).
        let asked: TicketArgs = serde_json::from_value(json!({ "target": { "kind": "derived_asset", "asset_key": "k", "revision": "r", "media_type": "text/html", "name": "evil.html" } })).unwrap();
        let Target::DerivedAsset { asset_key, revision } = asked.target else { panic!("a derived asset") };
        assert_eq!((asset_key.as_str(), revision.as_str()), ("k", "r"));
    }

    #[tokio::test]
    async fn bytes_made_in_memory_stream_whole_and_by_range() {
        let body = bytes(100_000);
        let streams = FileStream::default();
        let made: Arc<[u8]> = body.clone().into();
        let ticket = streams.keep(grant(Source::Bytes(made.clone()), body.len() as u64, "application/octet-stream", "plan.xlsx", Disposition::Inline), Instant::now()).unwrap();
        let (head, got) = asked(&streams, &get("GET", &ticket, "")).await;
        assert!(head.starts_with("http/1.1 200 ") && has(&head, &format!("content-length: {}", body.len())), "{head}");
        assert!(got == body, "byte for byte");
        let (head, got) = asked(&streams, &get("GET", &ticket, "range: bytes=10-19\r\n")).await;
        assert!(head.starts_with("http/1.1 206 ") && has(&head, &format!("content-range: bytes 10-19/{}", body.len())), "{head}");
        assert_eq!(got, &body[10..20]);
        let (head, got) = asked(&streams, &get("HEAD", &ticket, "")).await;
        assert!(head.starts_with("http/1.1 200 ") && got.is_empty(), "{head}");
        // Not the size the ticket was given: not there.
        let wrong = streams.keep(grant(Source::Bytes(made), 5, "application/octet-stream", "plan.xlsx", Disposition::Inline), Instant::now()).unwrap();
        let (head, _) = asked(&streams, &get("GET", &wrong, "")).await;
        assert!(head.starts_with("http/1.1 404 "), "{head}");
    }

    #[test]
    fn a_deliverable_revision_is_named_by_its_deliverable_and_maybe_a_revision() {
        let deliverable = "del_01JD0000000000000000000001";
        let revision = "rev_01JD0000000000000000000002";
        let asked: TicketArgs = serde_json::from_value(json!({ "target": { "kind": "deliverable_revision", "deliverable": deliverable } })).unwrap();
        assert!(matches!(asked.target, Target::DeliverableRevision { ref deliverable, revision: None } if deliverable.as_str() == "del_01JD0000000000000000000001"));
        let asked: TicketArgs = serde_json::from_value(json!({ "target": { "kind": "deliverable_revision", "deliverable": deliverable, "revision": revision } })).unwrap();
        assert!(matches!(asked.target, Target::DeliverableRevision { revision: Some(ref r), .. } if r.as_str() == revision));
        assert!(serde_json::from_value::<TicketArgs>(json!({ "target": { "kind": "deliverable_revision" } })).is_err(), "its deliverable named");
        assert!(serde_json::from_value::<TicketArgs>(json!({ "target": { "kind": "deliverable_revision", "deliverable": "../etc/passwd" } })).is_err(), "an id, never a path");
    }

    #[test]
    fn a_304_or_412_is_never_said_for_a_ticket_cleared_meanwhile() {
        assert_eq!(answer_of(Precondition::NotModified, || false), Err(304));
        assert_eq!(answer_of(Precondition::Failed, || false), Err(412));
        assert_eq!(answer_of(Precondition::NotModified, || true), Err(404));
        assert_eq!(answer_of(Precondition::Failed, || true), Err(404));
        // Going on: the read checks for a clear itself, as before.
        assert_eq!(answer_of(Precondition::Proceed { range_ok: false }, || panic!("not asked")), Ok(false));
        // The real watch: cleared after the ticket was looked up.
        let streams = FileStream::default();
        let reader: Arc<dyn PieceReader> = Arc::new(Memory { bytes: vec![], most: 1, asked: Mutex::default() });
        let ticket = streams.keep(grant(Source::Node(reader), 0, "text/plain", "a", Disposition::Inline), Instant::now()).unwrap();
        let (_, cleared) = streams.used(&ticket, Instant::now()).unwrap();
        streams.clear();
        assert_eq!(answer_of(Precondition::NotModified, || cleared.has_changed().unwrap_or(true)), Err(404));
    }

    #[tokio::test]
    async fn a_conditional_header_said_on_several_lines_is_one_list() {
        let dir = scratch("repeated");
        let body = bytes(500);
        let streams = FileStream::default();
        let ticket = streams.keep(tagged(kept(&dir, "a.png", &body), &body, "image/png", "a.png"), Instant::now()).unwrap();
        let (head, _) = asked(&streams, &get("HEAD", &ticket, "")).await;
        let etag = etag_of(&head).unwrap();
        let (head, got) = asked(&streams, &get("GET", &ticket, &format!("if-none-match: \"other\"\r\nif-none-match: {etag}\r\n"))).await;
        assert!(head.starts_with("http/1.1 304 ") && got.is_empty(), "its tag on the second line: {head}");
        let (head, got) = asked(&streams, &get("GET", &ticket, &format!("if-match: \"other\"\r\nif-match: {etag}\r\n"))).await;
        assert!(head.starts_with("http/1.1 200 ") && got == body, "{head}");
        let (head, _) = asked(&streams, &get("GET", &ticket, &format!("if-match: \"other\", ,\r\nif-match: , {etag}\r\n"))).await;
        assert!(head.starts_with("http/1.1 200 "), "empty elements passed over: {head}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A head kept as a snapshot of a file other than the deliverable's own
    /// (one an older record took, before such a revision was refused) is
    /// never streamed as the deliverable's: neither another path nor another
    /// machine's. Its own file, named as registered (spaces aside), is.
    #[test]
    fn a_legacy_head_naming_another_file_is_never_read_as_the_deliverables() {
        let (studio, laptop): (NodeId, NodeId) = (pill_proto::IdGen::new().id(1_900_000_000_000), pill_proto::IdGen::new().id(1_900_000_000_001));
        let head = "rev_00000000000000000000000002";
        let deliverable: Deliverable = serde_json::from_value(serde_json::json!({
            "id": "del_00000000000000000000000000", "name": "q3.xlsx", "media_type": "x", "scope": "work",
            "source": { "kind": "node", "node": studio, "path": "/srv/finance/q3.xlsx" },
            "head_revision": head, "revision_count": 2, "created_at": 1, "updated_at": 1, "created_by": { "kind": "hub" }, "rev": 1, "created_rev": 1,
        }))
        .unwrap();
        let at = |node: &NodeId, path: &str, id: &str| RevisionInfo { id: id.parse().unwrap(), sha256: "0".repeat(64), content: Some(RevisionContentRef::NodeSnapshot { node: node.clone(), path: path.into(), snapshot_id: None }) };
        for (legacy, what) in [(at(&studio, "/srv/payroll/salaries.xlsx", head), "another path"), (at(&laptop, "/srv/finance/q3.xlsx", head), "another machine"), (at(&studio, "/srv/finance/q3.xlsx.bak", head), "a path it begins")] {
            let refused = deliverable_read(&deliverable, Some(&legacy)).expect_err(what);
            assert!(refused.contains("other than the deliverable's own"), "{what}: {refused}");
        }
        let own = at(&studio, " /srv/finance/q3.xlsx ", head);
        assert!(matches!(deliverable_read(&deliverable, Some(&own)), Ok(DeliverableRead::Node { node, path: "/srv/finance/q3.xlsx", .. }) if *node == studio));
        // Not the head: a snapshot kept on its machine, never the file now.
        let older = at(&studio, "/srv/finance/q3.xlsx", "rev_00000000000000000000000001");
        assert!(deliverable_read(&deliverable, Some(&older)).is_err_and(|why| why.contains("snapshot kept on its machine")));
        assert!(matches!(deliverable_read(&deliverable, None), Ok(DeliverableRead::Node { path: "/srv/finance/q3.xlsx", .. })));
    }

    /// An upload ticket for `upload_id` into `uploads`, held as a ticket the app was given.
    fn upload_grant(streams: &FileStream, dir: &Path, upload_id: &str) -> String {
        let ticket = new_ticket().unwrap();
        let stores = crate::attachments::Stores::under(dir);
        streams.uploads.lock().unwrap().insert(ticket.clone(), UploadGrant { stores, upload_id: upload_id.into(), expires: Instant::now() + UPLOAD_TTL });
        ticket
    }

    /// What `streams` answers an upload request (its head, then `body`) from `peer`.
    async fn upload_from(streams: &FileStream, peer: Option<IpAddr>, request: &str, body: &[u8]) -> (String, Vec<u8>) {
        let (mut client, mut server) = tokio::io::duplex(8 << 20);
        let head = crate::front::parse_head(request.as_bytes()).unwrap();
        client.write_all(body).await.unwrap();
        streams.serve_upload(&head, peer, &mut server).await;
        drop(server);
        let mut all = Vec::new();
        client.read_to_end(&mut all).await.unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8(all[..end].to_vec()).unwrap().to_ascii_lowercase(), all[end + 4..].to_vec())
    }

    fn put(ticket: &str, extra: &str) -> String {
        format!("PUT {UPLOAD_PREFIX}{ticket} HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\ncontent-type: application/octet-stream\r\n{extra}\r\n")
    }

    #[tokio::test]
    async fn a_whole_file_put_with_a_ticket_is_staged_once_then_kept_by_a_done_piece() {
        let dir = scratch("upload-whole");
        let streams = FileStream::default();
        let me = Some(IpAddr::from([100, 101, 1, 2]));
        let body = bytes(3 * UPLOAD_CHUNK + 17);
        let ticket = upload_grant(&streams, &dir, "ul_whole");
        let (head, answer) = upload_from(&streams, me, &put(&ticket, &format!("content-length: {}\r\n", body.len())), &body).await;
        assert!(head.starts_with("http/1.1 201"), "{head}");
        assert!(has(&head, "access-control-allow-origin: *"), "{head}");
        let said: Value = serde_json::from_slice(&answer).unwrap();
        assert_eq!(said, json!({ "upload_id": "ul_whole", "size": body.len() }));
        let part = dir.join("uploads").join(crate::attachments::STAGING).join("ul_whole.part");
        assert_eq!(std::fs::read(&part).unwrap(), body);
        // Spent: the same ticket again is no ticket.
        let (again, _) = upload_from(&streams, me, &put(&ticket, &format!("content-length: {}\r\n", body.len())), &body).await;
        assert!(again.starts_with("http/1.1 404"), "{again}");
        // Kept as a file sent in pieces is: a last piece with no bytes, where the staged file ends.
        let stores = crate::attachments::Stores::under(&dir);
        let kept = crate::attachments::keep_piece(&stores, "ul_whole", body.len() as u64, &[], true, Some("film.bin"), Some("application/octet-stream"), 1).unwrap();
        let crate::attachments::Piece::Kept(meta) = kept else { panic!("not kept: {kept:?}") };
        assert_eq!(meta.size, body.len() as u64);
        assert_eq!(std::fs::read(&meta.path).unwrap(), body);
        assert!(!part.exists(), "its staged file let go");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_upload_is_answered_only_with_a_ticket_a_length_and_from_this_machine_or_the_tailnet() {
        let dir = scratch("upload-refused");
        let streams = FileStream::default();
        let me = Some(IpAddr::from([127, 0, 0, 1]));
        // The plain local network, or no peer known: as if there were no such path, no CORS.
        let ticket = upload_grant(&streams, &dir, "ul_far");
        for far in [Some(IpAddr::from([192, 168, 1, 9])), None] {
            let (head, _) = upload_from(&streams, far, &put(&ticket, "content-length: 3\r\n"), b"abc").await;
            assert!(head.starts_with("http/1.1 404") && !head.contains("access-control"), "{head}");
        }
        // A preflight: PUT and its content type allowed.
        let (head, _) = upload_from(&streams, me, &format!("OPTIONS {UPLOAD_PREFIX}{ticket} HTTP/1.1\r\n\r\n"), b"").await;
        assert!(head.starts_with("http/1.1 204") && has(&head, "access-control-allow-methods: put, options"), "{head}");
        // No length, chunked, empty, or past the most: refused (and the ticket spent).
        for (extra, status) in [("", "411"), ("transfer-encoding: chunked\r\n", "411"), ("content-length: 0\r\n", "413"), (&format!("content-length: {}\r\n", UPLOAD_MOST + 1) as &str, "413")] {
            let ticket = upload_grant(&streams, &dir, "ul_bad");
            let (head, _) = upload_from(&streams, me, &put(&ticket, extra), b"").await;
            assert!(head.starts_with(&format!("http/1.1 {status}")), "{extra}: {head}");
            assert!(streams.uploads.lock().unwrap().get(&ticket).is_none(), "spent");
        }
        // Another method, or a ticket never given.
        let (head, _) = upload_from(&streams, me, &format!("GET {UPLOAD_PREFIX}{ticket} HTTP/1.1\r\n\r\n"), b"").await;
        assert!(head.starts_with("http/1.1 405"), "{head}");
        let (head, _) = upload_from(&streams, me, &put(&"a".repeat(64), "content-length: 3\r\n"), b"abc").await;
        assert!(head.starts_with("http/1.1 404"), "{head}");
        // A body cut short: nothing staged is left behind, nothing answered.
        let ticket = upload_grant(&streams, &dir, "ul_short");
        let (client, mut server) = tokio::io::duplex(1 << 20);
        let head = crate::front::parse_head(put(&ticket, "content-length: 100\r\n").as_bytes()).unwrap();
        let mut client = client;
        client.write_all(b"only ten b").await.unwrap();
        client.shutdown().await.unwrap();
        streams.serve_upload(&head, me, &mut server).await;
        assert!(!dir.join("uploads").join(crate::attachments::STAGING).join("ul_short.part").exists());
        // A clear (revoked, stopping) drops upload tickets too.
        let ticket = upload_grant(&streams, &dir, "ul_cleared");
        streams.clear();
        let (head, _) = upload_from(&streams, me, &put(&ticket, "content-length: 3\r\n"), b"abc").await;
        assert!(head.starts_with("http/1.1 404"), "{head}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
