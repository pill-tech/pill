//! The hub's end of a cloud thread sandbox's gateway tunnel.
//!
//! A sandbox server (`pill-node sandbox-server`) holds no API key: its
//! harnesses' model requests reach this hub as frames on the sandbox's
//! WebSocket ([`pill_proto::sandbox_tunnel`]). The forwarder sends each to
//! the hub's own local `pill-gateway`, and nowhere else, and streams the
//! answer back as it comes: the head, then the body in pieces of at most
//! [`RESP_CHUNK`] bytes, each sent the moment it is read, then the end.
//!
//! - **One origin.** The gateway's base is fixed when the forwarder is made
//!   and must be `http://` on a loopback address. A request names only a
//!   path on it, checked by [`check_path`] (no host, scheme, `..` or `@`);
//!   a request that fails the check never leaves the hub.
//! - **Credentials pass, hops do not.** The harness's own headers go on
//!   (the turn's scoped gateway token in `authorization`, `content-type`,
//!   `anthropic-version`, ...) without the hop-by-hop ones.
//! - **Sizes the sandbox picks are checked first.** An inline body over
//!   [`REQ_INLINE_MAX`] or a piece over [`REQ_CHUNK`] is refused before it
//!   is decoded; a chunked body over [`REQ_BODY_MAX`], one whose pieces stop
//!   coming for [`BODY_IDLE_TIMEOUT`], or one the gateway does not read fast
//!   enough ends its request.
//! - **Dialled once the body is here.** The gateway gives a request 30 s from
//!   one piece of its body to the next, counted from its first byte. So a
//!   chunked body is held here until its end, and sent whole; only one past
//!   [`DEFER_START_MAX`] is streamed, from there on. A sandbox slow to send
//!   the rest never leaves the gateway waiting on a small body.
//! - **A connection for each request.** None is kept for the next, which the
//!   gateway may be closing just then. A body sent whole whose connection the
//!   gateway drops before it answers is sent once more ([`Dialler::answer`]).
//! - **One budget for all bodies.** Every chunked body in flight on one
//!   forwarder counts against [`MAX_FORWARDER_CHUNKED_BYTES`] together, so
//!   a sandbox cannot park many capped bodies in the hub's memory at once;
//!   a piece past it ends its request.
//! - **Never blocks the link.** [`GatewayTunnelForwarder::handle_inline`]
//!   waits on nothing: pieces of a body are held, or go into a queue that
//!   holds a whole capped body, so the sandbox link's reader calls it on
//!   each frame as it is read.
//! - **Cancelled at once.** [`GatewayTunnelForwarder::cancel`] (a
//!   [`pill_proto::sandbox_tunnel::GatewayHttpCancel`]) stops the request to the gateway;
//!   [`GatewayTunnelForwarder::cancel_all`] stops every one when the
//!   sandbox's WebSocket drops.
//!
//! Standalone: the sandbox's link (`RunnerLink`) hands it the tunnel's
//! frames ([`GatewayTunnelForwarder::handle_inline`]) and sends what it gives
//! back.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Bytes, Frame, Incoming};
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use pill_proto::sandbox_tunnel::{
    b64_decode, b64_encode, b64_max_len, check_method, check_path, strip_hop_by_hop, GatewayHttpChunk, GatewayHttpEnd, GatewayHttpHead, GatewayHttpReq, BODY_CUT, BODY_STALLED,
    MAX_IN_FLIGHT, REQ_BODY_MAX, REQ_CHUNK, REQ_INLINE_MAX, RESP_CHUNK,
};
use pill_proto::wire::{HubFrame, NodeFrame};
use tokio::sync::{mpsc, Semaphore};
use tokio::time::Instant;

/// The longest request id taken.
const REQ_ID_MAX: usize = 128;
/// How many pieces of a chunked request body wait for the gateway: a whole
/// capped body and its end, so a sandbox that keeps to the caps never finds
/// the queue full, and taking a piece never waits.
const BODY_QUEUE: usize = REQ_BODY_MAX / REQ_CHUNK + 2;
/// The most requests in flight for one sandbox: twice the sandbox's own cap,
/// since the sandbox frees a slot before its cancel reaches the hub.
pub const HUB_MAX_IN_FLIGHT: usize = MAX_IN_FLIGHT * 2;
/// How long a chunked request body may wait for its next piece before the
/// request ends: an abandoned body never holds its slot, nor the gateway's
/// connection. Shorter than the gateway's own wait for the next piece (30 s,
/// `pill-gateway`'s `head_ms`), so a body that stalls here is ended here, as
/// the tunnel's own fault that is tried again, and never by the gateway as a
/// bad request (`400`), which is not.
pub const BODY_IDLE_TIMEOUT: Duration = Duration::from_secs(25);
/// How long a chunked request body may take in all while it is held here,
/// however steadily it comes: as long as the gateway gives a whole upload
/// (`pill-gateway`'s `upload_ms`), which counts only once it is dialled.
pub const BODY_UPLOAD_TIMEOUT: Duration = Duration::from_secs(600);
/// How much of a chunked request body is held before the gateway is dialled:
/// one that ends within it is sent whole, one past it is streamed from there
/// on. As much as the gateway itself holds before it sends a request on
/// (`hold_request_bytes`), so nothing starts later for it.
pub const DEFER_START_MAX: usize = 4 * 1024 * 1024;
/// The most bytes of chunked request bodies one forwarder holds for all its
/// requests in flight together (each is held to [`REQ_BODY_MAX`] too).
pub const MAX_FORWARDER_CHUNKED_BYTES: usize = 256 * 1024 * 1024;

/// How soon after a request was sent the gateway must have dropped its
/// connection for the request to be sent again ([`Dialler::answer`]). A
/// connection lost at the door is lost at once; one lost later may have had
/// its request answered by a provider already, and is the harness's to send
/// again.
const RESEND_WITHIN: Duration = Duration::from_secs(5);

type ReqBody = UnsyncBoxBody<Bytes, std::io::Error>;

/// A request's body as it is sent to the gateway.
enum Upload {
    /// All of it, held: it can be sent again.
    Whole(Bytes),
    /// Its pieces as they come, each sent once.
    Pieces(ReqBody),
}

/// One piece of a chunked request body, or its end.
enum Piece {
    Data(Bytes),
    End,
}

/// Where a request's body is.
enum Body {
    /// All of it given to the request to the gateway.
    Sent,
    /// Held here, the gateway not dialled yet.
    Held(Box<Held>),
    /// Its pieces go on to the gateway as they come.
    Streaming(mpsc::Sender<Piece>),
}

/// A chunked body held until it ends or passes [`DEFER_START_MAX`], and the
/// request it is for.
struct Held {
    /// Checked as it came, all but its body; sent to where the gateway is
    /// once it is dialled.
    request: hyper::Request<()>,
    path_and_query: String,
    /// The pieces, small ones run together ([`Held::push`]).
    pieces: Vec<Vec<u8>>,
    /// When the last piece came, or the request itself.
    heard: Instant,
}

impl Held {
    /// One more piece. Run into the last one while both fit in one of
    /// [`REQ_CHUNK`], so a body sent in crumbs costs little more than its
    /// bytes, whatever the sandbox cuts it into.
    fn push(&mut self, piece: Vec<u8>) {
        self.heard = Instant::now();
        match self.pieces.last_mut() {
            Some(last) if last.len() + piece.len() <= REQ_CHUNK => last.extend_from_slice(&piece),
            _ => self.pieces.push(piece),
        }
    }
}

/// A held body as one piece, copied only when it came in several.
fn whole(mut pieces: Vec<Vec<u8>>) -> Bytes {
    if pieces.len() <= 1 {
        return pieces.pop().map(Bytes::from).unwrap_or_default();
    }
    let mut body = Vec::with_capacity(pieces.iter().map(Vec::len).sum());
    for piece in &pieces {
        body.extend_from_slice(piece);
    }
    Bytes::from(body)
}

struct InFlight {
    /// Which request this is, of all that came under its id: a task of one
    /// that ended never takes out another that came after it.
    generation: u64,
    /// What runs for it: the request to the gateway, or, while its body is
    /// held, the watch for a body that stops coming ([`watch_held`]).
    abort: tokio::task::AbortHandle,
    body: Body,
    /// The body's bytes so far, counted in the forwarder's budget too.
    received: usize,
    /// The forwarder's count of chunked bytes in flight: given back when
    /// the request leaves the map, however it leaves (its end, a cancel, a
    /// failure, the link dropping).
    budget: Arc<AtomicUsize>,
}

type InFlightMap = Arc<Mutex<HashMap<String, InFlight>>>;

impl Drop for InFlight {
    fn drop(&mut self) {
        self.budget.fetch_sub(self.received, Ordering::AcqRel);
    }
}

/// The loopback address of `ip`'s family: `127.0.0.1` or `::1`.
pub fn loopback_of(ip: std::net::IpAddr) -> std::net::IpAddr {
    match ip {
        std::net::IpAddr::V4(_) => std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        std::net::IpAddr::V6(_) => std::net::IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
    }
}

/// An address as a message shows it: its scheme, host, port and path,
/// never a user (and its password) or a query (a token), since what the
/// hub says of the gateway is shown to every thread.
fn shown(address: &str) -> String {
    match address.parse::<hyper::Uri>() {
        Ok(uri) => {
            let scheme = uri.scheme_str().map(|scheme| format!("{scheme}://")).unwrap_or_default();
            let host = uri.authority().map(|authority| authority.as_str().rsplit_once('@').map_or(authority.as_str(), |(_, host)| host).to_owned()).unwrap_or_default();
            let path = Some(uri.path()).filter(|path| *path != "/").unwrap_or_default();
            let clean = format!("{scheme}{host}{path}");
            format!("{clean:?}")
        }
        Err(_) if address.contains(['@', '?']) => "(not shown: it carries a user or a query)".to_owned(),
        Err(_) => format!("{address:?}"),
    }
}

/// The base a forwarder is made with for a gateway the hub reaches at
/// `address` (`PILL_HUB_MODELS_ADDRESS`, where the hub keeps no gateway of
/// its own): a loopback one as it is; a wildcard one (`http://0.0.0.0:<p>`,
/// `http://[::]:<p>`), which takes loopback connections too, as the same
/// family's loopback address and port. Anything else is refused, with why,
/// as [`GatewayTunnelForwarder::new`] refuses it: not `http://`, a user, a
/// name rather than an IP address (`localhost` too), a host off this
/// machine, or a path.
pub fn tunnel_base(address: &str) -> Result<String, String> {
    let base = address.trim().trim_end_matches('/');
    let named = shown(base);
    let uri: hyper::Uri = base.parse().map_err(|_| format!("the gateway's address {named} is not a URL"))?;
    if uri.scheme_str() != Some("http") {
        return Err(format!("the gateway's address {named} must be http:// on this machine"));
    }
    let authority = uri.authority().ok_or_else(|| format!("the gateway's address {named} names no host"))?;
    if authority.as_str().contains('@') {
        return Err(format!("the gateway's address {named} may not carry a user"));
    }
    if uri.path_and_query().is_some_and(|p| p.as_str() != "/" && !p.as_str().is_empty()) {
        return Err(format!("the gateway's address {named} may not carry a path"));
    }
    let host = authority.host().trim_start_matches('[').trim_end_matches(']');
    let Ok(ip) = host.parse::<std::net::IpAddr>() else {
        return Err(format!("the gateway's address {named} must be a loopback IP address (127.0.0.1 or [::1]), not a name"));
    };
    let ip = if ip.is_unspecified() { loopback_of(ip) } else { ip };
    if !ip.is_loopback() {
        return Err(format!("the gateway's address {named} is not on this machine's loopback (127.0.0.1 or [::1]) and takes no loopback connections"));
    }
    let host = match ip {
        std::net::IpAddr::V4(v4) => v4.to_string(),
        std::net::IpAddr::V6(v6) => format!("[{v6}]"),
    };
    Ok(match authority.port_u16() {
        Some(port) => format!("http://{host}:{port}"),
        None => format!("http://{host}"),
    })
}

/// The gateway's base address, as each request is started.
#[derive(Clone)]
enum Base {
    /// `http://<loopback>:<port>`, no path, checked once.
    Fixed(String),
    /// What the hub says of its gateway now: `Ok(base)`, checked again at
    /// each request, or why requests are not sent at all.
    Live(Arc<RwLock<Result<String, String>>>),
}

impl Base {
    /// The address a request started now is sent to, or why it is refused.
    fn now(&self) -> Result<String, String> {
        match self {
            Base::Fixed(base) => Ok(base.clone()),
            Base::Live(tunnel) => {
                let now = tunnel.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                now.and_then(|base| GatewayTunnelForwarder::validate_base(&base))
            }
        }
    }

    /// The address now, or the refusal a request is ended with.
    fn or_refusal(&self) -> Result<String, String> {
        self.now().map_err(|why| format!("{}: {why}", crate::sandbox_links::NO_MODEL_ACCESS))
    }
}

/// Sends requests to the gateway.
#[derive(Clone)]
struct Dialler {
    base: Base,
    client: Client<HttpConnector, ReqBody>,
    /// [`RESEND_WITHIN`], shorter in tests.
    resend_within: Duration,
}

impl Dialler {
    /// The gateway's answer to `request`, sent with `upload`. A whole body
    /// whose connection the gateway dropped before it answered
    /// ([`dropped`]) is sent once more, on a new connection to where the
    /// gateway is by then. Never a body in pieces, some of which are gone,
    /// and never after [`RESEND_WITHIN`].
    async fn answer(&self, mut request: hyper::Request<()>, upload: Upload, req_id: &str) -> Result<hyper::Response<Incoming>, String> {
        let unanswered = |err: hyper_util::client::legacy::Error| format!("the gateway did not answer: {}", chain(&err));
        let body = match upload {
            Upload::Pieces(body) => return self.client.request(request.map(|()| body)).await.map_err(unanswered),
            Upload::Whole(body) => body,
        };
        let sent = Instant::now();
        let err = match self.client.request(request.clone().map(|()| sized(body.clone()))).await {
            Ok(response) => return Ok(response),
            Err(err) => err,
        };
        if !dropped(&err) || sent.elapsed() > self.resend_within {
            return Err(unanswered(err));
        }
        let base = self.base.or_refusal()?;
        let path_and_query = request.uri().path_and_query().map_or("/", |path| path.as_str());
        *request.uri_mut() = format!("{base}{path_and_query}").parse().map_err(|err| format!("the request could not be made: {err}"))?;
        eprintln!("pill-hub: the gateway dropped tunnel request {req_id}'s connection before it answered ({}); it is sent once more", chain(&err));
        self.client.request(request.map(|()| sized(body))).await.map_err(unanswered)
    }
}

/// Whether a request failed as the gateway dropped the connection it was
/// taken on. Not one it never took: a gateway that is not there.
fn dropped(err: &hyper_util::client::legacy::Error) -> bool {
    use std::io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset};
    if err.is_connect() {
        return false;
    }
    let mut under: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(cause) = under {
        let closed = cause.downcast_ref::<hyper::Error>().is_some_and(|err| err.is_incomplete_message() || err.is_canceled() || err.is_closed());
        let broken = cause.downcast_ref::<std::io::Error>().is_some_and(|err| matches!(err.kind(), BrokenPipe | ConnectionReset | ConnectionAborted));
        if closed || broken {
            return true;
        }
        under = cause.source();
    }
    false
}

/// Forwards one sandbox's tunnelled requests to the hub's local gateway.
pub struct GatewayTunnelForwarder {
    dialler: Dialler,
    in_flight: InFlightMap,
    /// The next request's [`InFlight::generation`].
    generations: AtomicU64,
    /// [`BODY_IDLE_TIMEOUT`], shorter in tests.
    body_idle: Duration,
    /// [`BODY_UPLOAD_TIMEOUT`], shorter in tests.
    body_upload: Duration,
    /// [`DEFER_START_MAX`], smaller in tests.
    defer_start_max: usize,
    /// [`HUB_MAX_IN_FLIGHT`], smaller in tests.
    max_in_flight: usize,
    /// Chunked body bytes held for every request in flight together.
    buffered: Arc<AtomicUsize>,
    /// [`MAX_FORWARDER_CHUNKED_BYTES`], smaller in tests.
    max_buffered: usize,
    /// Requests sent under an id already in flight; said in the log once.
    duplicates: AtomicU64,
    duplicate_said: AtomicBool,
    /// Room for refusals waiting for room on the link
    /// ([`GatewayTunnelForwarder::handle_inline`]).
    waiting_refusals: Arc<Semaphore>,
    refusal_dropped_said: AtomicBool,
}

impl std::fmt::Debug for GatewayTunnelForwarder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayTunnelForwarder").field("base", &self.base()).field("in_flight", &self.in_flight()).finish()
    }
}

impl Drop for GatewayTunnelForwarder {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

impl GatewayTunnelForwarder {
    /// A forwarder to the gateway at `gateway_base`: `http://` and a
    /// loopback IP address with its port (`http://127.0.0.1:4100`,
    /// `http://[::1]:4100`), nothing else. Not `localhost`: no name lookup
    /// decides where a sandbox's requests go.
    pub fn new(gateway_base: &str) -> Result<Self, String> {
        Ok(Self::with_base(Base::Fixed(Self::validate_base(gateway_base)?)))
    }

    /// A forwarder to the gateway `tunnel` says, as it says it at each
    /// request: `Ok(base)` is checked as [`GatewayTunnelForwarder::new`]
    /// checks it, and a request is sent there; `Err(why)` refuses the
    /// request with why, and nothing is sent anywhere. So a link made while
    /// the gateway can be reached stops sending the moment it cannot (its
    /// loopback listener lost to another program, which would be sent the
    /// thread's token), and sends again once it can, with no new link.
    pub fn from_live(tunnel: Arc<RwLock<Result<String, String>>>) -> Self {
        Self::with_base(Base::Live(tunnel))
    }

    /// `gateway_base` as a forwarder takes it: `http://` and a loopback IP
    /// address with its port, no user and no path; Err says why not.
    pub fn validate_base(gateway_base: &str) -> Result<String, String> {
        let base = gateway_base.trim().trim_end_matches('/');
        let named = shown(base);
        let uri: hyper::Uri = base.parse().map_err(|_| format!("the gateway's address {named} is not a URL"))?;
        if uri.scheme_str() != Some("http") {
            return Err(format!("the gateway's address {named} must be http:// on this machine"));
        }
        let authority = uri.authority().ok_or_else(|| format!("the gateway's address {named} names no host"))?;
        if authority.as_str().contains('@') {
            return Err(format!("the gateway's address {named} may not carry a user"));
        }
        let host = authority.host().trim_start_matches('[').trim_end_matches(']');
        let loopback = host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if !loopback {
            return Err(format!("the gateway's address {named} must be a loopback IP address (127.0.0.1 or [::1])"));
        }
        if uri.path_and_query().is_some_and(|p| p.as_str() != "/" && !p.as_str().is_empty()) {
            return Err(format!("the gateway's address {named} may not carry a path"));
        }
        Ok(format!("http://{authority}"))
    }

    fn with_base(base: Base) -> Self {
        let mut http = HttpConnector::new();
        http.set_nodelay(true);
        // No connection is kept for the next request. A kept one may be
        // closed by the gateway just as a request is written to it (its rest
        // ran out, or it is stopping), which breaks the request. A new one on
        // loopback costs microseconds.
        let client = Client::builder(TokioExecutor::new()).pool_max_idle_per_host(0).build(http);
        Self {
            dialler: Dialler { base, client, resend_within: RESEND_WITHIN },
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            generations: AtomicU64::new(0),
            body_idle: BODY_IDLE_TIMEOUT,
            body_upload: BODY_UPLOAD_TIMEOUT,
            defer_start_max: DEFER_START_MAX,
            max_in_flight: HUB_MAX_IN_FLIGHT,
            buffered: Arc::new(AtomicUsize::new(0)),
            max_buffered: MAX_FORWARDER_CHUNKED_BYTES,
            duplicates: AtomicU64::new(0),
            duplicate_said: AtomicBool::new(false),
            waiting_refusals: Arc::new(Semaphore::new(HUB_MAX_IN_FLIGHT)),
            refusal_dropped_said: AtomicBool::new(false),
        }
    }

    /// The same forwarder holding at most `bytes` of chunked request bodies
    /// for all its requests together.
    pub fn with_chunked_budget(mut self, bytes: usize) -> Self {
        self.max_buffered = bytes;
        self
    }

    /// The same forwarder holding at most `bytes` of a chunked request body
    /// before it dials the gateway.
    pub fn with_defer_start_max(mut self, bytes: usize) -> Self {
        self.defer_start_max = bytes;
        self
    }

    /// Chunked request body bytes held for the requests in flight now.
    pub fn buffered_bytes(&self) -> usize {
        self.buffered.load(Ordering::Acquire)
    }

    /// How many requests came under an id already in flight.
    pub fn duplicate_ids(&self) -> u64 {
        self.duplicates.load(Ordering::Relaxed)
    }

    /// Counts a request under an id in flight; `true` only the first time,
    /// when it is said in the log. A sandbox that repeats ids never floods it.
    fn note_duplicate(&self) -> bool {
        self.duplicates.fetch_add(1, Ordering::Relaxed);
        !self.duplicate_said.swap(true, Ordering::AcqRel)
    }

    /// The same forwarder with a shorter body idle limit and a smaller cap,
    /// for tests that reach them quickly.
    #[cfg(test)]
    fn with_limits(mut self, body_idle: Duration, max_in_flight: usize) -> Self {
        self.body_idle = body_idle;
        self.max_in_flight = max_in_flight;
        self
    }

    /// The gateway's base address as a request started now is sent to it,
    /// or why a request started now is refused.
    pub fn base(&self) -> Result<String, String> {
        self.dialler.base.now()
    }

    fn requests(&self) -> std::sync::MutexGuard<'_, HashMap<String, InFlight>> {
        self.in_flight.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// How many requests are in flight.
    pub fn in_flight(&self) -> usize {
        self.requests().len()
    }

    /// Take one of the tunnel's frames from the sandbox. What it answers
    /// goes out through `out`, in order for each request. A frame that is
    /// not the tunnel's is given back. It never waits on the gateway, only,
    /// briefly, on room in `out` for a refusal.
    pub async fn handle(&self, frame: NodeFrame, out: &mpsc::Sender<HubFrame>) -> Option<NodeFrame> {
        if !is_tunnels(&frame) {
            return Some(frame);
        }
        if let Some(refusal) = self.take(frame, out) {
            let _ = out.send(refusal).await;
        }
        None
    }

    /// As [`GatewayTunnelForwarder::handle`], waiting on nothing at all, for
    /// the link's reader to call on each frame as it is read. A refusal that
    /// finds no room in `out` waits for it on a task of its own: nothing else
    /// is said of its request, so nothing is said out of order. Only so many
    /// wait at once (as many as a sandbox may have requests in flight): past
    /// that they are dropped, so a sandbox that sends bad requests and reads
    /// no answer fills no memory.
    pub fn handle_inline(&self, frame: NodeFrame, out: &mpsc::Sender<HubFrame>) -> Option<NodeFrame> {
        if !is_tunnels(&frame) {
            return Some(frame);
        }
        let refusal = self.take(frame, out)?;
        let Err(mpsc::error::TrySendError::Full(refusal)) = out.try_send(refusal) else { return None };
        match self.waiting_refusals.clone().try_acquire_owned() {
            Ok(room) => {
                let out = out.clone();
                tokio::spawn(async move {
                    let _ = out.send(refusal).await;
                    drop(room);
                });
            }
            Err(_) => {
                if !self.refusal_dropped_said.swap(true, Ordering::AcqRel) {
                    eprintln!("pill-hub: a sandbox reads no answers while its gateway requests are refused; refusals are dropped (said once per sandbox link)");
                }
            }
        }
        None
    }

    /// Takes one of the tunnel's frames ([`is_tunnels`]): the refusal to
    /// answer it with, if it is refused.
    fn take(&self, frame: NodeFrame, out: &mpsc::Sender<HubFrame>) -> Option<HubFrame> {
        let (req_id, done) = match frame {
            NodeFrame::GatewayHttpReq(req) => (req.req_id.clone(), self.start(req, out)),
            NodeFrame::GatewayHttpReqChunk(chunk) => {
                let done = self.body_piece(&chunk.req_id, &chunk.data_b64, out);
                (chunk.req_id, done)
            }
            NodeFrame::GatewayHttpReqEnd(end) => {
                let done = self.body_end(&end.req_id, out);
                (end.req_id, done)
            }
            NodeFrame::GatewayHttpCancel(cancel) => {
                self.cancel(&cancel.req_id);
                return None;
            }
            _ => return None,
        };
        done.err().map(|why| ended(req_id, Some(why)))
    }

    /// Stop `req_id`'s request to the gateway now. Nothing more is sent of it.
    pub fn cancel(&self, req_id: &str) {
        self.take_out(req_id);
    }

    /// Takes `req_id`'s request out and stops what runs for it. False when
    /// it had ended already.
    fn take_out(&self, req_id: &str) -> bool {
        let request = self.requests().remove(req_id);
        request.inspect(|request| request.abort.abort()).is_some()
    }

    /// Ends `req_id`'s request for `why`, given back to be said to the
    /// sandbox; unless it ended already, and its own end is what is said.
    fn end_for(&self, req_id: &str, why: String) -> Result<(), String> {
        if self.take_out(req_id) { Err(why) } else { Ok(()) }
    }

    /// Stop every request in flight: the sandbox's WebSocket dropped.
    pub fn cancel_all(&self) {
        let all: Vec<InFlight> = self.requests().drain().map(|(_, request)| request).collect();
        for request in all {
            request.abort.abort();
        }
    }

    /// Starts a request, or holds one whose body is still to come. Err is
    /// why it is refused.
    fn start(&self, req: GatewayHttpReq, out: &mpsc::Sender<HubFrame>) -> Result<(), String> {
        let req_id = req.req_id;
        // A second request under an id in flight is passed over: an end said
        // for it would end the first, which goes on untouched.
        if self.is_in_flight(&req_id) {
            if self.note_duplicate() {
                eprintln!("pill-hub: a sandbox sent a gateway request under an id already in flight; it is passed over (said once per sandbox link)");
            }
            return Ok(());
        }
        if req_id.is_empty() || req_id.len() > REQ_ID_MAX || !req_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err("the request's id is not one this hub takes".into());
        }
        // Where the gateway is, now: where it cannot be reached, the request
        // is refused before anything of it is read, and nothing is dialled.
        let base = self.dialler.base.or_refusal()?;
        check_method(&req.method).and_then(|()| check_path(&req.path_and_query))?;
        let body = if req.body_chunked {
            None
        } else {
            let too_large = || format!("an inline request body over {} KiB is refused: a larger one comes in pieces", REQ_INLINE_MAX / 1024);
            // Measured before it is decoded: an oversized body is never decoded.
            if req.body_b64.len() > b64_max_len(REQ_INLINE_MAX) {
                return Err(too_large());
            }
            let bytes = b64_decode(&req.body_b64).map_err(|why| format!("the request's body could not be read: {why}"))?;
            if bytes.len() > REQ_INLINE_MAX {
                return Err(too_large());
            }
            Some(Bytes::from(bytes))
        };
        let mut request = hyper::Request::builder().method(req.method.as_str()).uri(format!("{base}{}", req.path_and_query));
        for (name, value) in strip_hop_by_hop(&req.headers) {
            request = request.header(name, value);
        }
        let request = request.body(()).map_err(|err| format!("the request could not be made: {err}"))?;

        let mut in_flight = self.requests();
        if in_flight.contains_key(&req_id) {
            return Ok(());
        }
        if in_flight.len() >= self.max_in_flight {
            return Err(format!("more than {} gateway requests in flight", self.max_in_flight));
        }
        let generation = self.generations.fetch_add(1, Ordering::Relaxed);
        // Spawned with the map held: the task takes itself out when done,
        // never before it is in.
        let (abort, body) = match body {
            Some(body) => (self.send(request, move || Upload::Whole(body), &req_id, generation, out), Body::Sent),
            None => {
                let watch = tokio::spawn(watch_held(self.in_flight.clone(), req_id.clone(), generation, self.body_idle, self.body_upload, out.clone()));
                (watch.abort_handle(), Body::Held(Box::new(Held { request, path_and_query: req.path_and_query, pieces: Vec::new(), heard: Instant::now() })))
            }
        };
        in_flight.insert(req_id, InFlight { generation, abort, body, received: 0, budget: self.buffered.clone() });
        Ok(())
    }

    /// Sends `request` to the gateway on a task of its own, its body made
    /// there: a held one is put together off the link's reader.
    fn send(&self, request: hyper::Request<()>, upload: impl FnOnce() -> Upload + Send + 'static, req_id: &str, generation: u64, out: &mpsc::Sender<HubFrame>) -> tokio::task::AbortHandle {
        let (dialler, req_id, out, in_flight) = (self.dialler.clone(), req_id.to_owned(), out.clone(), self.in_flight.clone());
        tokio::spawn(async move { forward(dialler, request, upload(), req_id, generation, out, in_flight).await }).abort_handle()
    }

    fn is_in_flight(&self, req_id: &str) -> bool {
        self.requests().contains_key(req_id)
    }

    /// A piece of a chunked body: held, or passed on once the body is
    /// streamed. Never waits: a gateway that does not take a streamed body as
    /// fast as it comes ends the request instead. Err is why the request
    /// ended.
    fn body_piece(&self, req_id: &str, data_b64: &str, out: &mpsc::Sender<HubFrame>) -> Result<(), String> {
        if !self.is_in_flight(req_id) {
            return Ok(());
        }
        let too_large = || format!("a piece of a request body over {} KiB is refused", REQ_CHUNK / 1024);
        // Measured before it is decoded: an oversized piece is never decoded.
        let piece = if data_b64.len() > b64_max_len(REQ_CHUNK) {
            Err(too_large())
        } else {
            match b64_decode(data_b64) {
                Ok(bytes) if bytes.len() <= REQ_CHUNK => Ok(bytes),
                Ok(_) => Err(too_large()),
                Err(why) => Err(format!("a piece of the request's body could not be read: {why}")),
            }
        };
        let taken = piece.and_then(|piece| {
            let mut in_flight = self.requests();
            let Some(request) = in_flight.get_mut(req_id) else { return Ok(()) };
            self.take_piece(request, piece, req_id, out)
        });
        taken.or_else(|why| self.end_for(req_id, why))
    }

    /// `piece`, counted and taken into `request`. Err is why the request
    /// cannot go on.
    fn take_piece(&self, request: &mut InFlight, piece: Vec<u8>, req_id: &str, out: &mpsc::Sender<HubFrame>) -> Result<(), String> {
        let len = piece.len();
        // An empty piece is nothing of the body, and never keeps it waited
        // for; one after the body was sent is for nobody. Neither is counted.
        if len == 0 || matches!(request.body, Body::Sent) {
            return Ok(());
        }
        if request.received + len > REQ_BODY_MAX {
            return Err(format!("a request body over {} MiB is not passed to the gateway", REQ_BODY_MAX / (1024 * 1024)));
        }
        if self.buffered.fetch_add(len, Ordering::AcqRel) + len > self.max_buffered {
            self.buffered.fetch_sub(len, Ordering::AcqRel);
            return Err(format!("the sandbox's request bodies in flight are over {} MiB together: this one is not passed to the gateway", self.max_buffered / (1024 * 1024)));
        }
        // Counted in the budget from here, given back when the request
        // leaves the map.
        request.received += len;
        match &mut request.body {
            Body::Sent => Ok(()),
            Body::Held(held) => {
                held.push(piece);
                if request.received > self.defer_start_max {
                    self.dial(request, false, req_id, out)?;
                }
                Ok(())
            }
            Body::Streaming(pieces) => match pieces.try_send(Piece::Data(Bytes::from(piece))) {
                // Closed: the gateway answered without reading the rest, and
                // nobody waits for it.
                Ok(()) | Err(mpsc::error::TrySendError::Closed(_)) => Ok(()),
                Err(mpsc::error::TrySendError::Full(_)) => Err("the gateway did not take the request's body as it came".to_owned()),
            },
        }
    }

    /// A chunked body is whole: one held is sent now. Err is why the request
    /// ended.
    fn body_end(&self, req_id: &str, out: &mpsc::Sender<HubFrame>) -> Result<(), String> {
        let ended = {
            let mut in_flight = self.requests();
            let Some(request) = in_flight.get_mut(req_id) else { return Ok(()) };
            if matches!(request.body, Body::Held(_)) {
                self.dial(request, true, req_id, out)
            } else {
                match std::mem::replace(&mut request.body, Body::Sent) {
                    Body::Streaming(pieces) => match pieces.try_send(Piece::End) {
                        Ok(()) | Err(mpsc::error::TrySendError::Closed(_)) => Ok(()),
                        Err(mpsc::error::TrySendError::Full(_)) => Err("the gateway did not take the request's body as it came".to_owned()),
                    },
                    Body::Sent | Body::Held(_) => Ok(()),
                }
            }
        };
        ended.or_else(|why| self.end_for(req_id, why))
    }

    /// Dials the gateway for a request whose body was held: `is_whole`, the
    /// body goes as one, its length said; else what came so far goes first
    /// and the rest is streamed as it comes. Where the gateway is, is asked
    /// again: it may have been lost while the body came, and then nothing is
    /// dialled. Called with the map held, so the watch for a body that stops
    /// coming ([`watch_held`]) either ended the request before or finds it
    /// held no more.
    fn dial(&self, request: &mut InFlight, is_whole: bool, req_id: &str, out: &mpsc::Sender<HubFrame>) -> Result<(), String> {
        let base = self.dialler.base.or_refusal()?;
        let Body::Held(held) = std::mem::replace(&mut request.body, Body::Sent) else { return Ok(()) };
        let Held { request: mut head, path_and_query, pieces, .. } = *held;
        *head.uri_mut() = format!("{base}{path_and_query}").parse().map_err(|err| format!("the request could not be made: {err}"))?;
        request.abort.abort();
        request.abort = if is_whole {
            self.send(head, move || Upload::Whole(whole(pieces)), req_id, request.generation, out)
        } else {
            // Room for all that is held, besides a whole capped body.
            let (tx, rx) = mpsc::channel(BODY_QUEUE + pieces.len());
            for piece in pieces {
                let sent = tx.try_send(Piece::Data(Bytes::from(piece)));
                debug_assert!(sent.is_ok(), "the queue has room for every held piece");
            }
            request.body = Body::Streaming(tx);
            let (idle, id) = (self.body_idle, req_id.to_owned());
            self.send(head, move || Upload::Pieces(chunked_body(rx, idle, id)), req_id, request.generation, out)
        };
        Ok(())
    }
}

/// Whether a frame is the tunnel's.
fn is_tunnels(frame: &NodeFrame) -> bool {
    matches!(frame, NodeFrame::GatewayHttpReq(_) | NodeFrame::GatewayHttpReqChunk(_) | NodeFrame::GatewayHttpReqEnd(_) | NodeFrame::GatewayHttpCancel(_))
}

/// The end of a request, as the sandbox is told it.
fn ended(req_id: String, error: Option<String>) -> HubFrame {
    HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id, error })
}

/// Why a body whose next piece took longer than `idle` ends its request.
/// Said in the log with how much of it came.
fn stalled(req_id: &str, received: usize, idle: Duration) -> String {
    eprintln!("pill-hub: gateway tunnel request {req_id} body stalled after {received} B (no piece for {} s)", idle.as_secs_f32());
    format!("{BODY_STALLED} {} s", idle.as_secs_f32())
}

/// Why a body that came for `upload` and was still not whole ends its
/// request. Said in the log too; in [`BODY_CUT`]'s words, since it is tried
/// again as a cut one is.
fn overdue(req_id: &str, received: usize, upload: Duration) -> String {
    eprintln!("pill-hub: gateway tunnel request {req_id} body not whole after {received} B in {} s", upload.as_secs_f32());
    format!("{BODY_CUT}: it was not whole within {} s", upload.as_secs_f32())
}

/// Ends the request of `generation` once its body, still held, had no piece
/// for `idle`, or was not whole within `upload`: its slot and bytes given
/// back, the gateway never dialled. What it finds in the map decides,
/// whenever it wakes: a request dialled, ended or replaced since is left
/// alone.
async fn watch_held(in_flight: InFlightMap, req_id: String, generation: u64, idle: Duration, upload: Duration, out: mpsc::Sender<HubFrame>) {
    let cap = Instant::now() + upload;
    let mut due = (Instant::now() + idle).min(cap);
    let (received, is_overdue) = loop {
        tokio::time::sleep_until(due).await;
        let mut in_flight = in_flight.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(request) = in_flight.get(&req_id).filter(|request| request.generation == generation) else { return };
        let Body::Held(held) = &request.body else { return };
        due = (held.heard + idle).min(cap);
        if Instant::now() >= due {
            let received = request.received;
            in_flight.remove(&req_id);
            break (received, due == cap);
        }
    };
    let why = if is_overdue { overdue(&req_id, received, upload) } else { stalled(&req_id, received, idle) };
    let _ = out.send(ended(req_id, Some(why))).await;
}

/// A body sent as one, its length said.
fn sized(body: Bytes) -> ReqBody {
    Full::new(body).map_err(|never| match never {}).boxed_unsync()
}

/// A body made of the pieces that come through `rx`. Its end is said
/// ([`Piece::End`]); a body whose sender goes without saying it is cut, so a
/// half-sent body never reaches the gateway as if it were whole. A body
/// whose next piece takes longer than `idle` is cut too, which ends its
/// request and frees its slot.
fn chunked_body(rx: mpsc::Receiver<Piece>, idle: Duration, req_id: String) -> ReqBody {
    let stream = futures_util::stream::unfold(Some((rx, 0)), move |state| {
        let req_id = req_id.clone();
        async move {
            let (mut rx, received) = state?;
            match tokio::time::timeout(idle, rx.recv()).await {
                Ok(Some(Piece::Data(bytes))) => {
                    let received = received + bytes.len();
                    Some((Ok(Frame::data(bytes)), Some((rx, received))))
                }
                Ok(Some(Piece::End)) => None,
                Ok(None) => Some((Err(std::io::Error::other(BODY_CUT)), None)),
                Err(_) => Some((Err(std::io::Error::other(stalled(&req_id, received, idle))), None)),
            }
        }
    });
    BodyExt::boxed_unsync(StreamBody::new(stream))
}

/// One request to the gateway, and its answer back as frames.
async fn forward(dialler: Dialler, request: hyper::Request<()>, upload: Upload, req_id: String, generation: u64, out: mpsc::Sender<HubFrame>, in_flight: InFlightMap) {
    let end = run(&dialler, request, upload, &req_id, &out).await;
    // Out of the map first: a cancel that comes after the end finds nothing.
    {
        let mut in_flight = in_flight.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Ended already, its end said or not wanted: nothing more is.
        if in_flight.get(&req_id).is_none_or(|request| request.generation != generation) {
            return;
        }
        in_flight.remove(&req_id);
    }
    let _ = out.send(ended(req_id, end.err())).await;
}

async fn run(dialler: &Dialler, request: hyper::Request<()>, upload: Upload, req_id: &str, out: &mpsc::Sender<HubFrame>) -> Result<(), String> {
    let response = dialler.answer(request, upload, req_id).await?;
    let headers: Vec<(String, String)> =
        response.headers().iter().filter_map(|(name, value)| value.to_str().ok().map(|value| (name.as_str().to_owned(), value.to_owned()))).collect();
    let head = GatewayHttpHead { req_id: req_id.to_owned(), status: response.status().as_u16(), headers: strip_hop_by_hop(&headers) };
    out.send(HubFrame::GatewayHttpHead(head)).await.map_err(|_| "the sandbox's link is gone".to_owned())?;
    let mut body = response.into_body();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|err| format!("the gateway's answer was cut: {}", chain(&err)))?;
        let Ok(data) = frame.into_data() else { continue };
        // Each piece leaves as it is read: an event stream is never held.
        for piece in data.chunks(RESP_CHUNK) {
            let chunk = GatewayHttpChunk { req_id: req_id.to_owned(), data_b64: b64_encode(piece) };
            out.send(HubFrame::GatewayHttpChunk(chunk)).await.map_err(|_| "the sandbox's link is gone".to_owned())?;
        }
    }
    Ok(())
}

/// An error and every error under it, as one line: the client's own says
/// little (`error from user's Body stream`) without what caused it.
fn chain(err: &dyn std::error::Error) -> String {
    let mut text = err.to_string();
    let mut under = err.source();
    while let Some(cause) = under {
        let said = cause.to_string();
        if !text.contains(&said) {
            text.push_str(": ");
            text.push_str(&said);
        }
        under = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::sandbox_tunnel::{GatewayHttpCancel, GatewayHttpReqChunk, GatewayHttpReqEnd};
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};

    const SOON: Duration = Duration::from_secs(5);

    /// The external gateway address a forwarder is made for: loopback as
    /// it is, a wildcard as the same family's loopback, nothing else.
    #[test]
    fn a_models_address_is_taken_on_loopback_and_a_wildcard_is_made_loopback() {
        assert_eq!(tunnel_base("http://127.0.0.1:4100").unwrap(), "http://127.0.0.1:4100");
        assert_eq!(tunnel_base("http://127.0.0.1:4100/").unwrap(), "http://127.0.0.1:4100");
        assert_eq!(tunnel_base("http://[::1]:4100").unwrap(), "http://[::1]:4100");
        assert_eq!(tunnel_base("http://0.0.0.0:4100").unwrap(), "http://127.0.0.1:4100");
        assert_eq!(tunnel_base("http://[::]:4100/").unwrap(), "http://[::1]:4100");
        for refused in [
            "http://100.64.0.10:7422",
            "http://10.0.0.1:4100",
            "http://[fd7a:115c:a1e0::1]:4100",
            "http://localhost:4100",
            "http://gateway.internal:4100",
            "https://127.0.0.1:4100",
            "http://user@127.0.0.1:4100",
            "http://127.0.0.1:4100/v1",
            "http://127.0.0.1:4100/?_token=x",
            "http://0.0.0.0:4100/v1",
            "127.0.0.1:4100",
            "",
        ] {
            assert!(tunnel_base(refused).is_err(), "{refused:?} was taken");
        }
        // What it gives, a forwarder is made with.
        for taken in ["http://0.0.0.0:4100", "http://[::]:4100", "http://127.0.0.1:4100"] {
            GatewayTunnelForwarder::new(&tunnel_base(taken).unwrap()).unwrap();
        }
    }

    /// What is said of a refused address never carries its user, password
    /// or query: it is shown to every thread (`places.targets`).
    #[test]
    fn a_refused_address_is_said_without_its_secrets() {
        for secret in [
            "http://user:s3cr3t@127.0.0.1:4100",
            "http://127.0.0.1:4100/?_token=s3cr3t",
            "http://u:s3cr3t@100.64.0.10:7422/?k=s3cr3t",
            "https://user:s3cr3t@127.0.0.1:4100",
            "http://127.0.0.1:4100/v1?_token=s3cr3t",
            "not a url @ s3cr3t ?",
        ] {
            let why = tunnel_base(secret).unwrap_err();
            assert!(!why.contains("s3cr3t"), "{secret:?}: {why}");
            let why = GatewayTunnelForwarder::new(secret).unwrap_err();
            assert!(!why.contains("s3cr3t"), "{secret:?}: {why}");
        }
        // The host and port are still said, to find the setting by.
        let why = tunnel_base("http://user:s3cr3t@100.64.0.10:7422").unwrap_err();
        assert!(why.contains("http://100.64.0.10:7422"), "{why}");
    }

    /// The forwarder itself never takes anything but a loopback IP.
    #[test]
    fn a_forwarder_is_made_only_for_a_loopback_ip() {
        for refused in ["http://0.0.0.0:4100", "http://[::]:4100", "http://100.64.0.10:7422", "http://localhost:4100", "https://127.0.0.1:1", "http://127.0.0.1:1/v1"] {
            assert!(GatewayTunnelForwarder::new(refused).is_err(), "{refused:?} was taken");
        }
        GatewayTunnelForwarder::new("http://[::1]:4100").unwrap();
    }

    /// What a stand-in gateway was sent: the head's lines and the body.
    #[derive(Debug)]
    struct Seen {
        line: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    /// Read one request, its body whole (sized or chunked).
    async fn read_request(reader: &mut BufReader<TcpStream>) -> Seen {
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let mut headers = Vec::new();
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).await.unwrap();
            let header = header.trim_end().to_owned();
            if header.is_empty() {
                break;
            }
            let (name, value) = header.split_once(':').unwrap();
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
        let get = |name: &str| headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
        let mut body = Vec::new();
        if let Some(length) = get("content-length") {
            body.resize(length.parse().unwrap(), 0);
            reader.read_exact(&mut body).await.unwrap();
        } else if get("transfer-encoding").is_some_and(|v| v.contains("chunked")) {
            loop {
                let mut size = String::new();
                reader.read_line(&mut size).await.unwrap();
                let size = usize::from_str_radix(size.trim(), 16).unwrap();
                let mut piece = vec![0; size + 2];
                reader.read_exact(&mut piece).await.unwrap();
                if size == 0 {
                    break;
                }
                body.extend_from_slice(&piece[..size]);
            }
        }
        Seen { line: line.trim_end().to_owned(), headers, body }
    }

    async fn next(rx: &mut mpsc::Receiver<HubFrame>) -> HubFrame {
        tokio::time::timeout(SOON, rx.recv()).await.expect("a frame in time").expect("the forwarder is there")
    }

    fn req(id: &str, method: &str, path: &str, body: &[u8]) -> NodeFrame {
        NodeFrame::GatewayHttpReq(GatewayHttpReq {
            req_id: id.into(),
            method: method.into(),
            path_and_query: path.into(),
            headers: vec![
                ("authorization".into(), "Bearer turn-scoped-token".into()),
                ("content-type".into(), "application/json".into()),
                ("anthropic-version".into(), "2023-06-01".into()),
                ("connection".into(), "x-hop".into()),
                ("x-hop".into(), "dropped".into()),
                ("te".into(), "trailers".into()),
            ],
            body_b64: b64_encode(body),
            body_chunked: false,
        })
    }

    #[test]
    fn only_a_loopback_http_gateway_is_taken() {
        for good in ["http://127.0.0.1:4100", "http://127.0.0.1:4100/", "http://127.0.0.2:9", "http://[::1]:80"] {
            assert!(GatewayTunnelForwarder::new(good).is_ok(), "{good}");
        }
        for bad in ["https://127.0.0.1:1", "http://10.0.0.1:1", "http://example.com", "http://localhost:9", "http://user@127.0.0.1:1", "http://127.0.0.1:1/v1", "127.0.0.1:1", ""] {
            assert!(GatewayTunnelForwarder::new(bad).is_err(), "{bad}");
        }
    }

    /// A stand-in gateway answering `ok` to every request, counting the
    /// connections it was dialled on.
    async fn counting_gateway() -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let dialled = Arc::new(AtomicUsize::new(0));
        let count = dialled.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { return };
                count.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut reader = BufReader::new(stream);
                    let _ = read_request(&mut reader).await;
                    let mut stream = reader.into_inner();
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok").await;
                });
            }
        });
        (base, dialled)
    }

    /// The status a request is answered with, or the error it ends with.
    async fn answered(forwarder: &GatewayTunnelForwarder, id: &str, out: &mpsc::Sender<HubFrame>, rx: &mut mpsc::Receiver<HubFrame>) -> Result<u16, String> {
        assert!(forwarder.handle(req(id, "POST", "/v1/messages", b"{}"), out).await.is_none());
        let mut status = None;
        loop {
            match next(rx).await {
                HubFrame::GatewayHttpHead(head) if head.req_id == id => status = Some(head.status),
                HubFrame::GatewayHttpEnd(end) if end.req_id == id => {
                    return match (status, end.error) {
                        (Some(status), None) => Ok(status),
                        (_, Some(why)) => Err(why),
                        (None, None) => Err("ended with no head".into()),
                    }
                }
                _ => {}
            }
        }
    }

    /// A forwarder made from what the hub says of its gateway now sends each
    /// request where it says then: while it says the gateway cannot be
    /// reached, a request is refused with why and nothing is dialled, not
    /// even the loopback port it was reached on before (another program may
    /// hold it, and would be sent the thread's token); once it says the
    /// gateway can be reached again, the same forwarder sends again.
    #[tokio::test]
    async fn a_live_forwarder_stops_sending_while_the_gateway_cannot_be_reached_and_sends_again_once_it_can() {
        let (base, dialled) = counting_gateway().await;
        let live = Arc::new(RwLock::new(Ok(base.clone())));
        let forwarder = GatewayTunnelForwarder::from_live(live.clone());
        let (out, mut rx) = mpsc::channel(16);
        assert_eq!(answered(&forwarder, "a1", &out, &mut rx).await, Ok(200));
        assert_eq!(dialled.load(Ordering::SeqCst), 1);

        // The gateway lost its loopback listener: another program holds the
        // port now, and is never dialled.
        let (squatter, squatted) = counting_gateway().await;
        let why = format!("the gateway could not listen on {} (Address already in use)", squatter.trim_start_matches("http://"));
        *live.write().unwrap() = Err(why.clone());
        let refused = answered(&forwarder, "a2", &out, &mut rx).await.unwrap_err();
        assert!(refused.contains(crate::sandbox_links::NO_MODEL_ACCESS) && refused.contains(&why), "{refused}");
        assert_eq!(forwarder.base(), Err(why));
        // A base off loopback, however it got there, is refused too.
        *live.write().unwrap() = Ok("http://10.0.0.1:1".into());
        let refused = answered(&forwarder, "a3", &out, &mut rx).await.unwrap_err();
        assert!(refused.contains("loopback"), "{refused}");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!((dialled.load(Ordering::SeqCst), squatted.load(Ordering::SeqCst)), (1, 0), "a refused request was dialled");
        assert_eq!(forwarder.in_flight(), 0);

        // A gateway started again that has the listener: the same forwarder
        // sends there again.
        *live.write().unwrap() = Ok(format!("{base}/"));
        assert_eq!(answered(&forwarder, "a4", &out, &mut rx).await, Ok(200));
        assert_eq!((dialled.load(Ordering::SeqCst), squatted.load(Ordering::SeqCst)), (2, 0));
    }

    #[test]
    fn a_base_is_checked_as_a_forwarder_checks_it() {
        assert_eq!(GatewayTunnelForwarder::validate_base("http://127.0.0.1:4100/").unwrap(), "http://127.0.0.1:4100");
        assert_eq!(GatewayTunnelForwarder::validate_base("http://[::1]:4100").unwrap(), "http://[::1]:4100");
        for bad in ["http://0.0.0.0:4100", "http://100.64.0.10:7422", "http://localhost:4100", "http://u@127.0.0.1:1", "http://127.0.0.1:1/v1"] {
            assert!(GatewayTunnelForwarder::validate_base(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn a_request_off_the_gateways_origin_never_leaves_the_hub() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let forwarder = GatewayTunnelForwarder::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        for (i, path) in ["http://evil.example/x", "//evil.example/x", "/a/../admin", "/a@evil.example", "/%2e%2e/x", "/x\r\nHost: evil", "v1/messages"].iter().enumerate() {
            assert!(forwarder.handle(req(&format!("r{i}"), "POST", path, b"{}"), &out).await.is_none());
            match next(&mut rx).await {
                HubFrame::GatewayHttpEnd(end) => assert!(end.error.is_some_and(|e| e.contains("refused")), "{path}"),
                other => panic!("{other:?}"),
            }
        }
        assert!(forwarder.handle(req("m", "CONNECT", "/", b""), &out).await.is_none());
        assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpEnd(GatewayHttpEnd { error: Some(_), .. })));
        assert!(forwarder.handle(req("bad id!", "POST", "/v1/messages", b""), &out).await.is_none());
        assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpEnd(GatewayHttpEnd { error: Some(_), .. })));
        // Nothing dialled the gateway.
        assert!(tokio::time::timeout(Duration::from_millis(200), listener.accept()).await.is_err());
        assert_eq!(forwarder.in_flight(), 0);
        // A frame that is not the tunnel's is given back.
        assert!(forwarder.handle(NodeFrame::Unknown, &out).await.is_some());
    }

    #[tokio::test]
    async fn an_event_stream_comes_back_piece_by_piece_with_its_credentials_passed_and_hops_dropped() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let forwarder = GatewayTunnelForwarder::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let (out, mut rx) = mpsc::channel(64);
        // The gateway writes each event only once the one before it reached
        // the sandbox's side: nothing is held back anywhere between.
        let (go_tx, mut go_rx) = mpsc::channel::<()>(4);
        let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let seen = read_request(&mut reader).await;
            let _ = seen_tx.send(seen);
            let mut stream = reader.into_inner();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: keep-alive, x-resp-hop\r\nX-Resp-Hop: 1\r\nX-Request-Id: abc\r\nTransfer-Encoding: chunked\r\n\r\n")
                .await
                .unwrap();
            for event in ["data: one\n\n", "data: two\n\n", "data: three\n\n"] {
                stream.write_all(format!("{:x}\r\n{event}\r\n", event.len()).as_bytes()).await.unwrap();
                stream.flush().await.unwrap();
                if go_rx.recv().await.is_none() {
                    return;
                }
            }
            stream.write_all(b"0\r\n\r\n").await.unwrap();
        });
        assert!(forwarder.handle(req("sse1", "POST", "/v1/messages?beta=true", br#"{"stream":true}"#), &out).await.is_none());
        let head = match next(&mut rx).await {
            HubFrame::GatewayHttpHead(head) => head,
            other => panic!("{other:?}"),
        };
        assert_eq!((head.req_id.as_str(), head.status), ("sse1", 200));
        let names: Vec<String> = head.headers.iter().map(|(n, _)| n.to_ascii_lowercase()).collect();
        assert!(names.contains(&"content-type".to_owned()) && names.contains(&"x-request-id".to_owned()), "{names:?}");
        assert!(!names.iter().any(|n| n == "connection" || n == "x-resp-hop" || n == "transfer-encoding"), "{names:?}");
        for event in ["data: one\n\n", "data: two\n\n", "data: three\n\n"] {
            match next(&mut rx).await {
                HubFrame::GatewayHttpChunk(chunk) => assert_eq!(b64_decode(&chunk.data_b64).unwrap(), event.as_bytes()),
                other => panic!("{other:?}"),
            }
            go_tx.send(()).await.unwrap();
        }
        assert_eq!(next(&mut rx).await, HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: "sse1".into(), error: None }));
        let seen = seen_rx.await.unwrap();
        assert_eq!(seen.line, "POST /v1/messages?beta=true HTTP/1.1");
        assert_eq!(seen.body, br#"{"stream":true}"#);
        let get = |name: &str| seen.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
        assert_eq!(get("authorization"), Some("Bearer turn-scoped-token"));
        assert_eq!(get("anthropic-version"), Some("2023-06-01"));
        assert!(get("x-hop").is_none() && get("te").is_none(), "{:?}", seen.headers);
        assert!(get("host").is_some_and(|h| h.starts_with("127.0.0.1:")), "the gateway's own host: {:?}", seen.headers);
        assert_eq!(forwarder.in_flight(), 0);
    }

    #[tokio::test]
    async fn a_chunked_body_reaches_the_gateway_whole() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let forwarder = GatewayTunnelForwarder::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let seen = read_request(&mut reader).await;
            let _ = seen_tx.send(seen);
            reader.into_inner().write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await.unwrap();
        });
        let body: Vec<u8> = (0..REQ_CHUNK * 2 + 99).map(|i| (i % 251) as u8).collect();
        let mut frame = req("big", "POST", "/v1/messages", b"");
        if let NodeFrame::GatewayHttpReq(req) = &mut frame {
            req.body_b64.clear();
            req.body_chunked = true;
        }
        forwarder.handle(frame, &out).await;
        for piece in body.chunks(REQ_CHUNK) {
            forwarder.handle(NodeFrame::GatewayHttpReqChunk(GatewayHttpReqChunk { req_id: "big".into(), data_b64: b64_encode(piece) }), &out).await;
        }
        forwarder.handle(NodeFrame::GatewayHttpReqEnd(GatewayHttpReqEnd { req_id: "big".into() }), &out).await;
        assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpHead(GatewayHttpHead { status: 200, .. })));
        assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpChunk(_)));
        assert_eq!(next(&mut rx).await, HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: "big".into(), error: None }));
        assert_eq!(seen_rx.await.unwrap().body, body);
    }

    #[tokio::test]
    async fn a_cancel_stops_the_request_to_the_gateway_and_cancel_all_stops_every_one() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let forwarder = GatewayTunnelForwarder::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        // The gateway starts an endless stream, then waits for its client to go.
        let (closed_tx, mut closed_rx) = mpsc::channel::<()>(4);
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { return };
                let closed = closed_tx.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(stream);
                    read_request(&mut reader).await;
                    let mut stream = reader.into_inner();
                    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n6\r\ndata:\n\r\n").await.unwrap();
                    let mut sink = [0u8; 64];
                    // Zero bytes read: the hub let go of the request.
                    while stream.read(&mut sink).await.is_ok_and(|n| n > 0) {}
                    let _ = closed.send(()).await;
                });
            }
        });
        forwarder.handle(req("c1", "POST", "/v1/messages", b"{}"), &out).await;
        assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpHead(_)));
        assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpChunk(_)));
        assert_eq!(forwarder.in_flight(), 1);
        forwarder.handle(NodeFrame::GatewayHttpCancel(GatewayHttpCancel { req_id: "c1".into() }), &out).await;
        assert_eq!(forwarder.in_flight(), 0);
        tokio::time::timeout(SOON, closed_rx.recv()).await.expect("the gateway saw the request go");

        for id in ["d1", "d2"] {
            forwarder.handle(req(id, "POST", "/v1/messages", b"{}"), &out).await;
            assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpHead(_)));
            assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpChunk(_)));
        }
        assert_eq!(forwarder.in_flight(), 2);
        forwarder.cancel_all();
        assert_eq!(forwarder.in_flight(), 0);
        for _ in 0..2 {
            tokio::time::timeout(SOON, closed_rx.recv()).await.expect("the gateway saw every request go");
        }
        // Nothing more is said of a cancelled request.
        assert!(tokio::time::timeout(Duration::from_millis(200), rx.recv()).await.is_err());
    }

    #[tokio::test]
    async fn a_gateway_that_is_not_there_ends_the_request_with_its_error() {
        // The port a held connection was made from: nothing ever listened
        // there, so a dial is refused at once, and no other test is given it
        // while both ends are kept. Not one only bound: macOS says nothing to
        // a dial there. Bound by hand: the system may give a port it picks by
        // itself to another connection too.
        let peer = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind(([127, 0, 0, 1], 0).into()).unwrap();
        let held = held.connect(peer.local_addr().unwrap()).await.unwrap();
        let port = held.local_addr().unwrap().port();
        let forwarder = GatewayTunnelForwarder::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let (out, mut rx) = mpsc::channel(4);
        forwarder.handle(req("gone", "GET", "/v1/models", b""), &out).await;
        match next(&mut rx).await {
            HubFrame::GatewayHttpEnd(end) => assert!(end.error.is_some_and(|e| e.contains("did not answer"))),
            other => panic!("{other:?}"),
        }
        assert_eq!(forwarder.in_flight(), 0);
    }

    /// A stand-in gateway that takes connections, reads all it is sent and
    /// never answers. Says each connection it saw go.
    async fn holding_gateway() -> (String, mpsc::Receiver<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut sink = [0u8; 16 * 1024];
                    while stream.read(&mut sink).await.is_ok_and(|n| n > 0) {}
                    let _ = tx.send(()).await;
                });
            }
        });
        (base, rx)
    }

    /// A stand-in gateway that answers every request with the start of an
    /// endless event stream, and says each connection it saw go.
    async fn streaming_gateway() -> (String, mpsc::Receiver<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { return };
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(stream);
                    read_request(&mut reader).await;
                    let mut stream = reader.into_inner();
                    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n6\r\ndata:\n\r\n").await.unwrap();
                    let mut sink = [0u8; 64];
                    while stream.read(&mut sink).await.is_ok_and(|n| n > 0) {}
                    let _ = tx.send(()).await;
                });
            }
        });
        (base, rx)
    }

    fn chunked(id: &str) -> NodeFrame {
        let mut frame = req(id, "POST", "/v1/messages", b"");
        if let NodeFrame::GatewayHttpReq(req) = &mut frame {
            req.body_b64.clear();
            req.body_chunked = true;
        }
        frame
    }

    fn piece(id: &str, data_b64: String) -> NodeFrame {
        NodeFrame::GatewayHttpReqChunk(GatewayHttpReqChunk { req_id: id.into(), data_b64 })
    }

    async fn ended_with_error(rx: &mut mpsc::Receiver<HubFrame>, id: &str) -> String {
        match next(rx).await {
            HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id, error: Some(error) }) if req_id == id => error,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn an_inline_body_over_its_cap_is_refused_before_or_after_it_is_decoded() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let forwarder = GatewayTunnelForwarder::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        // Longer than any body of the cap encodes to: never decoded.
        let mut frame = req("inline1", "POST", "/v1/messages", b"");
        if let NodeFrame::GatewayHttpReq(req) = &mut frame {
            req.body_b64 = "A".repeat(b64_max_len(REQ_INLINE_MAX) + 4);
        }
        forwarder.handle(frame, &out).await;
        assert!(ended_with_error(&mut rx, "inline1").await.contains("inline"));
        // One byte over the cap encodes to the same length: refused once decoded.
        let over = vec![1u8; REQ_INLINE_MAX + 1];
        assert!(b64_encode(&over).len() <= b64_max_len(REQ_INLINE_MAX));
        forwarder.handle(req("inline2", "POST", "/v1/messages", &over), &out).await;
        assert!(ended_with_error(&mut rx, "inline2").await.contains("inline"));
        assert!(tokio::time::timeout(Duration::from_millis(200), listener.accept()).await.is_err(), "nothing reached the gateway");
        assert_eq!(forwarder.in_flight(), 0);
    }

    #[tokio::test]
    async fn a_piece_over_its_cap_ends_its_request() {
        let (base, _closed) = holding_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        forwarder.handle(chunked("p1"), &out).await;
        assert_eq!(forwarder.in_flight(), 1);
        forwarder.handle(piece("p1", "A".repeat(b64_max_len(REQ_CHUNK) + 4)), &out).await;
        assert!(ended_with_error(&mut rx, "p1").await.contains("piece"));
        forwarder.handle(chunked("p2"), &out).await;
        forwarder.handle(piece("p2", b64_encode(&vec![2u8; REQ_CHUNK + 1])), &out).await;
        assert!(ended_with_error(&mut rx, "p2").await.contains("piece"));
        assert_eq!(forwarder.in_flight(), 0);
    }

    #[tokio::test]
    async fn a_chunked_body_over_the_total_cap_ends_its_request_and_handle_never_waits() {
        let (base, _closed) = holding_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        forwarder.handle(chunked("t1"), &out).await;
        let full = b64_encode(&vec![7u8; REQ_CHUNK]);
        for _ in 0..REQ_BODY_MAX / REQ_CHUNK {
            // Each returns at once, however the gateway reads.
            tokio::time::timeout(Duration::from_secs(5), forwarder.handle(piece("t1", full.clone()), &out)).await.expect("handle never waits on the gateway");
        }
        assert!(rx.try_recv().is_err(), "a body at the cap is still passed on");
        assert_eq!(forwarder.in_flight(), 1);
        forwarder.handle(piece("t1", b64_encode(b"one byte too many")), &out).await;
        assert!(ended_with_error(&mut rx, "t1").await.contains("MiB"));
        assert_eq!(forwarder.in_flight(), 0);
    }

    #[tokio::test]
    async fn a_second_request_under_an_id_in_flight_leaves_the_first_alone() {
        let (base, mut closed) = streaming_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        forwarder.handle(req("dup", "POST", "/v1/messages", b"{}"), &out).await;
        assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpHead(_)));
        assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpChunk(_)));
        forwarder.handle(req("dup", "POST", "/v1/other", b"{}"), &out).await;
        forwarder.handle(chunked("dup"), &out).await;
        assert!(tokio::time::timeout(Duration::from_millis(300), rx.recv()).await.is_err(), "no end is said for the id in flight");
        assert_eq!(forwarder.in_flight(), 1);
        assert!(tokio::time::timeout(Duration::from_millis(300), closed.recv()).await.is_err(), "the first request still runs");
        forwarder.cancel("dup");
        tokio::time::timeout(SOON, closed.recv()).await.expect("the first request ended only with its cancel");
    }

    #[tokio::test]
    async fn requests_past_the_cap_are_refused() {
        assert_eq!(HUB_MAX_IN_FLIGHT, 2 * MAX_IN_FLIGHT);
        let (base, _closed) = streaming_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_limits(BODY_IDLE_TIMEOUT, 2);
        let (out, mut rx) = mpsc::channel(16);
        for id in ["a1", "a2"] {
            forwarder.handle(req(id, "POST", "/v1/messages", b"{}"), &out).await;
            assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpHead(_)));
            assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpChunk(_)));
        }
        forwarder.handle(req("a3", "POST", "/v1/messages", b"{}"), &out).await;
        assert!(ended_with_error(&mut rx, "a3").await.contains("in flight"));
        assert_eq!(forwarder.in_flight(), 2);
        forwarder.cancel_all();
    }

    #[tokio::test]
    async fn a_cut_off_chunked_body_is_an_error_never_a_short_whole_one() {
        let (tx, rx) = mpsc::channel(4);
        let mut body = chunked_body(rx, Duration::from_secs(5), "cut".into());
        tx.send(Piece::Data(Bytes::from_static(b"half"))).await.unwrap();
        drop(tx);
        let first = body.frame().await.unwrap().unwrap();
        assert_eq!(first.into_data().unwrap(), Bytes::from_static(b"half"));
        assert!(body.frame().await.unwrap().is_err(), "a body whose end was never said is cut");
        // One whose end is said ends cleanly.
        let (tx, rx) = mpsc::channel(4);
        let mut body = chunked_body(rx, Duration::from_secs(5), "cut".into());
        tx.send(Piece::Data(Bytes::from_static(b"whole"))).await.unwrap();
        tx.send(Piece::End).await.unwrap();
        assert!(body.frame().await.unwrap().is_ok());
        assert!(body.frame().await.is_none());
    }

    #[tokio::test]
    async fn chunked_bodies_share_one_budget_and_give_it_back_when_they_end() {
        let (base, _closed) = holding_gateway().await;
        // Room for three pieces across every request together.
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_chunked_budget(3 * REQ_CHUNK);
        let (out, mut rx) = mpsc::channel(16);
        let full = b64_encode(&vec![9u8; REQ_CHUNK]);
        forwarder.handle(chunked("b1"), &out).await;
        forwarder.handle(chunked("b2"), &out).await;
        forwarder.handle(piece("b1", full.clone()), &out).await;
        forwarder.handle(piece("b1", full.clone()), &out).await;
        forwarder.handle(piece("b2", full.clone()), &out).await;
        assert_eq!(forwarder.buffered_bytes(), 3 * REQ_CHUNK);
        assert!(rx.try_recv().is_err(), "within the budget every piece is passed on");
        // One more piece on either request is past the shared budget: that
        // request ends, and what it held is given back.
        forwarder.handle(piece("b2", full.clone()), &out).await;
        let error = ended_with_error(&mut rx, "b2").await;
        assert!(error.contains("together"), "{error}");
        assert_eq!(forwarder.buffered_bytes(), 2 * REQ_CHUNK);
        assert_eq!(forwarder.in_flight(), 1);
        // A cancel gives back the rest.
        forwarder.cancel("b1");
        assert_eq!(forwarder.buffered_bytes(), 0);
        // And a fresh request has the whole budget again.
        forwarder.handle(chunked("b3"), &out).await;
        for _ in 0..3 {
            forwarder.handle(piece("b3", full.clone()), &out).await;
        }
        assert_eq!(forwarder.buffered_bytes(), 3 * REQ_CHUNK);
        assert!(rx.try_recv().is_err());
        // The link dropping gives back everything.
        forwarder.cancel_all();
        assert_eq!(forwarder.buffered_bytes(), 0);
        assert_eq!(MAX_FORWARDER_CHUNKED_BYTES, 256 * 1024 * 1024);
    }

    #[tokio::test]
    async fn a_request_under_an_id_in_flight_is_said_in_the_log_once_however_often_it_comes() {
        let (base, _closed) = streaming_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        forwarder.handle(req("same", "POST", "/v1/messages", b"{}"), &out).await;
        assert!(matches!(next(&mut rx).await, HubFrame::GatewayHttpHead(_)));
        for _ in 0..1000 {
            forwarder.handle(req("same", "POST", "/v1/messages", b"{}"), &out).await;
        }
        assert_eq!(forwarder.duplicate_ids(), 1000);
        // Said the first time only: every later one is counted, not logged.
        assert!(!forwarder.note_duplicate());
        assert_eq!(forwarder.in_flight(), 1);
        forwarder.cancel_all();
    }

    fn end(id: &str) -> NodeFrame {
        NodeFrame::GatewayHttpReqEnd(GatewayHttpReqEnd { req_id: id.into() })
    }

    /// A stand-in gateway that takes one request, says when it was dialled
    /// and what it was sent, and answers `ok`.
    async fn telling_gateway() -> (String, Arc<AtomicUsize>, mpsc::Receiver<Seen>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (dialled, (tx, rx)) = (Arc::new(AtomicUsize::new(0)), mpsc::channel(16));
        let count = dialled.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { return };
                count.fetch_add(1, Ordering::SeqCst);
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(stream);
                    let seen = read_request(&mut reader).await;
                    let _ = tx.send(seen).await;
                    let _ = reader.into_inner().write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok").await;
                });
            }
        });
        (base, dialled, rx)
    }

    async fn answered_ok(rx: &mut mpsc::Receiver<HubFrame>, id: &str) {
        assert!(matches!(next(rx).await, HubFrame::GatewayHttpHead(GatewayHttpHead { status: 200, .. })));
        assert!(matches!(next(rx).await, HubFrame::GatewayHttpChunk(_)));
        assert_eq!(next(rx).await, HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: id.into(), error: None }));
    }

    fn header<'a>(seen: &'a Seen, name: &str) -> Option<&'a str> {
        seen.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// Long enough for a gateway on this machine to have been dialled, were
    /// it going to be.
    async fn a_while() {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    /// The tunnel gives up on a stalled body before the gateway does (30 s,
    /// `pill-gateway`'s `head_ms`), whose `400` is never tried again.
    #[test]
    fn a_stalled_body_is_ended_here_before_the_gateway_ends_it() {
        assert_eq!(BODY_IDLE_TIMEOUT, Duration::from_secs(25));
        assert!(BODY_IDLE_TIMEOUT < Duration::from_secs(30));
        assert_eq!(BODY_UPLOAD_TIMEOUT, Duration::from_secs(600));
        assert_eq!(DEFER_START_MAX, 4 * 1024 * 1024);
    }

    /// The gateway is not dialled while a body within [`DEFER_START_MAX`] is
    /// still coming, and then is sent all of it at once, its length said.
    #[tokio::test]
    async fn a_held_body_is_sent_whole_with_its_length_once_its_end_comes() {
        let (base, dialled, mut seen) = telling_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        let body: Vec<u8> = (0..REQ_CHUNK * 2 + 99).map(|i| (i % 251) as u8).collect();
        forwarder.handle(chunked("held"), &out).await;
        for part in body.chunks(REQ_CHUNK) {
            forwarder.handle(piece("held", b64_encode(part)), &out).await;
        }
        a_while().await;
        assert_eq!((dialled.load(Ordering::SeqCst), forwarder.in_flight(), forwarder.buffered_bytes()), (0, 1, body.len()));
        forwarder.handle(end("held"), &out).await;
        answered_ok(&mut rx, "held").await;
        let seen = seen.recv().await.unwrap();
        assert_eq!(header(&seen, "content-length"), Some(body.len().to_string().as_str()));
        assert_eq!(header(&seen, "transfer-encoding"), None);
        assert_eq!(header(&seen, "authorization"), Some("Bearer turn-scoped-token"));
        assert_eq!(seen.line, "POST /v1/messages HTTP/1.1");
        assert!(seen.body == body, "the body, whole and in order");
        assert_eq!((dialled.load(Ordering::SeqCst), forwarder.in_flight(), forwarder.buffered_bytes()), (1, 0, 0));
    }

    /// A body in one piece, one with none, and one cut into crumbs arrive as
    /// they were; the crumbs are run together, so holding them costs little
    /// more than their bytes.
    #[tokio::test]
    async fn a_held_body_of_any_cut_arrives_as_it_was() {
        let (base, _, mut seen) = telling_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        for (id, parts) in [("one", vec!["whole"]), ("none", vec![]), ("crumbs", vec!["a"; 5000])] {
            forwarder.handle(chunked(id), &out).await;
            for part in &parts {
                forwarder.handle(piece(id, b64_encode(part.as_bytes())), &out).await;
            }
            if let Body::Held(held) = &forwarder.requests()[id].body {
                assert!(held.pieces.len() <= 1, "{id}: {} pieces", held.pieces.len());
            } else {
                panic!("{id}: held until its end");
            }
            forwarder.handle(end(id), &out).await;
            answered_ok(&mut rx, id).await;
            let seen = seen.recv().await.unwrap();
            assert_eq!(seen.body, parts.concat().as_bytes(), "{id}");
            // One with nothing in it says neither: a request with no body.
            let length = (!parts.is_empty()).then(|| parts.concat().len().to_string());
            assert_eq!(header(&seen, "content-length"), length.as_deref(), "{id}");
            assert_eq!(header(&seen, "transfer-encoding"), None, "{id}");
        }
    }

    /// The gateway lost while a body is held: its end (or the piece that
    /// would start it streaming) refuses the request, and nothing is dialled,
    /// not even where the gateway was as the request came.
    #[tokio::test]
    async fn a_gateway_lost_while_a_body_is_held_is_never_dialled() {
        let (base, dialled) = counting_gateway().await;
        let live = Arc::new(RwLock::new(Ok(base.clone())));
        let forwarder = GatewayTunnelForwarder::from_live(live.clone()).with_defer_start_max(8);
        let (out, mut rx) = mpsc::channel(16);
        for (id, last) in [("lost-end", end("lost-end")), ("lost-piece", piece("lost-piece", b64_encode(b"past eight")))] {
            *live.write().unwrap() = Ok(base.clone());
            forwarder.handle(chunked(id), &out).await;
            forwarder.handle(piece(id, b64_encode(b"held")), &out).await;
            *live.write().unwrap() = Err("its listener is lost".into());
            forwarder.handle(last, &out).await;
            let error = ended_with_error(&mut rx, id).await;
            assert!(error.contains(crate::sandbox_links::NO_MODEL_ACCESS) && error.contains("its listener is lost"), "{error}");
            assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0));
        }
        a_while().await;
        assert_eq!(dialled.load(Ordering::SeqCst), 0);
        assert!(rx.try_recv().is_err(), "one end each");
    }

    /// The gateway moved while a body is held: it is sent where the gateway
    /// is now.
    #[tokio::test]
    async fn a_held_body_goes_where_the_gateway_is_once_it_is_whole() {
        let ((before, dialled_before), (now, dialled_now)) = (counting_gateway().await, counting_gateway().await);
        let live = Arc::new(RwLock::new(Ok(before)));
        let forwarder = GatewayTunnelForwarder::from_live(live.clone());
        let (out, mut rx) = mpsc::channel(16);
        forwarder.handle(chunked("moved"), &out).await;
        forwarder.handle(piece("moved", b64_encode(b"{}")), &out).await;
        *live.write().unwrap() = Ok(now);
        forwarder.handle(end("moved"), &out).await;
        answered_ok(&mut rx, "moved").await;
        assert_eq!((dialled_before.load(Ordering::SeqCst), dialled_now.load(Ordering::SeqCst)), (0, 1));
    }

    /// A body past what is held is streamed from there on: the gateway is
    /// dialled before its end, and gets every piece in order, held ones first.
    #[tokio::test]
    async fn a_body_past_what_is_held_is_streamed_whole() {
        let (base, dialled, mut seen) = telling_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_defer_start_max(2 * REQ_CHUNK);
        let (out, mut rx) = mpsc::channel(16);
        let body: Vec<u8> = (0..REQ_CHUNK * 5 + 7).map(|i| (i % 241) as u8).collect();
        let mut parts = body.chunks(REQ_CHUNK);
        forwarder.handle(chunked("large"), &out).await;
        for part in parts.by_ref().take(2) {
            forwarder.handle(piece("large", b64_encode(part)), &out).await;
        }
        a_while().await;
        assert_eq!(dialled.load(Ordering::SeqCst), 0, "held up to the bound");
        forwarder.handle(piece("large", b64_encode(parts.next().unwrap())), &out).await;
        tokio::time::timeout(SOON, async {
            while dialled.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("dialled once past the bound, its end still to come");
        for part in parts {
            forwarder.handle(piece("large", b64_encode(part)), &out).await;
        }
        assert_eq!(forwarder.buffered_bytes(), body.len());
        forwarder.handle(end("large"), &out).await;
        answered_ok(&mut rx, "large").await;
        let seen = seen.recv().await.unwrap();
        assert!(header(&seen, "transfer-encoding").is_some_and(|v| v.contains("chunked")), "{:?}", seen.headers);
        assert!(seen.body == body, "every piece, in order");
        assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0));
    }

    /// However a body is cut before it passes what is held, every held piece
    /// goes on once it is streamed: crumbs run together, and pieces that
    /// cannot be, more of them than the queue has room for besides.
    #[tokio::test]
    async fn a_body_held_in_many_pieces_is_streamed_whole() {
        let (base, _, mut seen) = telling_gateway().await;
        let (out, mut rx) = mpsc::channel(16);
        let crumbs = vec![7; 5000];
        let uneven: Vec<usize> = std::iter::repeat_n([REQ_CHUNK, 1], BODY_QUEUE / 2 + 2).flatten().collect();
        for (id, cuts, held_pieces) in [("crumbs", crumbs, 1), ("uneven", uneven, BODY_QUEUE + 3)] {
            let total: usize = cuts.iter().sum();
            // The last piece alone goes past what is held.
            let forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_defer_start_max(total - 1);
            let body: Vec<u8> = (0..total).map(|i| (i % 239) as u8).collect();
            forwarder.handle(chunked(id), &out).await;
            let mut at = 0;
            for (i, cut) in cuts.iter().enumerate() {
                if i + 1 == cuts.len() {
                    let requests = forwarder.requests();
                    let Body::Held(held) = &requests[id].body else { panic!("{id}: held up to the bound") };
                    assert_eq!(held.pieces.len(), held_pieces, "{id}");
                }
                forwarder.handle(piece(id, b64_encode(&body[at..at + cut])), &out).await;
                at += cut;
            }
            assert!(matches!(forwarder.requests()[id].body, Body::Streaming(_)), "{id}: streamed past it");
            forwarder.handle(end(id), &out).await;
            answered_ok(&mut rx, id).await;
            let seen = seen.recv().await.unwrap();
            assert!(header(&seen, "transfer-encoding").is_some_and(|v| v.contains("chunked")), "{id}: {:?}", seen.headers);
            assert!(seen.body == body, "{id}: every piece, in order");
            assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0), "{id}");
        }
    }

    /// Empty pieces never keep a held body waited for.
    #[tokio::test]
    async fn a_held_body_of_empty_pieces_times_out_as_one_with_none() {
        let (base, dialled) = counting_gateway().await;
        let idle = Duration::from_millis(400);
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_limits(idle, HUB_MAX_IN_FLIGHT);
        let (out, mut rx) = mpsc::channel(16);
        forwarder.handle(chunked("empty"), &out).await;
        let error = tokio::time::timeout(SOON, async {
            loop {
                tokio::select! {
                    frame = rx.recv() => break frame,
                    () = tokio::time::sleep(idle / 8) => {
                        forwarder.handle(piece("empty", String::new()), &out).await;
                    }
                }
            }
        })
        .await
        .expect("ended though empty pieces came");
        assert_eq!(error, Some(ended("empty".into(), Some(format!("{BODY_STALLED} 0.4 s")))));
        assert_eq!((dialled.load(Ordering::SeqCst), forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0, 0));
    }

    /// A held body that keeps coming, never whole, is given up on in the end,
    /// in words the node and the runner try again on.
    #[tokio::test]
    async fn a_held_body_that_never_ends_is_given_up_on_and_frees_its_slot_undialled() {
        let (base, dialled) = counting_gateway().await;
        let upload = Duration::from_millis(500);
        let mut forwarder = GatewayTunnelForwarder::new(&base).unwrap();
        forwarder.body_upload = upload;
        let (out, mut rx) = mpsc::channel(16);
        let began = Instant::now();
        forwarder.handle(chunked("slow"), &out).await;
        let error = tokio::time::timeout(SOON, async {
            loop {
                tokio::select! {
                    frame = rx.recv() => break frame,
                    () = tokio::time::sleep(upload / 10) => {
                        forwarder.handle(piece("slow", b64_encode(b"x")), &out).await;
                    }
                }
            }
        })
        .await
        .expect("ended though pieces came");
        assert!(began.elapsed() >= upload, "{:?}", began.elapsed());
        assert_eq!(error, Some(ended("slow".into(), Some(format!("{BODY_CUT}: it was not whole within 0.5 s")))));
        assert_eq!((dialled.load(Ordering::SeqCst), forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0, 0));
    }

    /// A stray piece after a body was sent is passed over: it takes nothing
    /// of the budget, however much is sent, and the answer still comes.
    #[tokio::test]
    async fn a_piece_after_the_body_was_sent_is_passed_over_uncounted() {
        let (base, _closed) = holding_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_chunked_budget(REQ_CHUNK);
        let (out, mut rx) = mpsc::channel(16);
        let full = b64_encode(&vec![9u8; REQ_CHUNK]);
        forwarder.handle(req("inline", "POST", "/v1/messages", b"{}"), &out).await;
        forwarder.handle(chunked("held"), &out).await;
        forwarder.handle(piece("held", b64_encode(b"{}")), &out).await;
        forwarder.handle(end("held"), &out).await;
        for id in ["inline", "held", "inline", "held"] {
            forwarder.handle(piece(id, full.clone()), &out).await;
        }
        assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (2, 2));
        assert!(rx.try_recv().is_err(), "neither is ended for it");
    }

    /// A body abandoned while it is held ends its request, gives back its
    /// slot and bytes, and the gateway never hears of it. Each piece starts
    /// the wait again.
    #[tokio::test]
    async fn an_abandoned_held_body_times_out_and_frees_its_slot_undialled() {
        let (base, dialled) = counting_gateway().await;
        let idle = Duration::from_millis(400);
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_limits(idle, HUB_MAX_IN_FLIGHT);
        let (out, mut rx) = mpsc::channel(16);
        forwarder.handle(chunked("idle"), &out).await;
        let began = Instant::now();
        for _ in 0..3 {
            tokio::time::sleep(idle / 2).await;
            forwarder.handle(piece("idle", b64_encode(b"{\"partial\":")), &out).await;
        }
        assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (1, 33));
        let error = ended_with_error(&mut rx, "idle").await;
        assert_eq!(error, format!("{BODY_STALLED} 0.4 s"));
        assert!(began.elapsed() >= idle * 5 / 2, "the wait starts again with each piece: {:?}", began.elapsed());
        assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0));
        // What comes after its end is for nobody.
        forwarder.handle(piece("idle", b64_encode(b"late")), &out).await;
        forwarder.handle(end("idle"), &out).await;
        a_while().await;
        assert!(rx.try_recv().is_err(), "one end");
        assert_eq!((dialled.load(Ordering::SeqCst), forwarder.buffered_bytes()), (0, 0));
    }

    /// A body abandoned once it is streamed ends its request too, and lets
    /// the gateway's connection go.
    #[tokio::test]
    async fn an_abandoned_streamed_body_times_out_and_frees_its_slot() {
        let (base, mut closed) = holding_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_limits(Duration::from_millis(50), HUB_MAX_IN_FLIGHT).with_defer_start_max(4);
        let (out, mut rx) = mpsc::channel(16);
        forwarder.handle(chunked("idle"), &out).await;
        forwarder.handle(piece("idle", b64_encode(b"{\"partial\":")), &out).await;
        let error = ended_with_error(&mut rx, "idle").await;
        assert!(error.contains(BODY_STALLED), "{error}");
        assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0));
        tokio::time::timeout(SOON, closed.recv()).await.expect("the gateway's connection was let go");
    }

    /// A cancel while a body is held gives back everything, says nothing and
    /// dials nothing; and the watch of a request gone never touches another
    /// that came after it under its id.
    #[tokio::test]
    async fn a_held_body_cancelled_leaves_nothing_behind_for_the_next_under_its_id() {
        let (base, dialled) = counting_gateway().await;
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        forwarder.handle(chunked("again"), &out).await;
        forwarder.handle(piece("again", b64_encode(b"first")), &out).await;
        let first = forwarder.requests()["again"].generation;
        forwarder.handle(NodeFrame::GatewayHttpCancel(GatewayHttpCancel { req_id: "again".into() }), &out).await;
        assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0));

        forwarder.handle(chunked("again"), &out).await;
        forwarder.handle(piece("again", b64_encode(b"second")), &out).await;
        // The first's watch, as if its cancel had come too late to stop it.
        tokio::time::timeout(SOON, watch_held(forwarder.in_flight.clone(), "again".into(), first, Duration::ZERO, BODY_UPLOAD_TIMEOUT, out.clone())).await.expect("it goes at once");
        assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (1, 6), "the second is left alone");
        a_while().await;
        assert!(rx.try_recv().is_err());
        assert_eq!(dialled.load(Ordering::SeqCst), 0);
        // And of a body whose end came just before it woke.
        let second = forwarder.requests()["again"].generation;
        forwarder.handle(end("again"), &out).await;
        watch_held(forwarder.in_flight.clone(), "again".into(), second, Duration::ZERO, BODY_UPLOAD_TIMEOUT, out.clone()).await;
        answered_ok(&mut rx, "again").await;
        assert_eq!((forwarder.in_flight(), dialled.load(Ordering::SeqCst)), (0, 1));
    }

    /// The end of a body racing its watch, over and over: each request ends
    /// once, answered or timed out, and leaves nothing behind.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_end_that_races_the_watch_ends_its_request_once() {
        let (base, _) = counting_gateway().await;
        let idle = Duration::from_millis(5);
        let forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_limits(idle, HUB_MAX_IN_FLIGHT);
        let (out, mut rx) = mpsc::channel(16);
        for n in 0..200 {
            let id = format!("race{n}");
            forwarder.handle(chunked(&id), &out).await;
            forwarder.handle(piece(&id, b64_encode(b"{}")), &out).await;
            tokio::time::sleep(idle - Duration::from_millis(1) + Duration::from_micros(n * 10)).await;
            forwarder.handle(end(&id), &out).await;
            loop {
                match next(&mut rx).await {
                    HubFrame::GatewayHttpEnd(end) => {
                        assert_eq!(end.req_id, id, "one end each");
                        assert!(end.error.as_ref().is_none_or(|why| why.contains(BODY_STALLED)), "{end:?}");
                        break;
                    }
                    HubFrame::GatewayHttpHead(GatewayHttpHead { req_id, .. }) | HubFrame::GatewayHttpChunk(GatewayHttpChunk { req_id, .. }) => assert_eq!(req_id, id),
                    other => panic!("{other:?}"),
                }
            }
        }
        assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0));
    }

    /// Called inline, a refusal waits for nothing: with no room on the link
    /// it goes out once there is, and a sandbox that sends bad requests and
    /// reads no answers has only so many kept for it.
    #[tokio::test]
    async fn a_refusal_with_no_room_on_the_link_waits_beside_the_reader_and_only_so_many_do() {
        let forwarder = GatewayTunnelForwarder::new("http://127.0.0.1:1").unwrap();
        let (out, mut rx) = mpsc::channel(1);
        assert_eq!(forwarder.handle_inline(NodeFrame::Unknown, &out), Some(NodeFrame::Unknown), "not the tunnel's");
        for n in 0..HUB_MAX_IN_FLIGHT + 50 {
            assert!(forwarder.handle_inline(req(&format!("bad{n}"), "POST", "//evil.example/x", b"{}"), &out).is_none());
        }
        let mut told = std::collections::HashSet::new();
        while let Ok(Some(frame)) = tokio::time::timeout(Duration::from_millis(300), rx.recv()).await {
            let HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id, error: Some(_) }) = frame else { panic!("{frame:?}") };
            assert!(told.insert(req_id), "each once");
        }
        assert_eq!(told.len(), HUB_MAX_IN_FLIGHT + 1, "the one in the queue and those that waited");
        assert!(told.contains("bad0"));
        // Read again, it is told of the next at once.
        assert!(forwarder.handle_inline(req("bad-after", "POST", "//evil.example/x", b"{}"), &out).is_none());
        assert!(ended_with_error(&mut rx, "bad-after").await.contains("refused"));
    }

    /// A body larger than a socket holds unread at either end.
    const LARGE: usize = 3 * 1024 * 1024;

    /// `body` sent in pieces under `id`, and its end.
    async fn send_in_pieces(forwarder: &GatewayTunnelForwarder, id: &str, body: &[u8], out: &mpsc::Sender<HubFrame>) {
        forwarder.handle(chunked(id), out).await;
        for part in body.chunks(REQ_CHUNK) {
            forwarder.handle(piece(id, b64_encode(part)), out).await;
        }
        forwarder.handle(end(id), out).await;
    }

    /// The hub's own gateway refuses a large request before it reads its
    /// body: the sandbox is told its status and its words, never that the
    /// connection broke, whether the body went whole or as it came.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_large_request_the_gateway_refuses_unread_is_told_its_refusal() {
        let any: std::net::SocketAddr = "127.0.0.1:0".parse().unwrap();
        let hub = pill_gateway::memory::MemoryHub::default();
        hub.secrets.put("live", "live-token-for-tests");
        let config = pill_gateway::Config { listen: vec![any], live: Some(any), live_token: "live".into(), workers: 1, ..Default::default() };
        let gateway = pill_gateway::Gateway::start(config, hub.hub()).unwrap();
        let base = format!("http://{}", gateway.addrs()[0]);
        let body = vec![b'x'; LARGE];
        let (out, mut rx) = mpsc::channel(16);
        for (way, held) in [("whole", DEFER_START_MAX), ("streamed", 1024 * 1024)] {
            let forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_defer_start_max(held);
            for n in 0..10 {
                let id = format!("{way}{n}");
                send_in_pieces(&forwarder, &id, &body, &out).await;
                let HubFrame::GatewayHttpHead(head) = next(&mut rx).await else { panic!("{id}: no head") };
                assert_eq!(head.status, 401, "{id}");
                let HubFrame::GatewayHttpChunk(said) = next(&mut rx).await else { panic!("{id}: no body") };
                let said = String::from_utf8(b64_decode(&said.data_b64).unwrap()).unwrap();
                assert!(said.contains("unknown_token"), "{id}: {said}");
                assert_eq!(next(&mut rx).await, ended(id, None));
            }
        }
        tokio::task::spawn_blocking(move || gateway.stop()).await.unwrap();
    }

    /// A stand-in gateway that drops its first `drops` connections `after`
    /// the first bytes of each, the rest unread, and answers `ok` to those
    /// after: how many it was dialled on, and what it was sent whole.
    async fn dropping_gateway(drops: usize, after: Duration) -> (String, Arc<AtomicUsize>, mpsc::Receiver<Seen>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (dialled, (tx, rx)) = (Arc::new(AtomicUsize::new(0)), mpsc::channel(16));
        let count = dialled.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let number = count.fetch_add(1, Ordering::SeqCst);
                let tx = tx.clone();
                tokio::spawn(async move {
                    if number < drops {
                        let _ = stream.read(&mut [0u8; 64]).await;
                        tokio::time::sleep(after).await;
                        return;
                    }
                    let mut reader = BufReader::new(stream);
                    let seen = read_request(&mut reader).await;
                    let _ = tx.send(seen).await;
                    let _ = reader.into_inner().write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok").await;
                });
            }
        });
        (base, dialled, rx)
    }

    /// A whole body whose connection the gateway drops before it answers is
    /// sent once more, the same, and answered: an inline one and a held one.
    #[tokio::test]
    async fn a_whole_body_the_gateway_dropped_is_sent_once_more() {
        for inline in [true, false] {
            let (base, dialled, mut seen) = dropping_gateway(1, Duration::ZERO).await;
            let forwarder = GatewayTunnelForwarder::new(&base).unwrap();
            let (out, mut rx) = mpsc::channel(16);
            let body: Vec<u8> = (0..if inline { 1000 } else { LARGE }).map(|i| (i % 251) as u8).collect();
            if inline {
                forwarder.handle(req("again", "POST", "/v1/messages?beta=true", &body), &out).await;
            } else {
                send_in_pieces(&forwarder, "again", &body, &out).await;
            }
            answered_ok(&mut rx, "again").await;
            let seen = seen.recv().await.unwrap();
            assert!(seen.body == body, "the same body");
            assert_eq!(seen.line, if inline { "POST /v1/messages?beta=true HTTP/1.1" } else { "POST /v1/messages HTTP/1.1" });
            assert_eq!(header(&seen, "authorization"), Some("Bearer turn-scoped-token"));
            assert_eq!(dialled.load(Ordering::SeqCst), 2);
            assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0));
        }
    }

    /// Never sent a third time; nor again at all once some while passed, nor
    /// a body whose pieces went as they came.
    #[tokio::test]
    async fn a_dropped_request_is_sent_again_only_once_soon_and_whole() {
        for (way, after, held, dials) in [("always", 0, DEFER_START_MAX, 2), ("late", 300, DEFER_START_MAX, 1), ("streamed", 0, REQ_CHUNK, 1)] {
            let (base, dialled, _seen) = dropping_gateway(usize::MAX, Duration::from_millis(after)).await;
            let mut forwarder = GatewayTunnelForwarder::new(&base).unwrap().with_defer_start_max(held);
            if way == "late" {
                forwarder.dialler.resend_within = Duration::from_millis(100);
            }
            let (out, mut rx) = mpsc::channel(16);
            send_in_pieces(&forwarder, way, &vec![7; LARGE], &out).await;
            let error = ended_with_error(&mut rx, way).await;
            assert!(error.contains("did not answer"), "{way}: {error}");
            a_while().await;
            assert_eq!(dialled.load(Ordering::SeqCst), dials, "{way}");
            assert_eq!((forwarder.in_flight(), forwarder.buffered_bytes()), (0, 0), "{way}");
        }
    }

    /// A request dropped as the gateway goes away is not sent to where it was.
    #[tokio::test]
    async fn a_dropped_request_is_not_sent_again_once_the_gateway_cannot_be_reached() {
        let (base, dialled, _seen) = dropping_gateway(usize::MAX, Duration::from_millis(200)).await;
        let tunnel = Arc::new(RwLock::new(Ok(base)));
        let forwarder = GatewayTunnelForwarder::from_live(tunnel.clone());
        let (out, mut rx) = mpsc::channel(16);
        forwarder.handle(req("lost", "POST", "/v1/messages", b"{}"), &out).await;
        *tunnel.write().unwrap() = Err("its port was taken".into());
        let error = ended_with_error(&mut rx, "lost").await;
        assert!(error.contains("its port was taken"), "{error}");
        assert_eq!(dialled.load(Ordering::SeqCst), 1);
    }

    /// No connection is kept for the next request, which the gateway may be
    /// closing as it is written to.
    #[tokio::test]
    async fn each_request_has_a_connection_of_its_own() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let forwarder = GatewayTunnelForwarder::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let (out, mut rx) = mpsc::channel(16);
        for id in ["one", "two"] {
            forwarder.handle(req(id, "POST", "/v1/messages", b"{}"), &out).await;
            let (stream, _) = tokio::time::timeout(SOON, listener.accept()).await.expect("dialled afresh").unwrap();
            let mut reader = BufReader::new(stream);
            read_request(&mut reader).await;
            // Kept open by the gateway: it is the hub that lets it go.
            reader.get_mut().write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok").await.unwrap();
            answered_ok(&mut rx, id).await;
            assert_eq!(tokio::time::timeout(SOON, reader.read(&mut [0u8; 8])).await.expect("let go").unwrap(), 0);
        }
    }
}
