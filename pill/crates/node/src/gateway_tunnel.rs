//! A sandbox server's loopback gateway: every harness's model requests,
//! carried to the hub's `pill-gateway` over the hub's WebSocket.
//!
//! `pill-node sandbox-server` holds no API key. It listens on
//! `127.0.0.1:<ephemeral>` (never another address) and puts that address in
//! place of the gateway's in the settings every run reads
//! ([`crate::node::Shared::set_gateway_override`]). A request a harness
//! makes there becomes frames on the hub's connection
//! ([`pill_proto::sandbox_tunnel`]); the hub's answer comes back as a head,
//! then chunks, each written to the harness the moment it arrives, so a
//! server-sent event stream is never held back.
//!
//! - Before any hub that carries the tunnel has connected (or when the
//!   one that connected does not carry it), a request fails at once with
//!   `502` (and `Retry-After: 1`), never hangs; so does one that arrives as
//!   the tunnel stops. A hub disconnect or restart is thus never read as
//!   the provider's `503`/`529`.
//! - Once a hub has carried the tunnel and its connection drops, the hub
//!   dials again within seconds: a request that arrives meanwhile waits for
//!   it, up to [`RECONNECT_WAIT`] (counted once per request), then crosses
//!   on the new connection; past that, or when the tunnel stops or the new
//!   hub does not carry it, it is the `502` above. A harness's few quick
//!   retries thus never run out during a routine reconnect. A bad request
//!   (`405`, `400`, `413`) is refused before any wait.
//! - A request already sent when its hub connection drops (or is replaced)
//!   ends at once with `502` (and `Retry-After: 1`), never sent again: its
//!   harness's retry is what waits for the next connection.
//! - At most [`MAX_IN_FLIGHT`] requests are in flight or waiting together;
//!   more get `503` (and `Retry-After: 1`).
//! - Every refusal of the tunnel's own is marked `x-pill-origin: gateway`
//!   and `"origin": "gateway"` in its JSON body.
//! - A body over [`REQ_BODY_MAX`] gets `413`; a large one crosses in pieces
//!   of [`REQ_CHUNK`], so no WebSocket frame is ever many MiB.
//! - A harness that goes away mid-answer cancels its request at the hub
//!   ([`GatewayHttpCancel`]).
//! - When the hub's connection drops or is replaced, every request in
//!   flight on it ends at once: its harness sees the failure and retries.
//! - A request taken on a connection that went (or was replaced) before it
//!   was handed to that connection goes back to waiting, never failed for
//!   it.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::{Frame, Incoming};
use hyper::{Request, Response, StatusCode};
use pill_proto::sandbox_tunnel::{
    GatewayHttpCancel, GatewayHttpReq, GatewayHttpReqChunk, GatewayHttpReqEnd, MAX_IN_FLIGHT, REQ_BODY_MAX, REQ_CHUNK, REQ_INLINE_MAX, b64_decode, b64_encode, check_method, check_path,
    strip_hop_by_hop,
};
use pill_proto::wire::{HubFrame, NodeFrame};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

/// How many pieces of one answer wait for its harness to read them. A
/// harness that falls this far behind is cut, so one slow reader never
/// holds up the hub's whole connection.
pub const RESP_QUEUE: usize = 1024;
/// How many tunnel frames wait for room on the hub's connection.
pub const SEND_QUEUE: usize = 256;
/// How long a request that arrives while the hub's connection is down
/// waits for it to come back. While a turn or a transfer is under way the
/// hub makes 5 tries to dial again, sleeping 1, 2, 4, 8 and 16 seconds
/// before each (about 1, 3, 7, 15 and 31 seconds after the drop, plus the
/// time each try before it takes): its first three tries land well inside
/// this wait, and the fourth usually just after its edge.
pub const RECONNECT_WAIT: Duration = Duration::from_secs(15);

/// The most connections open to the tunnel at once: one more is closed at
/// once. Far past [`MAX_IN_FLIGHT`], as a harness keeps some open between its
/// requests.
pub const CONNECTIONS_MOST: usize = 256;
/// How long a connection has to send a request's head, from when it opens or
/// its last answer ended: one that says nothing never keeps its place. Longer
/// than an HTTP client keeps an idle connection for its next request (90 s,
/// reqwest's), so it is the harness that lets go of one, never the tunnel as
/// a request comes.
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(120);

/// Why a request is refused when there is no connection to send it on.
const NOT_CONNECTED: &str = "the sandbox is not connected to its hub: try again shortly";
/// Why a request is refused as the tunnel stops.
const STOPPING: &str = "the gateway tunnel is stopping";
/// Why a request is refused when its connection dropped under it.
const DROPPED: &str = "the sandbox's connection to its hub dropped: try again";

type Body = UnsyncBoxBody<Bytes, std::io::Error>;

/// What the hub said of one request, in order.
#[derive(Debug)]
enum RespEvent {
    Head(u16, Vec<(String, String)>),
    Chunk(Bytes),
    End(Option<String>),
}

/// The hub connection the tunnel's frames go out on.
struct Session {
    generation: u64,
    tx: mpsc::Sender<NodeFrame>,
}

/// One request in flight: the connection it went out on, and where its
/// answer goes.
struct InFlight {
    generation: u64,
    tx: mpsc::Sender<RespEvent>,
}

/// Where the tunnel stands with the hub.
enum TunnelState {
    /// No hub that carries the tunnel has connected yet (or the one that
    /// connected does not carry it): a request fails at once.
    Initial,
    /// A hub connection that carries the tunnel is up.
    Connected(Session),
    /// The hub that carried the tunnel is gone and is dialled again: a
    /// request waits for it, up to the tunnel's reconnect wait.
    Disconnected,
    /// The tunnel is stopping: a request fails at once, and no hub
    /// connection is taken any more.
    Stopping,
}

/// The requests in flight and those waiting for a connection: one count,
/// so together they never pass [`MAX_IN_FLIGHT`].
#[derive(Default)]
struct Flight {
    active: HashMap<String, InFlight>,
    waiting: usize,
}

pub struct GatewayTunnel {
    base: String,
    addr: SocketAddr,
    /// Held across each change of `state_tx`, so attaching, detaching and
    /// closing each see the state they replace.
    session_lock: Mutex<()>,
    state_tx: watch::Sender<TunnelState>,
    flight: Mutex<Flight>,
    generations: AtomicU64,
    reconnect_wait: Duration,
    accept: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Run once, the next time a request has taken a connection and before
    /// it is in flight: a test changes the connection under it there.
    #[cfg(test)]
    before_taken: Mutex<Option<BeforeTaken>>,
}

/// What a test runs as a request takes a connection (`before_taken`).
#[cfg(test)]
type BeforeTaken = Box<dyn FnOnce(&GatewayTunnel) + Send>;

impl std::fmt::Debug for GatewayTunnel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayTunnel")
            .field("base", &self.base)
            .field("connected", &self.connected())
            .field("in_flight", &self.in_flight())
            .field("waiting", &self.waiting())
            .finish()
    }
}

impl Drop for GatewayTunnel {
    fn drop(&mut self) {
        if let Some(accept) = self.accept.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            accept.abort();
        }
        self.state_tx.send_replace(TunnelState::Stopping);
    }
}

impl GatewayTunnel {
    /// Listen on `127.0.0.1` on a port the system picks; a request waits
    /// up to [`RECONNECT_WAIT`] for a dropped hub connection to come back.
    pub async fn start() -> anyhow::Result<Arc<Self>> {
        Self::start_with_reconnect_wait(RECONNECT_WAIT).await
    }

    /// [`GatewayTunnel::start`], with a request's wait for a dropped hub
    /// connection to come back set to `reconnect_wait`.
    pub async fn start_with_reconnect_wait(reconnect_wait: Duration) -> anyhow::Result<Arc<Self>> {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let addr = listener.local_addr()?;
        anyhow::ensure!(addr.ip().is_loopback(), "the gateway tunnel must listen on loopback, not {addr}");
        let tunnel = Arc::new(Self {
            base: format!("http://{addr}"),
            addr,
            session_lock: Mutex::new(()),
            state_tx: watch::Sender::new(TunnelState::Initial),
            flight: Mutex::new(Flight::default()),
            generations: AtomicU64::new(0),
            reconnect_wait,
            accept: Mutex::new(None),
            #[cfg(test)]
            before_taken: Mutex::new(None),
        });
        let accept = tokio::spawn(accept_loop(listener, Arc::downgrade(&tunnel), CONNECTIONS_MOST, HEADER_READ_TIMEOUT));
        *tunnel.accept.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(accept);
        tracing::info!(base = %tunnel.base, "gateway tunnel listening");
        Ok(tunnel)
    }

    /// `http://127.0.0.1:<port>`: the gateway address every run is given.
    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Whether a hub that carries the tunnel is connected.
    pub fn connected(&self) -> bool {
        matches!(*self.state_tx.borrow(), TunnelState::Connected(_))
    }

    /// How many requests are in flight.
    pub fn in_flight(&self) -> usize {
        self.flight().active.len()
    }

    /// How many requests are waiting for the hub's connection to come back.
    pub fn waiting(&self) -> usize {
        self.flight().waiting
    }

    fn flight(&self) -> std::sync::MutexGuard<'_, Flight> {
        self.flight.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn session_lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.session_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A hub connection that carries the tunnel is up: its frames go out
    /// through `tx`, and every request waiting for it goes now. Any
    /// connection before it is let go, and its requests in flight end. The
    /// generation goes to [`GatewayTunnel::detach`]. Once the tunnel is
    /// stopping, no connection is taken: `tx` is let go.
    pub fn attach(&self, tx: mpsc::Sender<NodeFrame>) -> u64 {
        let (generation, old) = {
            let _lock = self.session_lock();
            let generation = self.generations.fetch_add(1, Ordering::AcqRel) + 1;
            if matches!(*self.state_tx.borrow(), TunnelState::Stopping) {
                return generation;
            }
            (generation, self.state_tx.send_replace(TunnelState::Connected(Session { generation, tx })))
        };
        if let TunnelState::Connected(old) = old {
            self.end_generation(old.generation);
        }
        generation
    }

    /// The connection `generation` is gone: every request in flight on it
    /// ends now, its harness told the line dropped. A request from here on
    /// waits for the next connection.
    pub fn detach(&self, generation: u64) {
        {
            let _lock = self.session_lock();
            if matches!(&*self.state_tx.borrow(), TunnelState::Connected(session) if session.generation == generation) {
                self.state_tx.send_replace(TunnelState::Disconnected);
            }
        }
        self.end_generation(generation);
    }

    /// The hub connected again, but does not carry the tunnel: no request
    /// waits for it any more, each fails at once.
    pub fn mark_unsupported(&self) {
        let _lock = self.session_lock();
        if matches!(*self.state_tx.borrow(), TunnelState::Disconnected) {
            self.state_tx.send_replace(TunnelState::Initial);
        }
    }

    /// The tunnel is stopping: every request waiting fails now, as does
    /// every request in flight, and no hub connection is taken again.
    pub fn close(&self) {
        let old = {
            let _lock = self.session_lock();
            self.state_tx.send_replace(TunnelState::Stopping)
        };
        if let TunnelState::Connected(session) = old {
            self.end_generation(session.generation);
        }
    }

    fn end_generation(&self, generation: u64) {
        let mut flight = self.flight();
        let before = flight.active.len();
        // Dropping a request's sender ends its answer: unfinished, so its
        // harness sees the failure rather than a short answer that looks whole.
        flight.active.retain(|_, request| request.generation != generation);
        let ended = before - flight.active.len();
        if ended > 0 {
            tracing::info!(ended, "gateway tunnel: requests in flight ended with the hub's connection");
        }
    }

    fn current(&self) -> Option<(u64, mpsc::Sender<NodeFrame>)> {
        match &*self.state_tx.borrow() {
            TunnelState::Connected(session) => Some((session.generation, session.tx.clone())),
            _ => None,
        }
    }

    /// Whether the connection `generation` is still the one up.
    fn is_current(&self, generation: u64) -> bool {
        matches!(&*self.state_tx.borrow(), TunnelState::Connected(session) if session.generation == generation)
    }

    /// Wait, until `deadline`, for a hub connection that carries the
    /// tunnel. An error is the response the harness gets.
    async fn wait_for_session(&self, deadline: Instant) -> Result<(u64, mpsc::Sender<NodeFrame>), Box<Response<Body>>> {
        let started = Instant::now();
        let mut state = self.state_tx.subscribe();
        loop {
            let now = match &*state.borrow_and_update() {
                TunnelState::Connected(session) => Some(Ok((session.generation, session.tx.clone()))),
                // A hub that does not carry the tunnel came back instead.
                TunnelState::Initial => Some(Err(NOT_CONNECTED)),
                TunnelState::Stopping => Some(Err(STOPPING)),
                TunnelState::Disconnected => None,
            };
            match now {
                Some(Ok(session)) => {
                    tracing::debug!(waited_ms = started.elapsed().as_millis() as u64, "gateway tunnel: a request waited for the hub's connection to come back");
                    return Ok(session);
                }
                Some(Err(why)) => return Err(Box::new(refuse_retry(StatusCode::BAD_GATEWAY, why))),
                None => {}
            }
            match tokio::time::timeout_at(deadline, state.changed()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => return Err(Box::new(refuse_retry(StatusCode::BAD_GATEWAY, STOPPING))),
                Err(_) => {
                    tracing::debug!(waited_ms = started.elapsed().as_millis() as u64, "gateway tunnel: the hub's connection did not come back in time");
                    return Err(Box::new(refuse_retry(StatusCode::BAD_GATEWAY, NOT_CONNECTED)));
                }
            }
        }
    }

    /// Take a frame the hub sent, when it is the tunnel's: `None` then.
    /// Anything else is given back.
    pub fn deliver(&self, frame: HubFrame) -> Option<HubFrame> {
        let (req_id, event) = match frame {
            HubFrame::GatewayHttpHead(head) => (head.req_id, RespEvent::Head(head.status, head.headers)),
            HubFrame::GatewayHttpChunk(chunk) => match b64_decode(&chunk.data_b64) {
                Ok(data) => (chunk.req_id, RespEvent::Chunk(Bytes::from(data))),
                Err(why) => (chunk.req_id, RespEvent::End(Some(format!("the hub sent a chunk that could not be read: {why}")))),
            },
            HubFrame::GatewayHttpEnd(end) => (end.req_id, RespEvent::End(end.error)),
            other => return Some(other),
        };
        let end = matches!(event, RespEvent::End(_));
        let mut flight = self.flight();
        let in_flight = &mut flight.active;
        let Some(request) = in_flight.get(&req_id) else {
            // Cancelled, or ended with an older connection.
            return None;
        };
        let generation = request.generation;
        match request.tx.try_send(event) {
            Ok(()) if end => {
                in_flight.remove(&req_id);
            }
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                in_flight.remove(&req_id);
                drop(flight);
                tracing::warn!(req_id, "gateway tunnel: a harness fell too far behind its answer; the request is cut");
                self.cancel(generation, &req_id);
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                in_flight.remove(&req_id);
                drop(flight);
                self.cancel(generation, &req_id);
            }
        }
        None
    }

    /// Tell the hub to stop `req_id`, when the connection it went out on
    /// is still the one up.
    fn cancel(&self, generation: u64, req_id: &str) {
        let Some((current, tx)) = self.current() else { return };
        if current != generation {
            return;
        }
        let frame = NodeFrame::GatewayHttpCancel(GatewayHttpCancel { req_id: req_id.to_owned() });
        if let Err(mpsc::error::TrySendError::Full(frame)) = tx.try_send(frame)
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                let _ = tx.send(frame).await;
            });
        }
    }

    /// One harness request, from its first byte to its answer's head.
    async fn handle(self: Arc<Self>, request: Request<Incoming>) -> Response<Body> {
        // A bad request is refused before it takes a place or waits.
        let method = request.method().as_str().to_owned();
        if let Err(why) = check_method(&method) {
            return refuse(StatusCode::METHOD_NOT_ALLOWED, &why);
        }
        let path_and_query = request.uri().path_and_query().map(|p| p.as_str().to_owned()).unwrap_or_else(|| "/".to_owned());
        if let Err(why) = check_path(&path_and_query) {
            return refuse(StatusCode::BAD_REQUEST, &why);
        }
        let declared = request.headers().get(hyper::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        if declared.is_some_and(|length| length > REQ_BODY_MAX as u64) {
            return refuse(StatusCode::PAYLOAD_TOO_LARGE, &format!("a request body over {} MiB is not passed to the gateway", REQ_BODY_MAX / (1024 * 1024)));
        }
        let headers: Vec<(String, String)> =
            request.headers().iter().filter_map(|(name, value)| value.to_str().ok().map(|value| (name.as_str().to_owned(), value.to_owned()))).collect();
        let headers = strip_hop_by_hop(&headers);

        let req_id = uuid::Uuid::new_v4().simple().to_string();
        // Counted from the first wait, once for the whole request.
        let mut deadline: Option<Instant> = None;
        // The place held while waiting for a connection, when it waits.
        let mut waiting: Option<WaitGuard<'_>> = None;
        let (tx, mut resp_rx, mut guard) = loop {
            let now = match &*self.state_tx.borrow() {
                TunnelState::Connected(session) => Ok((session.generation, session.tx.clone())),
                TunnelState::Initial => Err(Some(NOT_CONNECTED)),
                TunnelState::Stopping => Err(Some(STOPPING)),
                TunnelState::Disconnected => Err(None),
            };
            let (generation, tx) = match now {
                Ok(session) => session,
                Err(Some(why)) => return refuse_retry(StatusCode::BAD_GATEWAY, why),
                Err(None) => {
                    if waiting.is_none() {
                        let mut flight = self.flight();
                        if flight.active.len() + flight.waiting >= MAX_IN_FLIGHT {
                            drop(flight);
                            return full();
                        }
                        flight.waiting += 1;
                        waiting = Some(WaitGuard { flight: &self.flight, armed: true });
                    }
                    let deadline = *deadline.get_or_insert_with(|| Instant::now() + self.reconnect_wait);
                    match self.wait_for_session(deadline).await {
                        Ok(session) => session,
                        Err(response) => return *response,
                    }
                }
            };
            #[cfg(test)]
            {
                let hook = self.before_taken.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                if let Some(hook) = hook {
                    hook(&self);
                }
            }
            let (resp_tx, resp_rx) = mpsc::channel(RESP_QUEUE);
            {
                let mut flight = self.flight();
                match waiting.take() {
                    // The place it held while waiting is now its place in flight.
                    Some(mut held) => {
                        held.armed = false;
                        flight.waiting = flight.waiting.saturating_sub(1);
                    }
                    None if flight.active.len() + flight.waiting >= MAX_IN_FLIGHT => {
                        drop(flight);
                        return full();
                    }
                    None => {}
                }
                flight.active.insert(req_id.clone(), InFlight { generation, tx: resp_tx });
            }
            // From here, a request that is dropped (its harness went away) or
            // fails is taken out and cancelled at the hub.
            let mut guard = Guard { tunnel: self.clone(), req_id: req_id.clone(), generation, done: false };
            // The connection may have gone (or been replaced) between taking it
            // and the request going in: then its end swept the map before the
            // request was there, and nothing would end it. Looked at again now
            // that it is in, so a request never waits on a connection that is
            // gone. It was not handed to that connection yet (its body is
            // neither read nor sent): it goes back to waiting for the next
            // connection, on the same deadline, in the same place.
            if self.is_current(generation) {
                break (tx, resp_rx, guard);
            }
            {
                let mut flight = self.flight();
                flight.active.remove(&req_id);
                flight.waiting += 1;
            }
            waiting = Some(WaitGuard { flight: &self.flight, armed: true });
            guard.done = true;
            drop(guard);
        };

        if let Err(response) = send_body(&tx, request.into_body(), &req_id, method, path_and_query, headers).await {
            return *response;
        }

        let (status, headers) = match resp_rx.recv().await {
            Some(RespEvent::Head(status, headers)) => (status, headers),
            Some(RespEvent::End(error)) => {
                guard.done = true;
                let why = error.unwrap_or_else(|| "the hub ended the request without an answer".to_owned());
                return refuse(StatusCode::BAD_GATEWAY, &why);
            }
            Some(RespEvent::Chunk(_)) => return refuse(StatusCode::BAD_GATEWAY, "the hub sent the answer's body before its head"),
            None => return refuse_retry(StatusCode::BAD_GATEWAY, DROPPED),
        };
        let mut response = Response::builder().status(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY));
        for (name, value) in strip_hop_by_hop(&headers) {
            response = response.header(name, value);
        }
        let stream = futures::stream::unfold(Some((resp_rx, guard)), |state| async move {
            let (mut rx, mut guard) = state?;
            loop {
                match rx.recv().await {
                    Some(RespEvent::Chunk(data)) => return Some((Ok(Frame::data(data)), Some((rx, guard)))),
                    Some(RespEvent::Head(..)) => continue,
                    Some(RespEvent::End(None)) => {
                        guard.done = true;
                        return None;
                    }
                    Some(RespEvent::End(Some(why))) => {
                        guard.done = true;
                        return Some((Err(std::io::Error::other(why)), None));
                    }
                    None => return Some((Err(std::io::Error::other("the sandbox's connection to its hub dropped")), None)),
                }
            }
        });
        response.body(BodyExt::boxed_unsync(StreamBody::new(stream))).unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY, "the gateway's headers could not be passed on"))
    }
}

/// Send the request's head and its body: inline when it is small and
/// whole, else in pieces. An error is the response the harness gets.
async fn send_body(
    tx: &mpsc::Sender<NodeFrame>,
    mut body: Incoming,
    req_id: &str,
    method: String,
    path_and_query: String,
    headers: Vec<(String, String)>,
) -> Result<(), Box<Response<Body>>> {
    let dropped = || Box::new(refuse_retry(StatusCode::BAD_GATEWAY, DROPPED));
    let too_large = || Box::new(refuse(StatusCode::PAYLOAD_TOO_LARGE, &format!("a request body over {} MiB is not passed to the gateway", REQ_BODY_MAX / (1024 * 1024))));
    let mut first = Vec::new();
    let mut whole = false;
    while first.len() <= REQ_INLINE_MAX {
        match body.frame().await {
            None => {
                whole = true;
                break;
            }
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    first.extend_from_slice(&data);
                }
            }
            Some(Err(err)) => return Err(Box::new(refuse(StatusCode::BAD_REQUEST, &format!("the request's body could not be read: {err}")))),
        }
    }
    if whole {
        let req = GatewayHttpReq { req_id: req_id.to_owned(), method, path_and_query, headers, body_b64: b64_encode(&first), body_chunked: false };
        return tx.send(NodeFrame::GatewayHttpReq(req)).await.map_err(|_| dropped());
    }
    let req = GatewayHttpReq { req_id: req_id.to_owned(), method, path_and_query, headers, body_b64: String::new(), body_chunked: true };
    tx.send(NodeFrame::GatewayHttpReq(req)).await.map_err(|_| dropped())?;
    let mut total = 0usize;
    let mut pending = first;
    loop {
        while pending.len() >= REQ_CHUNK {
            let rest = pending.split_off(REQ_CHUNK);
            total += pending.len();
            if total > REQ_BODY_MAX {
                return Err(too_large());
            }
            let chunk = GatewayHttpReqChunk { req_id: req_id.to_owned(), data_b64: b64_encode(&pending) };
            tx.send(NodeFrame::GatewayHttpReqChunk(chunk)).await.map_err(|_| dropped())?;
            pending = rest;
        }
        match body.frame().await {
            None => break,
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    pending.extend_from_slice(&data);
                }
            }
            Some(Err(err)) => return Err(Box::new(refuse(StatusCode::BAD_REQUEST, &format!("the request's body could not be read: {err}")))),
        }
    }
    total += pending.len();
    if total > REQ_BODY_MAX {
        return Err(too_large());
    }
    if !pending.is_empty() {
        let chunk = GatewayHttpReqChunk { req_id: req_id.to_owned(), data_b64: b64_encode(&pending) };
        tx.send(NodeFrame::GatewayHttpReqChunk(chunk)).await.map_err(|_| dropped())?;
    }
    tx.send(NodeFrame::GatewayHttpReqEnd(GatewayHttpReqEnd { req_id: req_id.to_owned() })).await.map_err(|_| dropped())
}

/// One request's place in the tunnel: taken out when it is dropped, and
/// cancelled at the hub unless its answer ended.
struct Guard {
    tunnel: Arc<GatewayTunnel>,
    req_id: String,
    generation: u64,
    done: bool,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let was_in_flight = self.tunnel.flight().active.remove(&self.req_id).is_some();
        if !self.done && was_in_flight {
            self.tunnel.cancel(self.generation, &self.req_id);
        }
    }
}

/// A request's place among [`MAX_IN_FLIGHT`] while it waits for a hub
/// connection: given back when it is dropped (its harness went away, or the
/// wait ended), unless it became the request's place in flight.
struct WaitGuard<'a> {
    flight: &'a Mutex<Flight>,
    armed: bool,
}

impl Drop for WaitGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut flight = self.flight.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            flight.waiting = flight.waiting.saturating_sub(1);
        }
    }
}

/// The tunnel is full: in flight and waiting, [`MAX_IN_FLIGHT`] already.
fn full() -> Response<Body> {
    refuse_retry(StatusCode::SERVICE_UNAVAILABLE, &format!("more than {MAX_IN_FLIGHT} gateway requests in flight: try again shortly"))
}

/// The tunnel's own refusal: a JSON error typed `gateway_tunnel` with
/// `"origin": "gateway"`, marked `x-pill-origin: gateway`, so it is never
/// read as the provider's `503`/`529`. No `Retry-After`: the hub ending a
/// request without an answer, or sending one out of order, is left to the
/// harness's own longer backoff; a refused request (`4xx`) is not retried.
fn refuse(status: StatusCode, why: &str) -> Response<Body> {
    let body = serde_json::json!({ "type": "error", "error": { "type": "gateway_tunnel", "origin": "gateway", "message": why } }).to_string();
    let mut response = Response::new(Full::new(Bytes::from(body)).map_err(|never| match never {}).boxed_unsync());
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(hyper::header::CONTENT_TYPE, hyper::header::HeaderValue::from_static("application/json"));
    headers.insert(hyper::header::HeaderName::from_static("x-pill-origin"), hyper::header::HeaderValue::from_static("gateway"));
    response
}

/// [`refuse`], with `Retry-After: 1`: for no hub connected, its connection
/// dropped, the tunnel stopping or full, which pass in a moment, so the
/// harness tries again after a second.
fn refuse_retry(status: StatusCode, why: &str) -> Response<Body> {
    let mut response = refuse(status, why);
    response.headers_mut().insert(hyper::header::RETRY_AFTER, hyper::header::HeaderValue::from_static("1"));
    response
}

/// How often connections closed for being too many are said, at most.
const CLOSED_SAID_EVERY: Duration = Duration::from_secs(60);

/// The connections closed for being too many since that was last said.
#[derive(Default)]
struct Closed {
    unsaid: u64,
    said: Option<Instant>,
}

impl Closed {
    /// One more is closed at `now`: how many to say were, if it is time to
    /// ([`CLOSED_SAID_EVERY`]), so a caller that keeps trying fills no log.
    fn one_more(&mut self, now: Instant) -> Option<u64> {
        self.unsaid += 1;
        if self.said.is_some_and(|said| now.duration_since(said) < CLOSED_SAID_EVERY) {
            return None;
        }
        self.said = Some(now);
        Some(std::mem::take(&mut self.unsaid))
    }
}

/// Serves the connections to `listener`, at most `most` at once, each given
/// `head_within` for a request's head.
async fn accept_loop(listener: tokio::net::TcpListener, tunnel: Weak<GatewayTunnel>, most: usize, head_within: Duration) {
    let connections = Arc::new(tokio::sync::Semaphore::new(most));
    let mut closed = Closed::default();
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(err) => {
                tracing::debug!(error = %err, "gateway tunnel: a connection could not be accepted");
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                continue;
            }
        };
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            if let Some(closed) = closed.one_more(Instant::now()) {
                tracing::warn!(closed, "the gateway tunnel has {most} connections open: more are closed");
            }
            continue;
        };
        // Each event of a stream leaves as it is written.
        let _ = stream.set_nodelay(true);
        let tunnel = tunnel.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let service = hyper::service::service_fn(move |request| {
                let tunnel = tunnel.clone();
                async move {
                    Ok::<_, Infallible>(match tunnel.upgrade() {
                        Some(tunnel) => tunnel.handle(request).await,
                        None => refuse_retry(StatusCode::BAD_GATEWAY, STOPPING),
                    })
                }
            });
            let served = hyper::server::conn::http1::Builder::new()
                .timer(hyper_util::rt::TokioTimer::new())
                .header_read_timeout(head_within)
                .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                .await;
            if let Err(err) = served {
                tracing::debug!(error = %err, "gateway tunnel: a harness's connection ended with an error");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::sandbox_tunnel::{GatewayHttpChunk, GatewayHttpEnd, GatewayHttpHead};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A refusal of the tunnel's own: `status`, retried after a second,
    /// marked as the gateway's, with `why` in its JSON body.
    fn assert_refused(answer: &str, status: u16, why: &str) {
        assert!(answer.starts_with(&format!("HTTP/1.1 {status} ")), "{answer}");
        let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((answer, ""));
        let head = head.to_ascii_lowercase();
        assert!(head.contains("\r\nretry-after: 1\r\n") || head.ends_with("\r\nretry-after: 1"), "{answer}");
        assert!(head.contains("\r\nx-pill-origin: gateway"), "{answer}");
        assert!(head.contains("\r\ncontent-type: application/json"), "{answer}");
        let json: serde_json::Value = serde_json::from_str(body.trim()).unwrap_or_else(|e| panic!("{e}: {answer}"));
        assert_eq!(json["type"], "error", "{answer}");
        assert_eq!(json["error"]["type"], "gateway_tunnel", "{answer}");
        assert_eq!(json["error"]["origin"], "gateway", "{answer}");
        assert_eq!(json["error"]["message"], why, "{answer}");
    }

    /// Whether `answer` holds a whole head and as much body as its
    /// `Content-Length` says.
    fn answer_whole(answer: &str) -> bool {
        let Some((head, body)) = answer.split_once("\r\n\r\n") else { return false };
        let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)));
        length.is_some_and(|length| body.len() >= length)
    }

    async fn raw(addr: SocketAddr, request: &str) -> String {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), stream.read_to_end(&mut out)).await;
        String::from_utf8_lossy(&out).into_owned()
    }

    #[tokio::test]
    async fn it_listens_on_loopback_and_fails_fast_with_no_hub() {
        let tunnel = GatewayTunnel::start().await.unwrap();
        assert!(tunnel.local_addr().ip().is_loopback());
        assert!(tunnel.base_url().starts_with("http://127.0.0.1:"));
        let answer = raw(tunnel.local_addr(), "POST /v1/messages HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await;
        assert_refused(&answer, 502, "the sandbox is not connected to its hub: try again shortly");
        assert_eq!(tunnel.in_flight(), 0);
    }

    #[test]
    fn connections_closed_are_said_once_a_minute() {
        let (mut closed, start) = (Closed::default(), Instant::now());
        assert_eq!(closed.one_more(start), Some(1), "the first at once");
        for n in 1..1000 {
            assert_eq!(closed.one_more(start + Duration::from_millis(n)), None);
        }
        assert_eq!(closed.one_more(start + CLOSED_SAID_EVERY), Some(1000), "then all since");
    }

    /// Connections that say nothing take the places there are, and no more:
    /// one past them is closed at once, and each place is free again when
    /// its connection ends or its time for a head runs out.
    #[tokio::test]
    async fn connections_are_bounded_and_a_silent_one_is_let_go() {
        async fn ends(stream: &mut tokio::net::TcpStream) -> bool {
            // (Closed with nothing said, or reset.)
            let ended = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut [0u8; 1024])).await;
            !matches!(ended, Err(_) | Ok(Ok(1..)))
        }
        let ask = "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
        let tunnel = GatewayTunnel::start().await.unwrap();
        let listen = |most: usize, head_within: Duration| {
            let tunnel = Arc::downgrade(&tunnel);
            async move {
                let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
                let addr = listener.local_addr().unwrap();
                (addr, AbortOnDrop(tokio::spawn(accept_loop(listener, tunnel, most, head_within))))
            }
        };
        struct AbortOnDrop(tokio::task::JoinHandle<()>);
        impl Drop for AbortOnDrop {
            fn drop(&mut self) {
                self.0.abort();
            }
        }

        let (addr, _serving) = listen(2, Duration::from_secs(60)).await;
        let first = tokio::net::TcpStream::connect(addr).await.unwrap();
        let _second = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut third = tokio::net::TcpStream::connect(addr).await.unwrap();
        assert!(ends(&mut third).await, "one more is closed");
        drop(first);
        let mut answer = String::new();
        for _ in 0..100 {
            answer = raw(addr, ask).await;
            if !answer.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_refused(&answer, 502, NOT_CONNECTED);

        let (addr, _serving) = listen(1, Duration::from_millis(200)).await;
        let mut slow = tokio::net::TcpStream::connect(addr).await.unwrap();
        slow.write_all(b"GET /v1/models HTTP/1.1\r\nHost:").await.unwrap();
        assert!(ends(&mut slow).await, "a head that never ends is not waited for");
        // Bounded in what `start` serves too.
        const { assert!(CONNECTIONS_MOST > MAX_IN_FLIGHT && HEADER_READ_TIMEOUT.as_secs() > 90) };
    }

    #[tokio::test]
    async fn a_bad_path_or_method_never_reaches_the_hub() {
        let tunnel = GatewayTunnel::start().await.unwrap();
        let (tx, mut rx) = mpsc::channel(8);
        tunnel.attach(tx);
        let answer = raw(tunnel.local_addr(), "CONNECT evil.example:443 HTTP/1.1\r\nHost: evil.example:443\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 4"), "{answer}");
        let answer = raw(tunnel.local_addr(), "GET /a/../b HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
        // A refused request is the gateway's, but never retried.
        let lower = answer.to_ascii_lowercase();
        assert!(lower.contains("x-pill-origin: gateway") && lower.contains("\"origin\":\"gateway\"") && !lower.contains("retry-after"), "{answer}");
        assert!(rx.try_recv().is_err(), "nothing went to the hub");
    }

    #[tokio::test]
    async fn a_request_crosses_and_its_answer_streams_back_then_a_drop_ends_the_rest() {
        let tunnel = GatewayTunnel::start().await.unwrap();
        let (tx, mut rx) = mpsc::channel(8);
        let generation = tunnel.attach(tx);
        let addr = tunnel.local_addr();
        let client = tokio::spawn(async move { raw(addr, "POST /v1/messages HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer t\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await });
        let Some(NodeFrame::GatewayHttpReq(req)) = rx.recv().await else { panic!("no request") };
        assert_eq!((req.method.as_str(), req.path_and_query.as_str(), req.body_chunked), ("POST", "/v1/messages", false));
        assert_eq!(b64_decode(&req.body_b64).unwrap(), b"{}");
        assert!(req.headers.iter().any(|(n, v)| n == "authorization" && v == "Bearer t"));
        assert!(!req.headers.iter().any(|(n, _)| n == "host" || n == "connection"));
        let id = req.req_id.clone();
        assert!(tunnel.deliver(HubFrame::GatewayHttpHead(GatewayHttpHead { req_id: id.clone(), status: 200, headers: vec![("content-type".into(), "text/event-stream".into())] })).is_none());
        tunnel.deliver(HubFrame::GatewayHttpChunk(GatewayHttpChunk { req_id: id.clone(), data_b64: b64_encode(b"data: one\n\n") }));
        tunnel.deliver(HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: id.clone(), error: None }));
        let answer = client.await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert!(answer.contains("text/event-stream") && answer.contains("data: one"), "{answer}");
        assert_eq!(tunnel.in_flight(), 0);

        // A request in flight when the connection drops ends at once.
        let client = tokio::spawn(async move { raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await });
        let Some(NodeFrame::GatewayHttpReq(_)) = rx.recv().await else { panic!("no request") };
        tunnel.detach(generation);
        let answer = client.await.unwrap();
        assert_refused(&answer, 502, "the sandbox's connection to its hub dropped: try again");
        assert!(!tunnel.connected());
        // Anything else the hub sends is given back.
        assert!(tunnel.deliver(HubFrame::Unknown).is_some());
    }

    /// The hub ending a request with no answer is the gateway's `502`, with
    /// no `Retry-After`: left to the harness's own longer backoff.
    #[tokio::test]
    async fn a_request_the_hub_ends_without_an_answer_is_a_502_with_no_retry_after() {
        let tunnel = GatewayTunnel::start().await.unwrap();
        let (tx, mut rx) = mpsc::channel(8);
        tunnel.attach(tx);
        let addr = tunnel.local_addr();
        let client = tokio::spawn(async move { raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await });
        let Some(NodeFrame::GatewayHttpReq(req)) = rx.recv().await else { panic!("no request") };
        tunnel.deliver(HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: req.req_id, error: Some("the gateway did not answer".into()) }));
        let answer = client.await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 502 "), "{answer}");
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        let head = head.to_ascii_lowercase();
        assert!(head.contains("\r\nx-pill-origin: gateway") && !head.contains("retry-after"), "{answer}");
        let json: serde_json::Value = serde_json::from_str(body.trim()).unwrap();
        assert_eq!((json["error"]["type"].as_str(), json["error"]["origin"].as_str()), (Some("gateway_tunnel"), Some("gateway")), "{answer}");
        assert_eq!(json["error"]["message"], "the gateway did not answer", "{answer}");
        assert_eq!(tunnel.in_flight(), 0);
    }

    #[tokio::test]
    async fn a_large_body_crosses_in_pieces() {
        let tunnel = GatewayTunnel::start().await.unwrap();
        let (tx, mut rx) = mpsc::channel(64);
        tunnel.attach(tx);
        let addr = tunnel.local_addr();
        let body = vec![b'x'; REQ_CHUNK * 3 + 17];
        let length = body.len();
        tokio::spawn(async move {
            let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
            let head = format!("POST /v1/messages HTTP/1.1\r\nHost: x\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
            stream.write_all(head.as_bytes()).await.unwrap();
            stream.write_all(&body).await.unwrap();
            let mut sink = Vec::new();
            let _ = stream.read_to_end(&mut sink).await;
        });
        let Some(NodeFrame::GatewayHttpReq(req)) = rx.recv().await else { panic!("no request") };
        assert!(req.body_chunked && req.body_b64.is_empty());
        let mut got = 0;
        loop {
            match rx.recv().await {
                Some(NodeFrame::GatewayHttpReqChunk(chunk)) => {
                    let piece = b64_decode(&chunk.data_b64).unwrap();
                    assert!(piece.len() <= REQ_CHUNK);
                    got += piece.len();
                }
                Some(NodeFrame::GatewayHttpReqEnd(end)) => {
                    assert_eq!(end.req_id, req.req_id);
                    break;
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(got, length);
    }

    /// A harness connection kept open past the tunnel's end is answered
    /// `502` "stopping", marked as the gateway's, never the provider's `503`.
    #[tokio::test]
    async fn a_request_on_a_connection_kept_past_the_tunnels_end_is_a_502() {
        let tunnel = GatewayTunnel::start().await.unwrap();
        let mut client = tokio::net::TcpStream::connect(tunnel.local_addr()).await.unwrap();
        // The first request (no hub yet) keeps the connection open.
        client.write_all(b"GET /v1/models HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
        let mut buf = vec![0u8; 8192];
        let mut first = String::new();
        // Read the whole first answer, by its length: the connection stays open.
        while !answer_whole(&first) {
            let n = tokio::time::timeout(std::time::Duration::from_secs(5), client.read(&mut buf)).await.unwrap().unwrap();
            assert!(n > 0, "{first}");
            first.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        assert_refused(&first, 502, "the sandbox is not connected to its hub: try again shortly");
        drop(tunnel);
        client.write_all(b"GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await.unwrap();
        let mut out = Vec::new();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), client.read_to_end(&mut out)).await;
        assert_refused(&String::from_utf8_lossy(&out), 502, "the gateway tunnel is stopping");
    }

    /// More than [`MAX_IN_FLIGHT`] requests: the tunnel is full, a `503`
    /// retried after a second, still marked as the gateway's.
    #[tokio::test]
    async fn a_full_tunnel_is_a_503_marked_as_the_gateways() {
        let tunnel = GatewayTunnel::start().await.unwrap();
        let (tx, _rx) = mpsc::channel(8);
        let generation = tunnel.attach(tx);
        {
            let mut flight = tunnel.flight.lock().unwrap();
            for n in 0..MAX_IN_FLIGHT {
                let (resp_tx, _) = mpsc::channel(1);
                flight.active.insert(format!("held-{n}"), InFlight { generation, tx: resp_tx });
            }
        }
        let answer = raw(tunnel.local_addr(), "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert_refused(&answer, 503, &format!("more than {MAX_IN_FLIGHT} gateway requests in flight: try again shortly"));
    }

    /// Wait, up to 5 seconds, until `holds`.
    async fn wait_until(what: &str, mut holds: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !holds() {
            assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// A tunnel whose hub carried it and then dropped: requests wait.
    async fn disconnected(reconnect_wait: Duration) -> Arc<GatewayTunnel> {
        let tunnel = GatewayTunnel::start_with_reconnect_wait(reconnect_wait).await.unwrap();
        let (tx, _rx) = mpsc::channel(8);
        let generation = tunnel.attach(tx);
        tunnel.detach(generation);
        assert!(!tunnel.connected());
        tunnel
    }

    #[tokio::test]
    async fn a_request_after_disconnect_waits_for_hub_reconnect_and_succeeds() {
        let tunnel = disconnected(Duration::from_secs(10)).await;
        let addr = tunnel.local_addr();
        let started = std::time::Instant::now();
        let client = tokio::spawn(async move { raw(addr, "POST /v1/messages HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await });
        wait_until("the request to wait", || tunnel.waiting() == 1).await;
        assert_eq!(tunnel.in_flight(), 0);
        tokio::time::sleep(Duration::from_millis(50)).await;
        let (tx, mut rx) = mpsc::channel(8);
        tunnel.attach(tx);
        let Some(NodeFrame::GatewayHttpReq(req)) = rx.recv().await else { panic!("no request on the new connection") };
        assert_eq!((req.method.as_str(), req.path_and_query.as_str()), ("POST", "/v1/messages"));
        assert_eq!(b64_decode(&req.body_b64).unwrap(), b"{}");
        assert_eq!((tunnel.waiting(), tunnel.in_flight()), (0, 1));
        let id = req.req_id;
        tunnel.deliver(HubFrame::GatewayHttpHead(GatewayHttpHead { req_id: id.clone(), status: 200, headers: vec![("content-type".into(), "text/event-stream".into())] }));
        tunnel.deliver(HubFrame::GatewayHttpChunk(GatewayHttpChunk { req_id: id.clone(), data_b64: b64_encode(b"data: one\n\n") }));
        tunnel.deliver(HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: id, error: None }));
        let answer = client.await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert!(answer.contains("data: one"), "{answer}");
        assert!(started.elapsed() < Duration::from_secs(10), "it went as the hub came back, not at the end of the wait");
        assert_eq!((tunnel.waiting(), tunnel.in_flight()), (0, 0));
    }

    #[tokio::test]
    async fn a_request_after_disconnect_returns_502_when_reconnect_wait_expires() {
        let tunnel = disconnected(Duration::from_millis(150)).await;
        let started = std::time::Instant::now();
        let answer = raw(tunnel.local_addr(), "POST /v1/messages HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await;
        assert_refused(&answer, 502, NOT_CONNECTED);
        assert!(started.elapsed() >= Duration::from_millis(150), "it waited for the hub first: {:?}", started.elapsed());
        assert_eq!((tunnel.waiting(), tunnel.in_flight()), (0, 0));
    }

    #[tokio::test]
    async fn closing_tunnel_wakes_waiting_requests_with_stopping_502() {
        let tunnel = disconnected(Duration::from_secs(30)).await;
        let addr = tunnel.local_addr();
        let client = tokio::spawn(async move { raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await });
        wait_until("the request to wait", || tunnel.waiting() == 1).await;
        let started = std::time::Instant::now();
        tunnel.close();
        let answer = client.await.unwrap();
        assert_refused(&answer, 502, STOPPING);
        assert!(started.elapsed() < Duration::from_secs(5), "woken by the stop, not the wait's end");
        assert_eq!(tunnel.waiting(), 0);
        // A hub that connects after the stop is not taken.
        let (tx, mut rx) = mpsc::channel(8);
        tunnel.attach(tx);
        assert!(!tunnel.connected());
        let answer = raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert_refused(&answer, 502, STOPPING);
        assert!(rx.try_recv().is_err(), "nothing went to the hub");
    }

    #[tokio::test]
    async fn waiting_requests_respect_max_in_flight_and_release_slots_on_client_drop() {
        let tunnel = disconnected(Duration::from_secs(30)).await;
        let addr = tunnel.local_addr();
        // All but one place held in flight.
        {
            let mut flight = tunnel.flight.lock().unwrap();
            for n in 0..MAX_IN_FLIGHT - 1 {
                let (resp_tx, _) = mpsc::channel(1);
                flight.active.insert(format!("held-{n}"), InFlight { generation: 0, tx: resp_tx });
            }
        }
        // The last place, waiting; its harness keeps the connection open.
        let mut waiter = tokio::net::TcpStream::connect(addr).await.unwrap();
        waiter.write_all(b"GET /v1/models HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
        wait_until("the request to wait", || tunnel.waiting() == 1).await;
        // Waiting and in flight together fill the tunnel: one more is a 503.
        let started = std::time::Instant::now();
        let answer = raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert_refused(&answer, 503, &format!("more than {MAX_IN_FLIGHT} gateway requests in flight: try again shortly"));
        assert!(started.elapsed() < Duration::from_secs(5), "a full tunnel refuses at once");
        assert_eq!(tunnel.waiting(), 1);
        // The waiting harness goes away: its place is given back.
        drop(waiter);
        wait_until("the waiting place to be given back", || tunnel.waiting() == 0).await;
        assert_eq!(tunnel.in_flight(), MAX_IN_FLIGHT - 1);
    }

    #[tokio::test]
    async fn mark_unsupported_wakes_waiting_requests_immediately() {
        let tunnel = disconnected(Duration::from_secs(30)).await;
        let addr = tunnel.local_addr();
        let client = tokio::spawn(async move { raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await });
        wait_until("the request to wait", || tunnel.waiting() == 1).await;
        let started = std::time::Instant::now();
        tunnel.mark_unsupported();
        let answer = client.await.unwrap();
        assert_refused(&answer, 502, NOT_CONNECTED);
        assert!(started.elapsed() < Duration::from_secs(5), "woken at once, not at the wait's end");
        assert_eq!(tunnel.waiting(), 0);
        // From here a request fails at once, as before any hub.
        let started = std::time::Instant::now();
        let answer = raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert_refused(&answer, 502, NOT_CONNECTED);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    /// Run `hook` the next time a request has taken a connection, before
    /// it is in flight: where the connection can change under it.
    fn before_taken(tunnel: &GatewayTunnel, hook: impl FnOnce(&GatewayTunnel) + Send + 'static) {
        *tunnel.before_taken.lock().unwrap() = Some(Box::new(hook));
    }

    /// All but one of the tunnel's places held in flight, on no connection.
    fn hold_all_but_one(tunnel: &GatewayTunnel) {
        let mut flight = tunnel.flight.lock().unwrap();
        for n in 0..MAX_IN_FLIGHT - 1 {
            let (resp_tx, _) = mpsc::channel(1);
            flight.active.insert(format!("held-{n}"), InFlight { generation: 0, tx: resp_tx });
        }
    }

    /// The hub's whole answer to `req_id`: `200`, one event, its end.
    fn answer_one_event(tunnel: &GatewayTunnel, req_id: &str) {
        tunnel.deliver(HubFrame::GatewayHttpHead(GatewayHttpHead { req_id: req_id.to_owned(), status: 200, headers: vec![("content-type".into(), "text/event-stream".into())] }));
        tunnel.deliver(HubFrame::GatewayHttpChunk(GatewayHttpChunk { req_id: req_id.to_owned(), data_b64: b64_encode(b"data: one\n\n") }));
        tunnel.deliver(HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: req_id.to_owned(), error: None }));
    }

    /// The next frame on a connection, within 5 seconds.
    async fn next_frame(rx: &mut mpsc::Receiver<NodeFrame>, what: &str) -> NodeFrame {
        tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap_or_else(|_| panic!("no {what} in time")).unwrap_or_else(|| panic!("the connection closed before {what}"))
    }

    /// The connection a request took is replaced before the request is
    /// handed to it: nothing of it goes on the old one, it keeps its one
    /// place (the last free), and it crosses on the new connection, never
    /// failed as dropped.
    #[tokio::test]
    async fn a_request_whose_connection_is_replaced_before_it_is_handed_over_goes_on_the_new_one() {
        let tunnel = GatewayTunnel::start_with_reconnect_wait(Duration::from_secs(10)).await.unwrap();
        hold_all_but_one(&tunnel);
        let (old_tx, mut old_rx) = mpsc::channel(8);
        let old = tunnel.attach(old_tx);
        let (new_tx, mut new_rx) = mpsc::channel(8);
        let (replaced_tx, replaced_rx) = std::sync::mpsc::channel();
        before_taken(&tunnel, move |tunnel| {
            let _ = replaced_tx.send(tunnel.attach(new_tx));
        });
        let addr = tunnel.local_addr();
        let client = tokio::spawn(async move { raw(addr, "POST /v1/messages HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await });
        let NodeFrame::GatewayHttpReq(req) = next_frame(&mut new_rx, "request on the new connection").await else { panic!("not a request") };
        let new = replaced_rx.try_recv().expect("the connection was replaced under the request");
        assert!(new > old);
        assert_eq!((req.method.as_str(), req.path_and_query.as_str()), ("POST", "/v1/messages"));
        assert_eq!(b64_decode(&req.body_b64).unwrap(), b"{}");
        // The old connection is let go, and nothing of the request was on it.
        assert!(matches!(old_rx.try_recv(), Err(mpsc::error::TryRecvError::Disconnected)), "nothing went on the old connection");
        // One place, taken once: never refused as full, never counted twice.
        assert_eq!((tunnel.waiting(), tunnel.in_flight()), (0, MAX_IN_FLIGHT));
        answer_one_event(&tunnel, &req.req_id);
        let answer = client.await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert!(answer.contains("data: one"), "{answer}");
        assert_eq!((tunnel.waiting(), tunnel.in_flight()), (0, MAX_IN_FLIGHT - 1));
    }

    /// The connection a request took goes before the request is handed to
    /// it: the request waits again in the place it had (the last free),
    /// sends nothing on the connection gone, and crosses on the next one.
    #[tokio::test]
    async fn a_request_whose_connection_goes_before_it_is_handed_over_waits_for_the_next() {
        let tunnel = GatewayTunnel::start_with_reconnect_wait(Duration::from_secs(10)).await.unwrap();
        hold_all_but_one(&tunnel);
        let (old_tx, mut old_rx) = mpsc::channel(8);
        let old = tunnel.attach(old_tx);
        before_taken(&tunnel, move |tunnel| tunnel.detach(old));
        let addr = tunnel.local_addr();
        let client = tokio::spawn(async move { raw(addr, "POST /v1/messages HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await });
        wait_until("the request to wait again", || tunnel.waiting() == 1).await;
        assert_eq!(tunnel.in_flight(), MAX_IN_FLIGHT - 1);
        assert!(matches!(old_rx.try_recv(), Err(mpsc::error::TryRecvError::Disconnected)), "nothing went on the connection gone");
        // Its place is the last: one more is a 503, and it still waits.
        let answer = raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert_refused(&answer, 503, &format!("more than {MAX_IN_FLIGHT} gateway requests in flight: try again shortly"));
        assert_eq!(tunnel.waiting(), 1);
        assert!(!client.is_finished(), "never failed as dropped");
        let (new_tx, mut new_rx) = mpsc::channel(8);
        tunnel.attach(new_tx);
        let NodeFrame::GatewayHttpReq(req) = next_frame(&mut new_rx, "request on the next connection").await else { panic!("not a request") };
        assert_eq!(b64_decode(&req.body_b64).unwrap(), b"{}");
        assert_eq!((tunnel.waiting(), tunnel.in_flight()), (0, MAX_IN_FLIGHT));
        answer_one_event(&tunnel, &req.req_id);
        let answer = client.await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert_eq!((tunnel.waiting(), tunnel.in_flight()), (0, MAX_IN_FLIGHT - 1));
    }

    /// A request sent back to waiting, its connection gone before it was
    /// handed over, keeps the deadline of its first wait: never a new one.
    #[tokio::test]
    async fn a_request_sent_back_to_waiting_keeps_its_first_deadline() {
        let wait = Duration::from_secs(2);
        let tunnel = disconnected(wait).await;
        let addr = tunnel.local_addr();
        let started = std::time::Instant::now();
        let client = tokio::spawn(async move { raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await });
        wait_until("the request to wait", || tunnel.waiting() == 1).await;
        tokio::time::sleep(wait / 2).await;
        // The hub comes back, and goes again as the request takes it.
        before_taken(&tunnel, |tunnel| {
            if let Some((generation, _)) = tunnel.current() {
                tunnel.detach(generation);
            }
        });
        let (tx, mut rx) = mpsc::channel(8);
        tunnel.attach(tx);
        let answer = client.await.unwrap();
        let took = started.elapsed();
        assert_refused(&answer, 502, NOT_CONNECTED);
        assert!(took >= wait, "it waited out its wait: {took:?}");
        // A new deadline would end it no sooner than 3 seconds in.
        assert!(took < wait + wait / 3, "the deadline of its first wait, not a new one: {took:?}");
        assert!(matches!(rx.try_recv(), Err(mpsc::error::TryRecvError::Disconnected)), "nothing went on the connection gone");
        assert_eq!((tunnel.waiting(), tunnel.in_flight()), (0, 0));
    }

    /// The tunnel stopping ends a request in flight at once, and refuses
    /// every one after it. One dropped before its answer's head (as here)
    /// and every refusal are answered `502` with `Retry-After: 1`; one
    /// already streaming its `200` body ends with that body cut (an I/O
    /// error, no `Retry-After`), which the hub still resumes when the
    /// harness surfaces that error's text.
    #[tokio::test]
    async fn closing_tunnel_ends_requests_in_flight_and_refuses_new_ones() {
        let tunnel = GatewayTunnel::start().await.unwrap();
        let (tx, mut rx) = mpsc::channel(8);
        tunnel.attach(tx);
        let addr = tunnel.local_addr();
        let client = tokio::spawn(async move { raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await });
        let NodeFrame::GatewayHttpReq(_) = next_frame(&mut rx, "request").await else { panic!("not a request") };
        assert_eq!(tunnel.in_flight(), 1);
        tunnel.close();
        let answer = client.await.unwrap();
        assert_refused(&answer, 502, DROPPED);
        assert_eq!((tunnel.waiting(), tunnel.in_flight()), (0, 0));
        assert!(!tunnel.connected());
        let answer = raw(addr, "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert_refused(&answer, 502, STOPPING);
    }

    #[tokio::test]
    async fn bad_request_fails_fast_even_while_disconnected() {
        let tunnel = disconnected(Duration::from_secs(30)).await;
        let addr = tunnel.local_addr();
        let started = std::time::Instant::now();
        let answer = raw(addr, "CONNECT evil.example:443 HTTP/1.1\r\nHost: evil.example:443\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 4"), "{answer}");
        let answer = raw(addr, "GET /a/../b HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
        let answer = raw(addr, &format!("POST /v1/messages HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", REQ_BODY_MAX + 1)).await;
        assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
        assert!(started.elapsed() < Duration::from_secs(5), "refused before any wait: {:?}", started.elapsed());
        assert_eq!((tunnel.waiting(), tunnel.in_flight()), (0, 0));
    }
}
