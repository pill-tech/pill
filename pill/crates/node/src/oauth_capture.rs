//! A sign-in's return caught on this machine's own loopback, for the hub
//! ([`HubFrame::OauthCapture`]): the browser a person signs in with here is
//! sent back to `http://127.0.0.1:<port>/…`, and this answers there, so
//! nobody pastes the address.
//!
//! A catcher listens on loopback alone (`127.0.0.1`, and `[::1]` where the
//! machine has it), never on an address another machine reaches. It holds
//! the one `state` its return must name and nothing else of the sign-in: a
//! request without it, compared in constant time, is answered `400` and the
//! catcher goes on. The first with it is shown a page that loads nothing,
//! and its query is handed to the hub. One nobody comes back to ends when
//! its time is up, or as the hub calls it off.
//!
//! A port is listened on once, however many returns come back to it
//! ([`Door`]): `127.0.0.1:51180` is every dynamically registered
//! integration's, and a sign-in started again waits on the port the one
//! before it still has. Each return goes to the order whose path and `state`
//! it names, and the port is let go with the last of them. Every bind and
//! every close is made under one lock, so this node never takes a listener
//! of its own for another program's.
//!
//! The query carries the provider's one-time code: it goes to the hub
//! alone, never to a log, a file or the page, which takes it off its own
//! address whether the return was taken or refused. It is kept in memory until its
//! order's time is up or the hub calls the order off: the line may drop
//! before the hub has read it, and the hub, giving the order again, is given
//! the return again. The hub takes it once.
//!
//! A return caught elsewhere, for a sign-in this node runs, is handed to
//! that sign-in's own program here ([`deliver`]): one `GET` to the loopback
//! address the program printed ([`crate::integrations::callback_for`]), and
//! nothing the hub may choose but the query. Never a tunnel. What came of it
//! is said back in one of a few words
//! ([`NodeFrame::OauthCaptureDelivered`]), so nobody waits for a sign-in
//! whose return was lost.
//!
//! [`HubFrame::OauthCapture`]: pill_proto::wire::HubFrame::OauthCapture

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use pill_proto::integrations_exec::OwnerStepCallback;
use pill_proto::oauth_page::{Returned, PAGE_STYLE_SHA256, SCRUB_URL_SCRIPT, SCRUB_URL_SCRIPT_SHA256};
use pill_proto::wire::{
    oauth_state_of, NodeFrame, OauthCaptureCaughtFrame, OauthCaptureDeliver, OauthCaptureDeliveredFrame, OauthCaptureOrder, OauthCaptureStateFrame, OAUTH_CAPTURE_CLOSED, OAUTH_CAPTURE_ERROR,
    OAUTH_CAPTURE_LISTENING, OAUTH_CAPTURE_PORT_IN_USE, OAUTH_CAPTURE_QUERY_MOST, OAUTH_CAPTURE_TTL_MOST_MS, OAUTH_DELIVERY_NOT_LISTENING, OAUTH_DELIVERY_NOT_WAITING, OAUTH_DELIVERY_REFUSED,
};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Notify, Semaphore};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{timeout, Instant};

use crate::node::Node;

/// The most returns waited for at once.
const MOST: usize = 16;
/// The most returns kept for the hub to be given again.
const KEPT_MOST: usize = MOST * 4;
/// The most connections one port answers at once: a browser opens some
/// ahead that it never writes to. More wait their turn.
const CONNECTIONS_MOST: usize = 64;
/// The most of a request's head read: its query, and the cookies a browser
/// keeps for `localhost`, whichever program there set them.
const HEAD_MOST: usize = 64 * 1024;
/// How long a connection has to say its request.
const HEAD_WITHIN: Duration = Duration::from_secs(10);
/// How long the answer has to go out.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);
/// What a refused request still sends is read and let go this long, and this
/// much of it, so that its answer is read rather than lost to a reset.
const DRAIN_WITHIN: Duration = Duration::from_millis(200);
const DRAIN_MOST: usize = 64 * 1024;
/// How long a program on the port has to take a connection, to be told of.
const ANSWERS_WITHIN: Duration = Duration::from_millis(250);
/// Whether a loopback port that neither takes a connection nor refuses it in
/// [`ANSWERS_WITHIN`] is some program's (one too busy to take it). Not on
/// Windows, where a port nobody has is silent for about two seconds too.
const SILENT_IS_TAKEN: bool = !cfg!(windows);
/// How long a program waiting for its return has to take the connection, on
/// each loopback, and the request.
const DELIVER_WITHIN: Duration = Duration::from_secs(5);
/// How long it has to answer. Many trade the code before they do, and give
/// that up where the browser is gone: as patient as a browser would be.
const DELIVER_ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// The most of its answer read, to its end: nothing is done with it, but a
/// program cut off while it writes one may fail its sign-in.
const DELIVER_ANSWER_MOST: usize = 64 * 1024;
/// How much of it says its status: `HTTP/1.1 200`.
const STATUS_LINE: usize = 12;
/// How many free ports the OS is asked for until one is free on both
/// loopbacks.
const PORT_TRIES: usize = 8;
/// The longest `state` or path of an order.
const WORD_MOST: usize = 2048;
/// The longest id of one.
const ID_MOST: usize = 128;

const V4: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const V6: IpAddr = IpAddr::V6(Ipv6Addr::LOCALHOST);

/// What a catcher says to the hub.
type Say = Arc<dyn Fn(NodeFrame) + Send + Sync>;

/// A catcher going.
struct Live {
    stop: Arc<Notify>,
    wanted: Arc<Wanted>,
    /// That it listens, once it does.
    said: Option<OauthCaptureStateFrame>,
}

/// A return caught, kept to be told again.
struct Kept {
    /// None once the hub called its order off: it has it, or wants it no
    /// longer.
    query: Option<String>,
    until: Instant,
}

#[derive(Default)]
struct Going {
    live: HashMap<String, Live>,
    /// The ones that caught their return, until their time is up: the hub
    /// may give one again before it has read that, and it is never listened
    /// for twice.
    done: HashMap<String, Kept>,
}

/// The catchers going, by their orders' ids.
#[derive(Default)]
struct Catchers {
    going: Mutex<Going>,
    /// The ports listened on. Held over every bind and every close.
    doors: tokio::sync::Mutex<HashMap<u16, Door>>,
}

fn catchers() -> &'static Arc<Catchers> {
    static CATCHERS: OnceLock<Arc<Catchers>> = OnceLock::new();
    CATCHERS.get_or_init(Default::default)
}

/// Catch the return an order names. The same order again is told how its
/// catcher stands, or given the return it caught.
pub fn take(node: &Arc<Node>, order: OauthCaptureOrder) {
    let to = node.clone();
    let say: Say = Arc::new(move |frame| to.link.send(frame));
    if node.shared.in_sandbox() {
        return say(state(&order.id, OAUTH_CAPTURE_ERROR, None, Some("no browser comes back to a cloud sandbox".into())));
    }
    catchers().start(order, say);
}

/// Stop listening for the return of the order `id`, and let go of what it
/// caught.
pub fn cancel(id: &str) {
    catchers().cancel(id);
}

/// Hand a return caught on another machine to the program of the live
/// sign-in it names, that waits for it on this one's loopback, and tell the
/// hub what came of it.
pub fn deliver(node: &Arc<Node>, order: OauthCaptureDeliver) {
    let to = node.clone();
    deliver_saying(order, move |frame| to.link.send(frame));
}

/// [`deliver`], what came of it said to `say`, once.
pub(crate) fn deliver_saying(order: OauthCaptureDeliver, say: impl FnOnce(NodeFrame) + Send + 'static) {
    tokio::spawn(async move {
        // Never the query, nor why in words that might hold it.
        let lost = match delivered(&order).await {
            Ok(()) => {
                tracing::info!(session = %order.id, port = order.port, "a sign-in's return was handed to its program");
                None
            }
            Err(Undelivered { reason, why }) => {
                tracing::warn!(session = %order.id, port = order.port, why, "a sign-in's return was not handed to its program");
                Some(reason.to_owned())
            }
        };
        say(NodeFrame::OauthCaptureDelivered(OauthCaptureDeliveredFrame { id: order.id, ok: lost.is_none(), reason: lost }));
    });
}

/// Why a return was not handed on: the word for the hub
/// ([`OauthCaptureDeliveredFrame::reason`]), and this machine's log's own.
#[derive(Debug, PartialEq, Eq)]
struct Undelivered {
    reason: &'static str,
    why: &'static str,
}

async fn delivered(order: &OauthCaptureDeliver) -> Result<(), Undelivered> {
    let not_waiting = |why| Undelivered { reason: OAUTH_DELIVERY_NOT_WAITING, why };
    // It is written into a request line: one word of plain text.
    if order.query.is_empty() || order.query.len() > OAUTH_CAPTURE_QUERY_MOST || !order.query.bytes().all(|b| b.is_ascii_graphic() && b != b'#') {
        return Err(not_waiting("it is no query"));
    }
    // Used up here, before anything is dialed: a second is refused.
    let to = crate::integrations::callback_for(order).map_err(not_waiting)?;
    hand_on(&to, &order.query).await
}

/// One `GET` to where a sign-in's program listens, and its answer read and
/// let go but for its status: one that says the request was in error leaves
/// a program that waits on, for a return that will not come again. One that
/// answers nothing took it: many end as they have the code. The address is
/// the one this node read from the program itself: `localhost` is whichever
/// loopback it listens on, `127.0.0.1` that alone, as a browser takes them.
async fn hand_on(to: &OwnerStepCallback, query: &str) -> Result<(), Undelivered> {
    let refused = |why| Undelivered { reason: OAUTH_DELIVERY_REFUSED, why };
    let mut line = None;
    let ips: &[IpAddr] = if to.host == "localhost" { &[V4, V6] } else { &[V4] };
    for &ip in ips {
        if let Ok(Ok(open)) = timeout(DELIVER_WITHIN, TcpStream::connect(SocketAddr::new(ip, to.port))).await {
            line = Some(open);
            break;
        }
    }
    let mut line = line.ok_or(Undelivered { reason: OAUTH_DELIVERY_NOT_LISTENING, why: "nothing listens on its port" })?;
    let request = format!("GET {}?{query} HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\n\r\n", to.path, to.host, to.port);
    timeout(DELIVER_WITHIN, line.write_all(request.as_bytes())).await.ok().and_then(Result::ok).ok_or_else(|| refused("its program did not take it"))?;
    let mut head = Vec::with_capacity(STATUS_LINE);
    let answered = async {
        let (mut some, mut left) = ([0u8; 4096], DELIVER_ANSWER_MOST);
        while left > 0 {
            match line.read(&mut some).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    head.extend_from_slice(&some[..n.min(STATUS_LINE - head.len())]);
                    left = left.saturating_sub(n);
                }
            }
        }
    };
    let _ = timeout(DELIVER_ANSWER_WITHIN, answered).await;
    match status_of(&head) {
        Some(400..) => Err(refused("its program answered with an error")),
        _ => Ok(()),
    }
}

/// The status an HTTP answer begins with, if it is one.
fn status_of(head: &[u8]) -> Option<u16> {
    let rest = head.strip_prefix(b"HTTP/1.")?;
    let [_, b' ', status @ ..] = rest else { return None };
    std::str::from_utf8(status.get(..3)?).ok()?.parse().ok()
}

fn state(id: &str, state: &str, bound_port: Option<u16>, detail: Option<String>) -> NodeFrame {
    NodeFrame::OauthCaptureState(OauthCaptureStateFrame { id: id.chars().take(ID_MOST).collect(), state: state.to_owned(), bound_port, detail })
}

/// How a catcher ended.
enum Ended {
    Caught(String),
    /// Nothing caught: the state it ends in, and why.
    Not(&'static str, Option<String>),
}

impl Catchers {
    fn going(&self) -> std::sync::MutexGuard<'_, Going> {
        self.going.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn start(self: &Arc<Self>, order: OauthCaptureOrder, say: Say) {
        let until = Instant::now() + Duration::from_millis(order.ttl_ms.min(OAUTH_CAPTURE_TTL_MOST_MS));
        let (tx, caught) = mpsc::channel(1);
        let wanted = Arc::new(Wanted { path: order.path.clone(), state: order.state.clone(), taken: AtomicBool::new(false), caught: tx });
        let stop = Arc::new(Notify::new());
        {
            let mut going = self.going();
            if let Some(live) = going.live.get(&order.id) {
                if let Some(said) = live.said.clone() {
                    say(NodeFrame::OauthCaptureState(said));
                }
                return;
            }
            // Its line dropped before the hub read it, or only its answer
            // did: the hub takes it once.
            if let Some(kept) = going.done.get(&order.id) {
                if let Some(query) = kept.query.clone() {
                    say(NodeFrame::OauthCaptureCaught(OauthCaptureCaughtFrame { id: order.id, query }));
                }
                return;
            }
            let refused = if going.live.len() >= MOST { Some("this machine waits for too many sign-ins already") } else { unfit(&order) };
            if let Some(why) = refused {
                return say(state(&order.id, OAUTH_CAPTURE_ERROR, None, Some(why.to_owned())));
            }
            going.live.insert(order.id.clone(), Live { stop: stop.clone(), wanted: wanted.clone(), said: None });
        }
        let me = self.clone();
        tokio::spawn(async move {
            // Its port is let go, or left to the others that wait on it, by
            // the time it has ended.
            let ended = me.catch(&order, &say, &wanted, caught, &stop, until).await;
            if me.ended(&order, &say, &wanted, ended, until) {
                tokio::time::sleep_until(until).await;
                me.going().done.remove(&order.id);
            }
        });
    }

    fn cancel(&self, id: &str) {
        let mut going = self.going();
        // Out of the way at once: the same order given again is a new one.
        if let Some(live) = going.live.remove(id) {
            live.wanted.taken.store(true, Ordering::Release);
            live.stop.notify_one();
        }
        if let Some(kept) = going.done.get_mut(id) {
            kept.query = None;
        }
    }

    /// The catcher of `wanted` is over: the hub is told, under the lock every
    /// word of an order's is said under, so none overtakes another. Whether
    /// its return is kept.
    fn ended(&self, order: &OauthCaptureOrder, say: &Say, wanted: &Arc<Wanted>, ended: Ended, until: Instant) -> bool {
        let mut going = self.going();
        let mine = going.live.get(&order.id).is_some_and(|live| Arc::ptr_eq(&live.wanted, wanted));
        if mine {
            going.live.remove(&order.id);
        }
        match ended {
            Ended::Caught(query) => {
                tracing::info!(port = order.port, "a sign-in's return was caught");
                if mine {
                    if going.done.len() >= KEPT_MOST {
                        let oldest = going.done.iter().min_by_key(|(_, kept)| kept.until).map(|(id, _)| id.clone());
                        oldest.and_then(|id| going.done.remove(&id));
                    }
                    going.done.insert(order.id.clone(), Kept { query: Some(query.clone()), until });
                }
                say(NodeFrame::OauthCaptureCaught(OauthCaptureCaughtFrame { id: order.id.clone(), query }));
                mine
            }
            Ended::Not(how, why) => {
                // Called off and given again since: the newer one speaks.
                if !going.live.contains_key(&order.id) {
                    say(state(&order.id, how, None, why));
                }
                false
            }
        }
    }

    async fn catch(&self, order: &OauthCaptureOrder, say: &Say, wanted: &Arc<Wanted>, mut caught: mpsc::Receiver<String>, stop: &Notify, until: Instant) -> Ended {
        let port = match self.open(&order.host, order.port, wanted).await {
            Ok(port) => port,
            Err(BindError::InUse) => return Ended::Not(OAUTH_CAPTURE_PORT_IN_USE, None),
            Err(BindError::NoAddress) => return Ended::Not(OAUTH_CAPTURE_ERROR, Some("this machine has no such loopback address".into())),
            Err(BindError::Other(why)) => return Ended::Not(OAUTH_CAPTURE_ERROR, Some(format!("port {} could not be listened on: {why}", order.port))),
        };
        if let Some(live) = self.going().live.get_mut(&order.id).filter(|live| Arc::ptr_eq(&live.wanted, wanted)) {
            let listening = OauthCaptureStateFrame { id: order.id.clone(), state: OAUTH_CAPTURE_LISTENING.to_owned(), bound_port: Some(port), detail: None };
            live.said = Some(listening.clone());
            say(NodeFrame::OauthCaptureState(listening));
        }
        let mut ended = tokio::select! {
            biased;
            Some(query) = caught.recv() => Ended::Caught(query),
            () = stop.notified() => Ended::Not(OAUTH_CAPTURE_CLOSED, None),
            () = tokio::time::sleep_until(until) => Ended::Not(OAUTH_CAPTURE_CLOSED, Some("nobody came back in time".into())),
        };
        // Its return is being answered as its time runs out: the browser is
        // told it was received, so it is.
        if matches!(ended, Ended::Not(_, Some(_)))
            && wanted.taken.swap(true, Ordering::AcqRel)
            && let Ok(Some(query)) = timeout(ANSWER_WITHIN * 2, caught.recv()).await
        {
            ended = Ended::Caught(query);
        }
        self.let_go(port, wanted).await;
        ended
    }

    /// Waits for `wanted` on `port` (0: any free one) of the loopbacks a
    /// redirect to `host` may reach: the port already listened on here, or
    /// one bound now. The port it is.
    async fn open(&self, host: &str, port: u16, wanted: &Arc<Wanted>) -> Result<u16, BindError> {
        let mut doors = self.doors.lock().await;
        if let Some(door) = doors.get_mut(&port) {
            let held: Vec<IpAddr> = door.listening.iter().map(|(ip, _)| *ip).collect();
            let (more, _) = hold(host, port, &held).await?;
            door.wait_for(wanted.clone(), more);
            return Ok(port);
        }
        let (listeners, port) = bind(host, port).await?;
        doors.entry(port).or_insert_with(Door::new).wait_for(wanted.clone(), listeners);
        Ok(port)
    }

    /// Waits no longer for `wanted` on `port`, which is let go with the last
    /// return waited for there: free once this is done.
    async fn let_go(&self, port: u16, wanted: &Arc<Wanted>) {
        let mut doors = self.doors.lock().await;
        let Some(door) = doors.get(&port) else { return };
        let left = {
            let mut waiting = door.shared.waiting();
            waiting.retain(|one| !Arc::ptr_eq(one, wanted));
            waiting.len()
        };
        if left == 0
            && let Some(door) = doors.remove(&port)
        {
            door.close().await;
        }
    }
}

/// Why an order is not one to listen for, if it is not.
fn unfit(order: &OauthCaptureOrder) -> Option<&'static str> {
    let plain = |text: &str| text.len() <= WORD_MOST && !text.chars().any(|c| c.is_whitespace() || c.is_control());
    if order.id.is_empty() || order.id.len() > ID_MOST {
        Some("the order names no id of its own")
    } else if !matches!(order.host.as_str(), "127.0.0.1" | "localhost" | "[::1]") {
        Some("a sign-in's return is caught on this machine's loopback alone")
    } else if !order.path.starts_with('/') || order.path.contains(['?', '#']) || !plain(&order.path) {
        Some("the order names no path")
    } else if order.state.is_empty() || order.state.len() > WORD_MOST {
        Some("the order names no state")
    } else {
        None
    }
}

// ------------------------------------------------------------- the ports

/// One port listened on, for every return that comes back to it.
struct Door {
    shared: Arc<Shared>,
    /// The loopbacks it is held on, each with the task that listens there.
    listening: Vec<(IpAddr, JoinHandle<()>)>,
}

/// What a port's listeners share.
struct Shared {
    waiting: Mutex<Vec<Arc<Wanted>>>,
    connections: Arc<Semaphore>,
}

impl Shared {
    fn waiting(&self) -> std::sync::MutexGuard<'_, Vec<Arc<Wanted>>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Door {
    fn new() -> Door {
        Door { shared: Arc::new(Shared { waiting: Mutex::default(), connections: Arc::new(Semaphore::new(CONNECTIONS_MOST)) }), listening: Vec::new() }
    }

    /// Waits for `wanted` too, on `more` loopbacks beside those it has.
    fn wait_for(&mut self, wanted: Arc<Wanted>, more: Vec<Listener>) {
        self.shared.waiting().push(wanted);
        for listener in more {
            let Ok(at) = listener.local_addr() else { continue };
            self.listening.push((at.ip(), tokio::spawn(listen(listener, self.shared.clone()))));
        }
    }

    /// Its listeners closed, and every connection still open with them: the
    /// port is free once this is done.
    async fn close(self) {
        for (_, task) in &self.listening {
            task.abort();
        }
        for (_, task) in self.listening {
            let _ = task.await;
        }
    }
}

/// Answers what comes to one listener, until it is ended.
async fn listen(listener: Listener, shared: Arc<Shared>) {
    // Dropped with this, and every connection still open with it.
    let mut open = JoinSet::new();
    loop {
        while open.try_join_next().is_some() {}
        let Ok(slot) = shared.connections.clone().acquire_owned().await else { return };
        match listener.0.accept().await {
            Ok((stream, _)) => {
                let shared = shared.clone();
                open.spawn(async move {
                    answer(stream, &shared).await;
                    drop(slot);
                });
            }
            // Out of files, or a connection gone again: never a spin.
            Err(_) => {
                drop(slot);
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

/// A listener whose port is free as it is dropped. Closing alone may not do
/// it: a program this node starts at that moment holds a copy of every open
/// socket until its `exec`. Shut down, no copy listens. (Linux does so; where
/// a listener cannot be shut down, this is a plain close.)
struct Listener(TcpListener);

impl Listener {
    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.0.local_addr()
    }
}

#[cfg(unix)]
impl Drop for Listener {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        // SAFETY: the socket is this listener's own, and open until after this.
        unsafe { libc::shutdown(self.0.as_raw_fd(), libc::SHUT_RDWR) };
    }
}

/// Why a loopback address is not listened on.
#[derive(Debug, PartialEq, Eq)]
enum BindError {
    /// Another program has the port.
    InUse,
    /// This machine has no such address (`[::1]` with IPv6 off).
    NoAddress,
    Other(String),
}

impl BindError {
    fn of(why: &std::io::Error) -> BindError {
        match why.kind() {
            ErrorKind::AddrInUse => BindError::InUse,
            // Windows says so of a port another program holds for itself
            // alone. Elsewhere it is one this account may not have (80).
            ErrorKind::PermissionDenied if cfg!(windows) => BindError::InUse,
            ErrorKind::AddrNotAvailable => BindError::NoAddress,
            _ if why.raw_os_error().is_some_and(|code| NO_FAMILY.contains(&code)) => BindError::NoAddress,
            _ => BindError::Other(why.to_string()),
        }
    }
}

/// The OS's errors for an address family it does not have.
#[cfg(unix)]
const NO_FAMILY: &[i32] = &[libc::EAFNOSUPPORT, libc::EPROTONOSUPPORT];
/// WSAEAFNOSUPPORT.
#[cfg(windows)]
const NO_FAMILY: &[i32] = &[10047];

/// The loopback listeners for a redirect to `host` (`port` 0: any free
/// one), and their port.
async fn bind(host: &str, port: u16) -> Result<(Vec<Listener>, u16), BindError> {
    if port == 0 { first_free(host, [0; PORT_TRIES]).await } else { hold(host, port, &[]).await }
}

/// The first of `ports` (0: one the OS picks) free for a redirect to `host`.
/// The OS picks one free on the first loopback alone: another program may
/// have it on the second.
async fn first_free(host: &str, ports: impl IntoIterator<Item = u16>) -> Result<(Vec<Listener>, u16), BindError> {
    for port in ports {
        match hold(host, port, &[]).await {
            Err(BindError::InUse) => {}
            bound => return bound,
        }
    }
    Err(BindError::InUse)
}

/// `port` held on the loopbacks a redirect to `host` may reach, but for
/// those `held` already. `localhost` is either, and a program on the other
/// one would be given the code: both are held, or it fails, unless this
/// machine has no `[::1]` at all. The loopback the browser is not sent to is
/// held where it is free.
async fn hold(host: &str, mut port: u16, held: &[IpAddr]) -> Result<(Vec<Listener>, u16), BindError> {
    let (first, second) = if host == "[::1]" { (V6, V4) } else { (V4, V6) };
    let mut listeners = Vec::new();
    if !held.contains(&first) {
        let listener = listen_on(first, port).await?;
        port = listener.local_addr().map_err(|why| BindError::of(&why))?.port();
        listeners.push(listener);
    }
    if !held.contains(&second) {
        match listen_on(second, port).await {
            Ok(listener) => listeners.push(listener),
            Err(why) if host == "localhost" && why != BindError::NoAddress => return Err(why),
            Err(_) => {}
        }
    }
    Ok((listeners, port))
}

/// One loopback address listened on. A program that answers there already
/// has it, even one on every address at once (macOS's AirPlay Receiver on
/// 5000), which some systems would let this take the port from.
async fn listen_on(ip: IpAddr, port: u16) -> Result<Listener, BindError> {
    let at = SocketAddr::new(ip, port);
    if port != 0 && taken(at).await {
        return Err(BindError::InUse);
    }
    TcpListener::bind(at).await.map(Listener).map_err(|why| BindError::of(&why))
}

/// Whether some program has the loopback address `at` now.
async fn taken(at: SocketAddr) -> bool {
    match timeout(ANSWERS_WITHIN, TcpStream::connect(at)).await {
        // A connection to itself (its own port drawn at random) is no
        // program's.
        Ok(Ok(line)) => line.local_addr().ok() != line.peer_addr().ok(),
        // Nobody there, or no such address here: the bind says which.
        Ok(Err(_)) => false,
        Err(_) => SILENT_IS_TAKEN,
    }
}

// -------------------------------------------------------- one connection

/// The return a catcher waits for.
struct Wanted {
    path: String,
    state: String,
    /// One had it, or it is waited for no longer: any other is refused.
    taken: AtomicBool,
    caught: mpsc::Sender<String>,
}

/// What a request is answered.
enum Judged {
    /// It is the return waited for, with its query.
    Return(Arc<Wanted>, String),
    Refused(u16),
}

/// What the request line `line` is to a port that waits for `waiting`. A
/// return is its order's from here on.
fn judge(line: &str, waiting: &[Arc<Wanted>]) -> Judged {
    let mut words = line.split(' ');
    let (Some(method), Some(target), Some(version), None) = (words.next(), words.next(), words.next(), words.next()) else { return Judged::Refused(400) };
    if !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
        return Judged::Refused(400);
    }
    let target = target.split('#').next().unwrap_or_default();
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let here: Vec<&Arc<Wanted>> = waiting.iter().filter(|wanted| wanted.path == path).collect();
    if here.is_empty() {
        return Judged::Refused(404);
    }
    if method != "GET" {
        return Judged::Refused(405);
    }
    if query.len() > OAUTH_CAPTURE_QUERY_MOST {
        return Judged::Refused(414);
    }
    let Some(state) = oauth_state_of(query) else { return Judged::Refused(400) };
    // Compared with every one's, whichever it is.
    let mut its = Vec::new();
    for wanted in here {
        if bool::from(state.as_bytes().ct_eq(wanted.state.as_bytes())) {
            its.push(wanted);
        }
    }
    match its.into_iter().find(|wanted| !wanted.taken.swap(true, Ordering::AcqRel)) {
        Some(wanted) => Judged::Return(wanted.clone(), query.to_owned()),
        None => Judged::Refused(400),
    }
}

/// Why a connection says no request.
enum Unsaid {
    /// Its head is longer than one may be.
    TooLong,
    /// It ended first.
    Gone,
}

/// The request line of what comes on `stream`, its whole head read.
async fn request_line(stream: &mut TcpStream) -> Result<String, Unsaid> {
    let mut head = Vec::with_capacity(4096);
    loop {
        let from = head.len().saturating_sub(3);
        if stream.read_buf(&mut head).await.map_err(|_| Unsaid::Gone)? == 0 {
            return Err(Unsaid::Gone);
        }
        if head.len() > HEAD_MOST {
            return Err(Unsaid::TooLong);
        }
        if head[from..].windows(4).any(|end| end == b"\r\n\r\n") {
            break;
        }
    }
    let line = head.split(|byte| *byte == b'\r').next().unwrap_or_default();
    // One that is no text is no request either: refused as such.
    Ok(String::from_utf8(line.to_vec()).unwrap_or_default())
}

/// Answers one connection. The return is answered whole before it is
/// handed on: the port may close once it is.
async fn answer(mut stream: TcpStream, shared: &Shared) {
    let judged = match timeout(HEAD_WITHIN, request_line(&mut stream)).await {
        Ok(Ok(line)) => judge(&line, &shared.waiting()),
        Ok(Err(Unsaid::TooLong)) => Judged::Refused(431),
        Ok(Err(Unsaid::Gone)) | Err(_) => return,
    };
    let reply = match &judged {
        Judged::Return(_, query) => reply(200, "text/html; charset=utf-8", &Returned::of(query).page(Some(SCRUB_URL_SCRIPT))),
        // What a browser may be left on with a code in its address. It would
        // title an answer that has no title by that address.
        Judged::Refused(status @ (400 | 404 | 414 | 431)) => reply(*status, "text/html; charset=utf-8", &Returned::Failed.page(Some(SCRUB_URL_SCRIPT))),
        Judged::Refused(status) => reply(*status, "text/plain; charset=utf-8", "This is not the sign-in Pill is waiting for. Go back to Pill."),
    };
    let _ = timeout(ANSWER_WITHIN, async {
        stream.write_all(reply.as_bytes()).await?;
        stream.flush().await?;
        stream.shutdown().await
    })
    .await;
    match judged {
        Judged::Return(wanted, query) => {
            let _ = wanted.caught.try_send(query);
        }
        Judged::Refused(_) => drain(&mut stream).await,
    }
}

/// Reads and lets go of what a refused request still sends.
async fn drain(stream: &mut TcpStream) {
    let _ = timeout(DRAIN_WITHIN, async {
        let (mut sink, mut left) = ([0u8; 4096], DRAIN_MOST);
        while left > 0 {
            match stream.read(&mut sink).await {
                Ok(0) | Err(_) => break,
                Ok(n) => left = left.saturating_sub(n),
            }
        }
    })
    .await;
}

fn reply(status: u16, kind: &str, body: &str) -> String {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        414 => "URI Too Long",
        431 => "Request Header Fields Too Large",
        _ => "Bad Request",
    };
    format!(
        "HTTP/1.1 {status} {reason}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\ncontent-security-policy: {}\r\ncache-control: no-store\r\nreferrer-policy: no-referrer\r\nx-content-type-options: nosniff\r\npermissions-policy: camera=(), geolocation=(), microphone=()\r\nconnection: close\r\n\r\n{body}",
        body.len(),
        csp()
    )
}

/// The page's policy: its own style and its one script, each pinned by its
/// hash, and nothing else.
fn csp() -> &'static str {
    static CSP: OnceLock<String> = OnceLock::new();
    CSP.get_or_init(|| {
        format!("default-src 'none'; script-src 'sha256-{SCRUB_URL_SCRIPT_SHA256}'; style-src 'sha256-{PAGE_STYLE_SHA256}'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: &str = "state-0123456789-abcdef";
    const SOON: Duration = Duration::from_secs(10);

    fn order(port: u16) -> OauthCaptureOrder {
        OauthCaptureOrder { id: "oac_1".into(), host: "127.0.0.1".into(), port, path: "/callback".into(), state: STATE.into(), ttl_ms: 60_000 }
    }

    /// The catchers of a test, and what they say.
    struct World {
        catchers: Arc<Catchers>,
        say: Say,
        said: mpsc::UnboundedReceiver<NodeFrame>,
    }

    impl World {
        fn new() -> World {
            let (tx, said) = mpsc::unbounded_channel();
            World { catchers: Arc::default(), say: Arc::new(move |frame| drop(tx.send(frame))), said }
        }

        fn start(&self, order: OauthCaptureOrder) {
            self.catchers.start(order, self.say.clone());
        }

        async fn next(&mut self) -> NodeFrame {
            timeout(SOON, self.said.recv()).await.expect("said in time").expect("said")
        }

        async fn state(&mut self) -> OauthCaptureStateFrame {
            match self.next().await {
                NodeFrame::OauthCaptureState(state) => state,
                other => panic!("{other:?}"),
            }
        }

        async fn listening(&mut self) -> u16 {
            let state = self.state().await;
            assert_eq!(state.state, OAUTH_CAPTURE_LISTENING, "{state:?}");
            state.bound_port.expect("its port")
        }

        /// The one frame of a return: its order's id and its query.
        async fn caught(&mut self) -> (String, String) {
            match self.next().await {
                NodeFrame::OauthCaptureCaught(caught) => (caught.id, caught.query),
                other => panic!("{other:?}"),
            }
        }
    }

    async fn ask(ip: IpAddr, port: u16, request: String) -> String {
        let mut stream = timeout(SOON, TcpStream::connect((ip, port))).await.unwrap().expect("it listens");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        timeout(SOON, stream.read_to_end(&mut answer)).await.expect("answered in time").unwrap();
        String::from_utf8(answer).unwrap()
    }

    async fn get(port: u16, target: &str) -> String {
        ask(Ipv4Addr::LOCALHOST.into(), port, format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: a={}\r\n\r\n", "x".repeat(9000))).await
    }

    /// `answer` is `status` with Pill's own page titled `title`: its headers,
    /// its style and its script the two its policy pins, its address scrubbed,
    /// and none of `sent` said back. Its body.
    fn shown<'a>(answer: &'a str, status: &str, title: &str, sent: &[&str]) -> &'a str {
        use base64::Engine as _;
        use sha2::Digest as _;
        let (head, body) = answer.split_once("\r\n\r\n").expect("a head and a body");
        assert!(head.starts_with(&format!("HTTP/1.1 {status}\r\n")), "{head}");
        let hash = |tag: &str| {
            let text = body.split_once(&format!("<{tag}>")).and_then(|(_, rest)| rest.split_once(&format!("</{tag}>"))).expect("it has one").0;
            base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(text.as_bytes()))
        };
        let policy = format!("content-security-policy: default-src 'none'; script-src 'sha256-{}'; style-src 'sha256-{}'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'", hash("script"), hash("style"));
        for header in ["content-type: text/html; charset=utf-8", "cache-control: no-store", "referrer-policy: no-referrer", "x-content-type-options: nosniff", "permissions-policy: camera=(), geolocation=(), microphone=()", "connection: close", &format!("content-length: {}", body.len()), &policy] {
            assert!(head.lines().any(|line| line == header), "{header}: {head}");
        }
        assert!(body.contains(&format!("<title>{title}</title>")), "{body}");
        assert!(body.contains("history.replaceState(null,\"\",location.pathname.replace(/^\\/+/,\"/\"))") && body.matches("<script").count() == 1, "{body}");
        for never in sent {
            assert!(!answer.contains(never), "{never}: {answer}");
        }
        body
    }

    /// `answer` is `status` in plain words, with none of `sent` said back.
    fn plain(answer: &str, status: &str, sent: &[&str]) {
        assert!(answer.starts_with(&format!("HTTP/1.1 {status}\r\ncontent-type: text/plain; charset=utf-8\r\n")), "{answer}");
        assert!(answer.contains("\r\npermissions-policy: camera=(), geolocation=(), microphone=()\r\n"), "{answer}");
        for never in sent {
            assert!(!answer.contains(never), "{never}: {answer}");
        }
    }

    /// The loopback port helpers the hub's and the node's integration tests
    /// share: which ports, and when one is free.
    #[allow(dead_code)]
    mod ports {
        include!("../../hub/tests/common/ports.rs");
    }

    /// A port free on both loopbacks, below those the OS hands out: no
    /// connection of another test's is given it between two uses here. Seen by
    /// connecting, never by binding: a program another test starts at that
    /// moment would hold the listener, still listening, until its `exec`. Each
    /// is given once and is this test process's until it ends: these tests let
    /// go of a port and then see that nobody listens there, which another test
    /// process given it meanwhile would. Connections that keep timing out (a
    /// firewall dropping them) stop the look at once ([`ports::free_in`]).
    fn free_port() -> u16 {
        static GIVEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let ports = ports::fixed_ports();
        let span = u64::from(ports.end - ports.start);
        ports::free_in(ports, u64::from(std::process::id()).wrapping_mul(2_654_435_761) % span, &GIVEN)
    }

    fn has_v6() -> bool {
        std::net::TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).is_ok()
    }

    async fn closed(port: u16) -> bool {
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_err()
    }

    #[test]
    fn an_answers_status_is_read_from_its_first_line_alone() {
        for (head, status) in [("HTTP/1.1 200", Some(200)), ("HTTP/1.0 404 Not Found", Some(404)), ("HTTP/1.1 50", None), ("HTTP/1.1  40", None), ("HTTP/2 404", None), ("<p>404</p>", None), ("", None)] {
            assert_eq!(status_of(head.as_bytes()), status, "{head:?}");
        }
    }

    /// A program that writes its page in pieces is let finish it: cut off
    /// after its head, its next write would fail.
    #[tokio::test]
    async fn a_program_answers_its_return_whole() {
        let listener = TcpListener::bind((V4, 0)).await.unwrap();
        let to = OwnerStepCallback { host: "127.0.0.1".into(), port: listener.local_addr().unwrap().port(), path: "/callback".into(), state: STATE.into() };
        let program = tokio::spawn(async move {
            let (mut line, _) = listener.accept().await?;
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                line.read_buf(&mut head).await?;
            }
            line.write_all(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n").await?;
            for _ in 0..8 {
                tokio::time::sleep(Duration::from_millis(30)).await;
                line.write_all(&[b'x'; 4096]).await?;
            }
            line.shutdown().await?;
            // Closed by the other side once it read all of it, never reset.
            line.read(&mut [0u8; 1]).await
        });
        assert_eq!(timeout(SOON, hand_on(&to, &format!("code=c&state={STATE}"))).await.expect("in time"), Ok(()));
        assert_eq!(program.await.unwrap().expect("never cut off"), 0);
    }

    #[tokio::test]
    async fn a_return_without_its_state_is_refused_and_the_next_with_it_is_caught_once() {
        let mut world = World::new();
        let port = free_port();
        world.start(order(port));
        assert_eq!(world.listening().await, port);
        let sent = ["the-code", "state-0123456789", STATE];
        for wrong in ["/callback?code=the-code", "/callback", "/callback?code=the-code&state=state-0123456789-abcdeX", "/callback?code=the-code&state=state", &format!("/callback?code=the-code&state={STATE}&state={STATE}")] {
            shown(&get(port, wrong).await, "400 Bad Request", "Sign-in failed", &sent);
        }
        // `//callback` is no path of the order's, and its page still takes the
        // code off the address (`shown`): as it is, that one would name a host.
        for elsewhere in ["/favicon.ico", "//callback"] {
            shown(&get(port, &format!("{elsewhere}?code=the-code&state={STATE}")).await, "404 Not Found", "Sign-in failed", &sent);
        }
        shown(&get(port, &format!("/callback?code=the-code&state={STATE}&pad={}", "x".repeat(OAUTH_CAPTURE_QUERY_MOST))).await, "414 URI Too Long", "Sign-in failed", &sent);
        plain(&ask(Ipv4Addr::LOCALHOST.into(), port, format!("POST /callback?code=the-code&state={STATE} HTTP/1.1\r\n\r\n")).await, "405 Method Not Allowed", &sent);
        assert!(world.said.try_recv().is_err(), "none of them was the return");

        let answer = get(port, &format!("/callback?code=the%2Fcode&state={STATE}")).await;
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n") && answer.contains("Sign-in received"), "{answer}");
        assert!(!answer.contains("the%2Fcode") && !answer.contains("the/code") && !answer.contains(STATE), "nothing it was sent is said back");
        assert_eq!(world.caught().await, ("oac_1".into(), format!("code=the%2Fcode&state={STATE}")), "the query alone, as it came");
        assert!(closed(port).await, "it listens no longer");

    }

    /// The line may drop with the return on it: the hub, connected again,
    /// gives the order again and is given the return again, until it calls
    /// the order off or its time is up. It is never listened for twice.
    #[tokio::test]
    async fn a_return_the_hub_did_not_read_is_told_again_as_it_gives_the_order_again() {
        let mut world = World::new();
        let port = free_port();
        world.start(order(port));
        world.listening().await;
        let query = format!("code=c&state={STATE}");
        assert!(get(port, &format!("/callback?{query}")).await.starts_with("HTTP/1.1 200 "));
        for _ in 0..3 {
            assert_eq!(world.caught().await, ("oac_1".into(), query.clone()));
            assert!(closed(port).await, "never listened for twice");
            world.start(order(port));
        }
        assert_eq!(world.caught().await.1, query);
        world.catchers.cancel("oac_1");
        world.start(order(port));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(world.said.try_recv().is_err() && closed(port).await, "called off: the hub has it, or wants it no longer");
        assert!(world.catchers.going().done.values().all(|kept| kept.query.is_none()), "and nothing of it is kept");

        world.start(OauthCaptureOrder { id: "oac_2".into(), ttl_ms: 1_000, ..order(port) });
        world.listening().await;
        get(port, &format!("/callback?{query}")).await;
        world.caught().await;
        assert!(world.catchers.going().done.contains_key("oac_2"));
        timeout(SOON, async {
            while world.catchers.going().done.contains_key("oac_2") {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("let go as its time is up");
    }

    /// A sign-in started again: the one before it called off and the new one
    /// ordered at once, or a moment apart, on one port. Never told that the
    /// port is another program's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_called_off_and_the_next_at_once_never_find_the_port_in_use() {
        for host in ["127.0.0.1", "localhost"] {
            let mut world = World::new();
            let port = free_port();
            let of = |round: usize| OauthCaptureOrder { id: format!("r{round}"), host: host.into(), state: format!("state-of-round-{round}"), ..order(port) };
            world.start(of(0));
            assert_eq!(world.listening().await, port);
            // The called off that have not said yet that they closed.
            let mut closing = std::collections::HashSet::new();
            for round in 1..=300 {
                world.catchers.cancel(&format!("r{}", round - 1));
                closing.insert(format!("r{}", round - 1));
                match round % 4 {
                    1 => tokio::task::yield_now().await,
                    2 => tokio::time::sleep(Duration::from_micros(200)).await,
                    3 => std::thread::sleep(Duration::from_micros(50)),
                    _ => {}
                }
                world.start(of(round));
                loop {
                    let said = world.state().await;
                    if said.id == format!("r{round}") {
                        assert_eq!((said.state.as_str(), said.bound_port), (OAUTH_CAPTURE_LISTENING, Some(port)), "{host}, round {round}");
                        break;
                    }
                    assert!(said.state == OAUTH_CAPTURE_CLOSED && closing.remove(&said.id), "{host}, round {round}: {said:?}");
                }
            }
            assert!(get(port, "/callback?code=c&state=state-of-round-299").await.starts_with("HTTP/1.1 400 "));
            assert!(get(port, "/callback?code=c&state=state-of-round-300").await.starts_with("HTTP/1.1 200 "));
            // One called off holds the port until it has ended, which may be
            // after the last one caught its return: the port is let go with
            // whichever is last, and each says so once it has.
            let mut caught = None;
            while caught.is_none() || !closing.is_empty() {
                match world.next().await {
                    NodeFrame::OauthCaptureCaught(it) => assert!(caught.replace(it.id).is_none(), "{host}: once"),
                    NodeFrame::OauthCaptureState(said) => assert!(said.state == OAUTH_CAPTURE_CLOSED && closing.remove(&said.id), "{host}: {said:?}"),
                    other => panic!("{other:?}"),
                }
            }
            assert_eq!(caught.as_deref(), Some("r300"));
            assert!(world.catchers.doors.lock().await.is_empty(), "{host}: let go with the last");
            assert!(closed(port).await, "{host}: it listens no longer");
        }
    }

    /// The same order called off and given again at once is a new one: what
    /// the first still had to say of its end is not said over it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_order_called_off_and_given_again_listens() {
        let mut world = World::new();
        let port = free_port();
        world.start(order(port));
        world.listening().await;
        for round in 0..50 {
            world.catchers.cancel("oac_1");
            world.start(order(port));
            let mut last = world.state().await;
            while last.state != OAUTH_CAPTURE_LISTENING {
                last = world.state().await;
            }
            assert!(!closed(port).await, "round {round}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(world.said.try_recv().is_err(), "nothing said over it");
        assert!(get(port, &format!("/callback?code=c&state={STATE}")).await.starts_with("HTTP/1.1 200 "));
        world.caught().await;
    }

    /// Two integrations' sign-ins at once on the port both come back to: one
    /// listener, each return its own order's, and the port let go with the
    /// last.
    #[tokio::test]
    async fn two_orders_on_one_port_each_catch_their_own_return() {
        let mut world = World::new();
        let port = free_port();
        world.start(OauthCaptureOrder { id: "one".into(), state: "state-one".into(), ..order(port) });
        world.start(OauthCaptureOrder { id: "two".into(), state: "state-two".into(), ..order(port) });
        world.start(OauthCaptureOrder { id: "three".into(), host: "localhost".into(), path: "/other".into(), state: "state-three".into(), ..order(port) });
        for _ in 0..3 {
            assert_eq!(world.listening().await, port);
        }
        assert_eq!(world.catchers.doors.lock().await.len(), 1);
        for (target, status) in [("/callback?code=c&state=state-none", 400), ("/callback?code=c&state=state-three", 400), ("/other?code=c&state=state-one", 400), ("/none?code=c&state=state-one", 404)] {
            assert!(get(port, target).await.starts_with(&format!("HTTP/1.1 {status} ")), "{target}");
        }
        assert!(get(port, "/callback?code=2&state=state-two").await.starts_with("HTTP/1.1 200 "));
        assert_eq!(world.caught().await, ("two".into(), "code=2&state=state-two".into()));
        assert!(get(port, "/callback?code=2&state=state-two").await.starts_with("HTTP/1.1 400 "), "once");
        world.catchers.cancel("three");
        assert_eq!(world.state().await.id, "three");
        assert!(get(port, "/callback?code=1&state=state-one").await.starts_with("HTTP/1.1 200 "));
        assert_eq!(world.caught().await, ("one".into(), "code=1&state=state-one".into()));
        assert!(closed(port).await && world.catchers.doors.lock().await.is_empty(), "let go with the last");
    }

    /// A port this node has on `127.0.0.1` alone, another program's on
    /// `[::1]`: no `localhost` sign-in shares it, and the one there goes on.
    #[tokio::test]
    async fn a_port_shared_is_held_on_every_loopback_its_order_needs() {
        if !has_v6() {
            return;
        }
        let mut world = World::new();
        let port = free_port();
        // Free as it is dropped, whatever another test starts at that moment.
        let other = Listener(TcpListener::bind((V6, port)).await.unwrap());
        world.start(OauthCaptureOrder { id: "one".into(), ..order(port) });
        assert_eq!(world.listening().await, port);
        world.start(OauthCaptureOrder { id: "two".into(), host: "localhost".into(), ..order(port) });
        assert_eq!(world.state().await.state, OAUTH_CAPTURE_PORT_IN_USE);
        assert!(!closed(port).await);
        drop(other);
        world.start(OauthCaptureOrder { id: "three".into(), host: "localhost".into(), state: "state-three".into(), ..order(port) });
        assert_eq!(world.listening().await, port, "held on both once it can be");
        assert!(ask(V6, port, "GET /callback?code=c&state=state-three HTTP/1.1\r\n\r\n".into()).await.starts_with("HTTP/1.1 200 "));
        assert_eq!(world.caught().await.0, "three");
    }

    /// The OS picks a port free on `127.0.0.1`, and another program may have
    /// it on `[::1]`: another is picked.
    #[tokio::test]
    async fn a_picked_port_taken_on_the_other_loopback_is_picked_again() {
        if !has_v6() {
            return;
        }
        let port = free_port();
        let _other = std::net::TcpListener::bind((V6, port)).unwrap();
        let (listeners, picked) = first_free("localhost", [port, port, 0]).await.unwrap_or_else(|why| panic!("{why:?}"));
        assert!(picked != port && listeners.len() == 2);
        assert_eq!(first_free("localhost", [port; PORT_TRIES]).await.err(), Some(BindError::InUse), "bounded");
        assert_eq!(first_free("127.0.0.1", [port]).await.map(|(listeners, _)| listeners.len()).ok(), Some(1), "a browser sent to `127.0.0.1` goes to no other");
    }

    /// A program on every address too busy to take a connection has the port
    /// all the same: never bound beside it.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_port_that_does_not_answer_in_time_is_some_programs() {
        let busy = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
        busy.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)).into()).unwrap();
        busy.listen(0).unwrap();
        let at = SocketAddr::new(V4, busy.local_addr().unwrap().as_socket().unwrap().port());
        let mut waiting = Vec::new();
        while let Ok(line) = timeout(Duration::from_millis(100), TcpStream::connect(at)).await {
            waiting.push(line.expect("queued"));
            assert!(waiting.len() < 64, "its queue never filled");
        }
        assert!(taken(at).await);
        assert_eq!(listen_on(V4, at.port()).await.err(), Some(BindError::InUse));
    }

    #[tokio::test]
    async fn what_is_no_request_is_refused_and_the_catcher_goes_on() {
        let mut world = World::new();
        world.start(order(0));
        let port = world.listening().await;
        for version in ["HTTP/1.2", "HTTP/1.", "HTTP/1.1x", "HTTP/2", "http/1.1", ""] {
            let answer = ask(V4, port, format!("GET /callback?code=c&state={STATE} {version}\r\n\r\n")).await;
            assert!(answer.starts_with("HTTP/1.1 400 "), "{version}: {answer}");
        }
        let long = ask(V4, port, format!("GET /callback?code=the-code&state={STATE} HTTP/1.1\r\nCookie: a={}\r\n\r\n", "x".repeat(HEAD_MOST))).await;
        shown(&long, "431 Request Header Fields Too Large", "Sign-in failed", &["the-code", STATE]);
        assert!(world.said.try_recv().is_err(), "none of them was the return");
        assert!(ask(V4, port, format!("GET /callback?code=c&state={STATE} HTTP/1.0\r\n\r\n")).await.starts_with("HTTP/1.1 200 "));
        world.caught().await;
    }

    /// Browsers open connections ahead and leave them idle: none keeps the
    /// return waiting.
    #[tokio::test]
    async fn an_idle_connection_holds_nothing_up() {
        let mut world = World::new();
        world.start(order(0));
        let port = world.listening().await;
        let idle = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        assert!(get(port, &format!("/callback?error=access_denied&state={STATE}")).await.contains("Sign-in cancelled"));
        assert_eq!(world.caught().await.1, format!("error=access_denied&state={STATE}"));
        drop(idle);
    }

    #[tokio::test]
    async fn it_listens_on_both_loopbacks_and_on_nothing_else() {
        for host in ["127.0.0.1", "localhost", "[::1]"] {
            if host == "[::1]" && !has_v6() {
                continue;
            }
            let (listeners, port) = bind(host, 0).await.unwrap_or_else(|why| panic!("{host}: {why:?}"));
            assert_ne!(port, 0);
            for listener in &listeners {
                let at = listener.local_addr().unwrap();
                assert!(at.ip().is_loopback() && at.port() == port, "{host}: {at}");
            }
            assert_eq!(listeners.len(), if has_v6() { 2 } else { 1 }, "{host}");
        }
        if !has_v6() {
            return;
        }
        let mut world = World::new();
        world.start(OauthCaptureOrder { host: "localhost".into(), ..order(0) });
        let port = world.listening().await;
        let answer = ask(Ipv6Addr::LOCALHOST.into(), port, format!("GET /callback?code=c&state={STATE} HTTP/1.1\r\n\r\n")).await;
        assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
        assert_eq!(world.caught().await.1, format!("code=c&state={STATE}"));
        assert!(closed(port).await && TcpStream::connect((Ipv6Addr::LOCALHOST, port)).await.is_err(), "both close");
    }

    #[tokio::test]
    async fn a_port_another_program_has_is_said_at_once() {
        for at in [Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED] {
            let other = std::net::TcpListener::bind((at, 0)).unwrap();
            let mut world = World::new();
            world.start(order(other.local_addr().unwrap().port()));
            let state = world.state().await;
            assert_eq!((state.id.as_str(), state.state.as_str(), state.bound_port), ("oac_1", OAUTH_CAPTURE_PORT_IN_USE, None), "{at}");
        }
        if !has_v6() {
            return;
        }
        // On `[::1]` alone: `localhost` may be it, `127.0.0.1` never is.
        let other = std::net::TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        let port = other.local_addr().unwrap().port();
        assert_eq!(bind("localhost", port).await.err(), Some(BindError::InUse));
        assert_eq!(bind("127.0.0.1", port).await.map(|(listeners, _)| listeners.len()).ok(), Some(1));
    }

    #[tokio::test]
    async fn one_out_of_time_or_called_off_closes() {
        let mut world = World::new();
        world.start(OauthCaptureOrder { ttl_ms: 300, ..order(0) });
        let port = world.listening().await;
        let state = world.state().await;
        assert_eq!((state.state.as_str(), state.detail.is_some()), (OAUTH_CAPTURE_CLOSED, true));
        assert!(closed(port).await);

        world.start(OauthCaptureOrder { id: "oac_2".into(), ..order(0) });
        let port = world.listening().await;
        world.start(OauthCaptureOrder { id: "oac_2".into(), ..order(0) });
        assert_eq!(world.listening().await, port, "the same one again is told how it stands");
        world.catchers.cancel("oac_9");
        assert!(!closed(port).await, "another's");
        world.catchers.cancel("oac_2");
        assert_eq!(world.state().await.state, OAUTH_CAPTURE_CLOSED);
        assert!(closed(port).await && world.catchers.going().live.is_empty());

        // Called off before it listens at all.
        world.start(OauthCaptureOrder { id: "oac_3".into(), ..order(0) });
        world.catchers.cancel("oac_3");
        loop {
            let state = world.state().await;
            if state.state == OAUTH_CAPTURE_CLOSED {
                break;
            }
            assert_eq!(state.state, OAUTH_CAPTURE_LISTENING);
        }
    }

    #[tokio::test]
    async fn an_order_for_anywhere_but_loopback_is_refused() {
        let mut world = World::new();
        for host in ["0.0.0.0", "[::]", "::", "192.168.1.4", "localhost.example.com", "", "127.0.0.2"] {
            world.start(OauthCaptureOrder { host: host.into(), ..order(0) });
            assert_eq!(world.state().await.state, OAUTH_CAPTURE_ERROR, "{host}");
        }
        for not in [OauthCaptureOrder { path: "callback".into(), ..order(0) }, OauthCaptureOrder { path: "/a?b".into(), ..order(0) }, OauthCaptureOrder { path: "/a b".into(), ..order(0) }, OauthCaptureOrder { state: String::new(), ..order(0) }] {
            world.start(not.clone());
            assert_eq!(world.state().await.state, OAUTH_CAPTURE_ERROR, "{not:?}");
        }
        for id in [String::new(), "x".repeat(ID_MOST + 1)] {
            world.start(OauthCaptureOrder { id, ..order(0) });
            let said = world.state().await;
            assert!(said.state == OAUTH_CAPTURE_ERROR && said.id.len() <= ID_MOST, "{said:?}");
        }
        assert!(world.catchers.going().live.is_empty());
        for n in 0..MOST {
            world.start(OauthCaptureOrder { id: format!("n{n}"), ..order(0) });
            world.listening().await;
        }
        world.start(OauthCaptureOrder { id: "more".into(), ..order(0) });
        assert_eq!(world.state().await.state, OAUTH_CAPTURE_ERROR);
    }

    /// The page every part of Pill leaves a browser on (`oauth_page`), as this
    /// answers it: its headers, its wordmark, and nothing it was sent.
    #[tokio::test]
    async fn the_page_a_return_is_shown_is_pills_own_and_says_back_nothing() {
        for (sent, title, line) in [
            ("code=the-code", "Sign-in received", "You can close this tab and return to Pill."),
            ("error=access_denied&error_description=they-said-no", "Sign-in cancelled", "You can close this tab and return to Pill."),
            ("err%6Fr=%3Cscript%3E&error_description=it-broke", "Sign-in failed", "You can close this tab and try again in Pill."),
        ] {
            let mut world = World::new();
            world.start(order(0));
            let port = world.listening().await;
            let answer = get(port, &format!("/callback?{sent}&state={STATE}")).await;
            let body = shown(&answer, "200 OK", title, &["the-code", "access_denied", "they-said-no", "it-broke", STATE]);
            assert!(body.contains(&format!("{}<h1>{title}</h1><p>{line}</p>", pill_proto::oauth_page::WORDMARK)), "{body}");
            for never in ["src=", "href", "http", "url(", "@import"] {
                assert!(!body.contains(never), "{never}");
            }
            world.caught().await;
        }
        assert!(reply(200, "text/html", "é").contains("content-length: 2\r\n"));
    }
}
