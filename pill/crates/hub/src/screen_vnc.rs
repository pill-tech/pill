//! A cloud sandbox's screen by VNC, carried by the hub: RFB in a WebSocket
//! from the owner's app to `GET /api/integration-sessions/<id>/vnc`, and from
//! there to where its provider has it (`screen-vnc`, Plugin API v1.6), with
//! the provider's key put in by the hub. No key, and no address of the
//! provider's, ever reaches a page.
//!
//! - **Who.** A page can set no header of a WebSocket, and the hub's clients'
//!   address has no session of its own: a device proves itself in the first
//!   frame of its line. So the owner's app asks a ticket over that line
//!   (`integration_session.vnc_ticket`), checked as every read of its is: a
//!   member, the workspace's owner, who sees the screen's thread
//!   ([`crate::sandbox_screens::members_screen`]). It is 256 random bits,
//!   names one session, opens one connection, within [`TICKET_TTL`], and is
//!   sent as a subprotocol (`pill.ticket.<ticket>` beside `pill.vnc.v1`),
//!   never in an address, which a proxy logs. Whose it is is checked again as
//!   it is used.
//! - **From where.** In the clear, only a peer on this machine or the tailnet,
//!   as a file's stream is ([`crate::file_stream::allowed_peer`]); any other
//!   is told there is nothing here. A screen end to end encrypted (`/e2e`, or
//!   through a pill.link relay) opens a stream of its own whose first message
//!   is [`SessionVncHello`]: [`crate::relay::bridge`] hands its line over
//!   ([`Vnc::serve_line`]), as it does the feed's.
//! - **To where.** `wss://` alone, to an address that is public: the name is
//!   resolved once, every address it gives is checked, and only those are
//!   dialled ([`crate::remote_mcp::public_addresses`]), so a plugin's answer
//!   never points the hub inside. Never a redirect followed. `ws://` to this
//!   machine is a test's alone (`Config::sandbox_loopback_endpoints`).
//! - **What.** Each binary message is passed on as it is, both ways, one at a
//!   time: a slow end holds the other back. Neither side's text is. RFB is a
//!   stream of bytes, so an end-to-end stream is given a large message in
//!   parts ([`PART_MOST`]).
//! - **How it ends.** With the session's stop, a screen shown another way
//!   ([`CLOSED_ENDED`]), either side gone, or silent for [`SILENT_MOST`]
//!   though asked whether it is there ([`CLOSED_LOST`]), a device's
//!   access revoked or the hub stopping ([`CLOSED_ACCESS`]).
//!
//! While one is open a person is there: what keeps their turn at the screen
//! ([`crate::integrations::sessions::ViewerSeat`]).

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use hyper::body::Bytes;
use pill_proto::{session_vnc_path, Actor, IntegrationSessionId, IntegrationSessionState, LiveStreamMode, SessionVncHello, SessionVncTicketArgs, SESSION_VNC_PROTOCOL, SESSION_VNC_TICKET_PREFIX, SESSION_VNC_TICKET_READ};
use pill_sync::DirectLine;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{oneshot, watch, OwnedSemaphorePermit, Semaphore};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

use crate::front::Head;
use crate::integrations::sessions::{NoSeat, ViewerSeat};
use crate::sandbox_screens::{members_screen, NotTheirs};
use crate::sandboxes::ScreenVnc;
use crate::way_in::WayIn;

/// Where a screen's VNC is, its session's id and `/vnc` after it.
pub const PATH_PREFIX: &str = "/api/integration-sessions/";
/// How long a ticket waits to be used.
pub const TICKET_TTL: Duration = Duration::from_secs(30);
/// The most tickets held at once, the oldest let go first.
const TICKETS_MOST: usize = 256;
/// The most screens carried at once.
pub const OPEN_MOST: usize = 32;
/// How long each step towards the provider may take.
const DIAL_WITHIN: Duration = Duration::from_secs(10);
/// How often each side is asked whether it is there: a still screen says
/// nothing by itself, and a middlebox lets go of a quiet line.
const PING_EVERY: Duration = Duration::from_secs(25);
/// How long an end may say nothing at all, an answer to those among it, and
/// how long it may take none of what it is sent: it is gone then, though its
/// connection was never closed. As long as the feed gives a screen.
const SILENT_MOST: Duration = Duration::from_secs(75);
/// How long an end is waited for to be told.
const CLOSE_WITHIN: Duration = Duration::from_secs(2);
/// The largest message taken from the provider (a whole raw frame of a 4K
/// screen is 32 MiB), and from a person (their clipboard).
const FROM_SCREEN_MOST: usize = 64 << 20;
pub(crate) const FROM_PERSON_MOST: usize = 4 << 20;
/// The most of a screen's message an end-to-end stream is given at once: it
/// takes no message of any size, and little is held waiting for a slow one.
const PART_MOST: usize = 64 << 10;


/// The WebSocket close codes a screen's VNC ends with: it was stopped or is
/// shown another way now; the provider's end was lost (ask a new ticket and
/// try again); access changed.
pub const CLOSED_ENDED: u16 = 4410;
pub const CLOSED_LOST: u16 = 4502;
/// It never opened: the provider carries as many as the account may have
/// (its HTTP 429). Trying again at once does not help; its pictures go on.
/// Said by a close everywhere, a plain WebSocket's too, as a page is told no
/// status of one that was not opened.
pub const CLOSED_FULL: u16 = 4429;
pub const CLOSED_ACCESS: u16 = 4403;

/// What an end-to-end stream's first message asked, and whom to tell once its
/// ticket let it in.
pub struct LineAsked {
    pub(crate) hello: SessionVncHello,
    pub(crate) let_in: oneshot::Sender<()>,
}

/// The status of a provider that carries no more ([`CLOSED_FULL`]).
const FULL: u16 = 429;

/// Why a provider's end was not opened, for the hub's log, and whether it is
/// that it carries no more.
#[derive(Debug, PartialEq)]
struct NotDialled {
    full: bool,
    why: String,
}

impl From<String> for NotDialled {
    fn from(why: String) -> NotDialled {
        NotDialled { full: false, why }
    }
}

impl From<&str> for NotDialled {
    fn from(why: &str) -> NotDialled {
        why.to_owned().into()
    }
}

/// Why one is not opened: an HTTP status, and a word on it.
type Refused = (u16, &'static str);

fn refuse(status: u16, why: &'static str) -> Refused {
    (status, why)
}

/// A screen's VNC opened, to be carried ([`relay`]).
struct Opened {
    seat: ViewerSeat,
    screen: Upstream,
    cleared: watch::Receiver<u64>,
    _room: OwnedSemaphorePermit,
}

/// What a ticket opens.
struct Grant {
    session: IntegrationSessionId,
    by: Actor,
    made: Instant,
}

/// The tickets, and what carries a screen with one.
pub struct Vnc {
    way: OnceLock<Weak<WayIn>>,
    /// Whether a plugin may name a `ws://` address on this machine: tests
    /// alone.
    loopback: bool,
    tickets: Mutex<HashMap<String, Grant>>,
    /// Counts each [`Vnc::clear`]: every connection open ends with it.
    cleared: watch::Sender<u64>,
    open: Arc<Semaphore>,
}

/// Whether `head` asks for a screen's VNC, or what stands at its address.
pub fn is_path(path: &str) -> bool {
    path.starts_with(PATH_PREFIX)
}

/// The session whose VNC a path names, exactly: nothing before its id or
/// after `/vnc`, a query among it.
fn session_in(path: &str) -> Option<IntegrationSessionId> {
    path.strip_prefix(PATH_PREFIX)?.strip_suffix("/vnc")?.parse().ok()
}

/// The ticket among the subprotocols a handshake offers beside
/// [`SESSION_VNC_PROTOCOL`].
fn ticket_in(head: &Head) -> Option<&str> {
    let offered = || head.headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case("sec-websocket-protocol")).flat_map(|(_, value)| value.split(',')).map(str::trim);
    offered().find(|word| *word == SESSION_VNC_PROTOCOL)?;
    offered().find_map(|word| word.strip_prefix(SESSION_VNC_TICKET_PREFIX)).filter(|ticket| ticket.len() == 64 && ticket.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The first message of an end-to-end stream, where it asks for a screen's
/// VNC.
pub(crate) fn asked_in(first: &[u8]) -> Option<SessionVncHello> {
    serde_json::from_slice(first).ok()
}

impl Vnc {
    pub fn new(loopback: bool) -> Arc<Vnc> {
        Arc::new(Vnc { way: OnceLock::new(), loopback, tickets: Mutex::default(), cleared: watch::channel(0).0, open: Arc::new(Semaphore::new(OPEN_MOST)) })
    }

    pub fn set_way(&self, way: &Arc<WayIn>) {
        let _ = self.way.set(Arc::downgrade(way));
    }

    fn held(&self) -> std::sync::MutexGuard<'_, HashMap<String, Grant>> {
        self.tickets.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every ticket gone and every screen's VNC ended: a device's access was
    /// revoked (a ticket is no device's own), or the hub stops.
    pub fn clear(&self) {
        self.held().clear();
        self.cleared.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// A ticket to a running screen's VNC, for the owner's app
    /// ([`SESSION_VNC_TICKET_READ`]).
    pub async fn ticket(&self, way: &WayIn, actor: &Actor, args: Value) -> Result<Value, String> {
        let asked: SessionVncTicketArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `{SESSION_VNC_TICKET_READ}`: {err}"))?;
        let cleared = *self.cleared.borrow();
        let row = members_screen(way, actor, &asked.session_id).await.map_err(|refused| match refused {
            NotTheirs::Forbidden => "a sandbox's screen is the workspace owner's alone to watch",
            NotTheirs::NotFound => "there is no such session",
        })?;
        if row.state != IntegrationSessionState::Active {
            return Err("that screen is no longer running".into());
        }
        if row.live_stream_mode != Some(LiveStreamMode::Vnc) {
            return Err("that screen is not shown by VNC".into());
        }
        let ticket = crate::file_stream::new_ticket()?;
        let now = Instant::now();
        let mut held = self.held();
        // Access changed while it was looked at: none is made of before.
        if *self.cleared.borrow() != cleared {
            return Err("access changed meanwhile: try again".into());
        }
        held.retain(|_, grant| now.saturating_duration_since(grant.made) < TICKET_TTL);
        while held.len() >= TICKETS_MOST {
            let Some(oldest) = held.iter().min_by_key(|(_, grant)| grant.made).map(|(ticket, _)| ticket.clone()) else { break };
            held.remove(&oldest);
        }
        let protocols = [SESSION_VNC_PROTOCOL.to_owned(), format!("{SESSION_VNC_TICKET_PREFIX}{ticket}")];
        let answer = json!({ "session_id": row.id, "path": session_vnc_path(&row.id), "ticket": ticket, "protocols": protocols, "expires_in_ms": TICKET_TTL.as_millis() as u64 });
        held.insert(ticket, Grant { session: row.id, by: actor.clone(), made: now });
        Ok(answer)
    }

    /// Whose a ticket is, spent by this: none for one unknown, run out, or
    /// of another session (spent all the same).
    fn spend(&self, ticket: &str, session: &IntegrationSessionId) -> Option<Actor> {
        let grant = self.held().remove(ticket)?;
        (grant.session == *session && grant.made.elapsed() < TICKET_TTL).then_some(grant.by)
    }

    /// Answers one connection that asks for a screen's VNC, its head not
    /// read yet. `peer`: whom it is from, as [`crate::file_stream::peer_taken_on`]
    /// says. `knock` is its place among those not known, let go of once its
    /// ticket is spent.
    pub async fn serve<S>(self: Arc<Self>, mut stream: S, peer: Option<IpAddr>, knock: Option<(crate::knocks::Place, crate::knocks::Turn)>)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send,
    {
        let (place, mut turn) = knock.map_or((None, None), |(place, turn)| (Some(place), Some(turn)));
        let head = tokio::select! {
            () = async { match turn.as_mut() { Some(turn) => turn.is_over().await, None => std::future::pending().await } } => return,
            head = tokio::time::timeout(DIAL_WITHIN, crate::front::take_head(&mut stream)) => head,
        };
        let Ok(Some(head)) = head else { return };
        let opened = async {
            // In the clear to nobody but this machine and the tailnet, and
            // nothing said of what is here to anyone else.
            if !peer.is_some_and(crate::file_stream::allowed_peer) {
                return Err(refuse(404, ""));
            }
            let session = session_in(&head.path).ok_or(refuse(404, ""))?;
            let key = head.header("sec-websocket-key").filter(|_| head.method == "GET" && head.is_upgrade() && head.header("sec-websocket-version") == Some("13"));
            let key = key.ok_or(refuse(426, "a screen's VNC is a WebSocket"))?.to_owned();
            // Known by its ticket: never put out for one that is not.
            match self.open(&session, ticket_in(&head).unwrap_or_default(), || place.is_none_or(crate::knocks::Place::let_in)).await {
                Ok(opened) => Ok((key, Ok(opened))),
                Err((FULL, why)) => Ok((key, Err(why))),
                Err(refused) => Err(refused),
            }
        };
        let (key, opened) = match opened.await {
            Ok(opened) => opened,
            Err((status, why)) => return crate::front::respond(&mut stream, status, "text/plain", &[("cache-control", "no-store")], why.as_bytes(), false).await,
        };
        let accepted = format!("HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: {}\r\nsec-websocket-protocol: {SESSION_VNC_PROTOCOL}\r\n\r\n", derive_accept_key(key.as_bytes()));
        if stream.write_all(accepted.as_bytes()).await.is_err() || stream.flush().await.is_err() {
            return;
        }
        let config = WebSocketConfig { max_message_size: Some(FROM_PERSON_MOST), max_frame_size: Some(FROM_PERSON_MOST), ..Default::default() };
        let mut person = WebSocketStream::from_raw_socket(stream, Role::Server, Some(config)).await;
        let opened = match opened {
            Ok(opened) => opened,
            Err(why) => {
                let full = CloseFrame { code: CloseCode::from(CLOSED_FULL), reason: why.into() };
                let _ = tokio::time::timeout(CLOSE_WITHIN, person.close(Some(full))).await;
                return;
            }
        };
        let (to_person, from_person) = person.split();
        relay(to_person, from_person, Some(SILENT_MOST), opened).await;
    }

    /// Carries a screen's VNC on an end-to-end stream's line in memory, as its
    /// first message asked. Refused, the line is closed with 4000 and the
    /// status it would have had on a WebSocket of its own (4403, 4409, 4429).
    pub async fn serve_line(self: Arc<Self>, line: DirectLine, asked: LineAsked, held: Option<Box<dyn pill_sync::Held>>) {
        let LineAsked { hello, let_in } = asked;
        let (say, hear) = line.split();
        let known = || held.is_none_or(|held| held.let_in()) && let_in.send(()).is_ok();
        let opened = match self.open(&hello.session_id, &hello.ticket, known).await {
            Ok(opened) => opened,
            Err((status, why)) => return say.end_with(4000 + status, why),
        };
        let to_person = futures_util::sink::unfold(Some(say), |say, message: Message| async move {
            let Some(mut say) = say else { return Err(pill_sync::LineEnded) };
            match message {
                Message::Binary(bytes) => {
                    let mut left = Bytes::from(bytes);
                    while !left.is_empty() {
                        say.send(left.split_to(left.len().min(PART_MOST))).await?;
                    }
                }
                Message::Close(why) => {
                    let (code, why) = why.map_or((1000, String::new()), |frame| (frame.code.into(), frame.reason.into_owned()));
                    say.end_with(code, &why);
                    return Ok(None);
                }
                // Whether the person is there is their stream's to see.
                _ => {}
            }
            Ok(Some(say))
        });
        let from_person = futures_util::stream::unfold(hear, |mut hear| async move { hear.recv().await.map(|message| (Ok::<_, Infallible>(Message::Binary(message)), hear)) });
        relay(Box::pin(to_person), Box::pin(from_person), None, opened).await;
    }

    /// Opens a running screen's VNC at its provider for whoever holds
    /// `ticket`, which is spent by this. `known` is told once it is a good
    /// one, before anything is asked of anyone, and says whether there is
    /// still room for them.
    async fn open(&self, session: &IntegrationSessionId, ticket: &str, known: impl FnOnce() -> bool) -> Result<Opened, Refused> {
        let mut cleared = self.cleared.subscribe();
        let opening = async {
            let by = self.spend(ticket, session).ok_or(refuse(403, "ask a new ticket for this screen"))?;
            if !known() {
                return Err(refuse(503, "too many screens connecting: try again"));
            }
            let way = self.way.get().and_then(Weak::upgrade).ok_or(refuse(503, "the hub is stopping"))?;
            let room = self.open.clone().try_acquire_owned().map_err(|_| refuse(503, "too many screens are open"))?;
            // As the record has them now, not as the ticket was made.
            members_screen(&way, &by, session).await.map_err(|refused| match refused {
                NotTheirs::Forbidden => refuse(403, "a sandbox's screen is the workspace owner's alone to watch"),
                NotTheirs::NotFound => refuse(404, "there is no such session"),
            })?;
            let sessions = way.sessions().ok_or(refuse(503, "the hub is still starting"))?;
            let (mut seat, row) = sessions.viewer(session).await.map_err(|refused| match refused {
                NoSeat::NotFound => refuse(404, "there is no such session"),
                NoSeat::Ended => refuse(409, "that screen is no longer running"),
                NoSeat::NotVnc => refuse(409, "that screen is not shown by VNC"),
            })?;
            let dialled = async {
                let provider = crate::sandbox_screens::provider_of(&way, &row).await?;
                let at = way.places.sandboxes.screen_vnc(&provider, &row.provider_session_id, self.loopback).await.map_err(|e| e.said())?;
                dial(at, self.loopback).await
            };
            let screen = tokio::select! {
                () = seat.over() => return Err(refuse(409, "that screen is no longer running")),
                dialled = dialled => dialled.map_err(|NotDialled { full, why }| {
                    eprintln!("pill-hub: a screen's VNC was not opened: {}", pill_proto::session_error(&why));
                    if full { refuse(FULL, "the provider carries no more screens now") } else { refuse(502, "the provider did not open the screen's VNC") }
                })?,
            };
            Ok((seat, screen, room))
        };
        let (seat, screen, room) = tokio::select! {
            opened = opening => opened?,
            _ = cleared.changed() => return Err(refuse(403, "access changed: ask a new ticket")),
        };
        Ok(Opened { seat, screen, cleared, _room: room })
    }
}

/// The provider's end of a screen's VNC.
type Upstream = WebSocketStream<Box<dyn Line>>;

/// A connection to a provider: TLS, or plain in a test.
pub trait Line: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Line for T {}

/// Opens the WebSocket a plugin named, with the headers made for it: to a
/// public address alone, resolved once ([`crate::remote_mcp::public_addresses`];
/// `loopback`: this machine too, tests alone). `at` is wiped as this ends;
/// the handshake's own copy of the key is let go of with its request, and no
/// error holds a word of either.
async fn dial(at: ScreenVnc, loopback: bool) -> Result<Upstream, NotDialled> {
    let uri: hyper::Uri = at.url.parse().map_err(|_| "the provider's address of the screen's VNC cannot be read".to_owned())?;
    let secure = uri.scheme_str() == Some("wss");
    let host = uri.host().ok_or("the provider's address of the screen's VNC names no host")?.trim_start_matches('[').trim_end_matches(']').to_owned();
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    let addresses = if loopback && crate::sandboxes::screen_vnc_url_ok(&at.url, false).is_err() {
        let found = tokio::net::lookup_host((host.as_str(), port)).await.map_err(|_| format!("{host} was not found"))?;
        found.filter(|address| address.ip().to_canonical().is_loopback()).collect()
    } else {
        crate::remote_mcp::public_addresses(&crate::remote_mcp::SystemResolver, &host, port).await?
    };
    let mut tcp = None;
    for address in addresses.iter().take(4) {
        if let Ok(Ok(stream)) = tokio::time::timeout(DIAL_WITHIN / 2, tokio::net::TcpStream::connect(address)).await {
            tcp = Some(stream);
            break;
        }
    }
    let tcp = tcp.ok_or_else(|| format!("{host} could not be reached"))?;
    let _ = tcp.set_nodelay(true);
    crate::clients::keep_alive(&tcp);
    let stream: Box<dyn Line> = if secure {
        let name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.clone()).map_err(|_| format!("{host} is not a name TLS can check"))?;
        let tls = tokio::time::timeout(DIAL_WITHIN, crate::sandbox_links::tls()?.connect(name, tcp)).await.map_err(|_| format!("TLS to {host} was too slow"))?.map_err(|_| format!("TLS to {host} failed"))?;
        Box::new(tls)
    } else {
        Box::new(tcp)
    };
    let mut request = at.url.as_str().into_client_request().map_err(|_| "the provider's address of the screen's VNC cannot be read".to_owned())?;
    let carried = |value: &str| {
        let mut value = hyper::header::HeaderValue::from_str(value).map_err(|_| "a header of the screen's VNC is none a request can carry".to_owned())?;
        value.set_sensitive(true);
        Ok::<_, String>(value)
    };
    for (name, value) in &at.headers {
        let name = hyper::header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| "a header of the screen's VNC is none a request can carry".to_owned())?;
        request.headers_mut().insert(name, carried(value)?);
    }
    if !at.subprotocols.is_empty() {
        request.headers_mut().insert("sec-websocket-protocol", carried(&at.subprotocols.join(", "))?);
    }
    drop(at);
    let config = WebSocketConfig { max_message_size: Some(FROM_SCREEN_MOST), max_frame_size: Some(FROM_SCREEN_MOST), ..Default::default() };
    let opened = tokio::time::timeout(DIAL_WITHIN, tokio_tungstenite::client_async_with_config(request, stream, Some(config))).await;
    match opened.map_err(|_| format!("{host} did not open the screen's VNC in time"))? {
        Ok((socket, _)) => Ok(socket),
        // Its status alone: never a body or a header, which may say back
        // what it was sent.
        Err(tokio_tungstenite::tungstenite::Error::Http(answer)) => {
            let status = answer.status().as_u16();
            Err(NotDialled { full: status == FULL, why: format!("{host} refused the screen's VNC (HTTP {status})") })
        }
        Err(_) => Err(format!("{host} did not open the screen's VNC").into()),
    }
}

/// Passes each binary message on, both ways, until either side ends, the
/// session does or access changes; then both are told. `silent`: how long the
/// person's end may say nothing; none for a stream that sees to that itself.
async fn relay<T, F, E>(mut to_person: T, mut from_person: F, silent: Option<Duration>, opened: Opened)
where
    T: futures_util::Sink<Message> + Unpin,
    F: futures_util::Stream<Item = Result<Message, E>> + Unpin,
{
    let Opened { mut seat, screen, mut cleared, _room } = opened;
    let (mut to_screen, mut from_screen) = screen.split();
    let (code, why) = tokio::select! {
        biased;
        () = seat.over() => (CLOSED_ENDED, "the screen was stopped"),
        _ = cleared.changed() => (CLOSED_ACCESS, "access changed"),
        // Which end broke does not matter to one that is gone.
        () = pass(&mut from_person, &mut to_screen, silent) => (CLOSED_LOST, "the screen's VNC was lost"),
        () = pass(&mut from_screen, &mut to_person, Some(SILENT_MOST)) => (CLOSED_LOST, "the screen's VNC was lost"),
    };
    let said = Message::Close(Some(CloseFrame { code: CloseCode::from(code), reason: why.into() }));
    let _ = tokio::time::timeout(CLOSE_WITHIN, async { tokio::join!(to_person.send(said), to_screen.send(Message::Close(None))) }).await;
}

/// One way of [`relay`]: ended as `from` closes or says nothing for `silent`,
/// or as `to` takes nothing for [`SILENT_MOST`]. `to` is asked whether it is
/// there every [`PING_EVERY`], whatever else it is sent: its answer is heard
/// by the way that reads it.
async fn pass<F, T, E>(from: &mut F, to: &mut T, silent: Option<Duration>)
where
    F: futures_util::Stream<Item = Result<Message, E>> + Unpin,
    T: futures_util::Sink<Message> + Unpin,
{
    let mut ask = tokio::time::Instant::now() + PING_EVERY;
    let mut heard = tokio::time::Instant::now();
    loop {
        let gone = silent.map(|silent| heard + silent);
        // What came in while `to` was slow is read before it counts as
        // silent: a wait that is over is looked at last.
        let message = tokio::select! {
            biased;
            got = from.next() => {
                heard = tokio::time::Instant::now();
                match got {
                    Some(Ok(Message::Binary(bytes))) => Some(Message::Binary(bytes)),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                    // A ping is answered by the socket itself; RFB is never
                    // text.
                    Some(Ok(_)) => None,
                }
            }
            () = tokio::time::sleep_until(gone.unwrap_or(ask)), if gone.is_some() => return,
            () = tokio::time::sleep_until(ask) => None,
        };
        for message in message.into_iter().chain((tokio::time::Instant::now() >= ask).then(|| Message::Ping(Vec::new()))) {
            if matches!(message, Message::Ping(_)) {
                ask = tokio::time::Instant::now() + PING_EVERY;
            }
            if !matches!(tokio::time::timeout(SILENT_MOST, to.send(message)).await, Ok(Ok(()))) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "ise_01JD0000000000000000000001";

    fn head(path: &str, protocols: &[&str]) -> Head {
        Head { method: "GET".into(), path: path.into(), version: "HTTP/1.1".into(), headers: protocols.iter().map(|p| ("Sec-WebSocket-Protocol".to_owned(), (*p).to_owned())).collect() }
    }

    #[test]
    fn a_path_names_one_session_and_nothing_more() {
        let id: IntegrationSessionId = ID.parse().unwrap();
        assert_eq!(session_in(&session_vnc_path(&id)), Some(id));
        for not in [format!("{PATH_PREFIX}{ID}"), format!("{PATH_PREFIX}{ID}/vnc/"), format!("{PATH_PREFIX}{ID}/vnc?ticket=x"), format!("{PATH_PREFIX}../{ID}/vnc"), format!("{PATH_PREFIX}thr_01JD0000000000000000000001/vnc"), format!("/x{PATH_PREFIX}{ID}/vnc")] {
            assert_eq!(session_in(&not), None, "{not}");
        }
    }

    #[test]
    fn a_ticket_is_read_from_the_subprotocols_beside_its_own_alone() {
        let ticket = "ab".repeat(32);
        let given = format!("{SESSION_VNC_TICKET_PREFIX}{ticket}");
        assert_eq!(ticket_in(&head("/", &[&format!("{SESSION_VNC_PROTOCOL}, {given}")])), Some(ticket.as_str()));
        assert_eq!(ticket_in(&head("/", &[SESSION_VNC_PROTOCOL, &given])), Some(ticket.as_str()), "said over two headers");
        for not in [given.clone(), SESSION_VNC_PROTOCOL.to_owned(), format!("{SESSION_VNC_PROTOCOL}, {SESSION_VNC_TICKET_PREFIX}short"), format!("binary, {given}")] {
            assert_eq!(ticket_in(&head("/", &[&not])), None, "{not}");
        }
        assert_eq!(ticket_in(&head(&format!("/?ticket={ticket}"), &[])), None, "never from an address");
    }

    /// The first message of an end-to-end stream is a feed's hello or this,
    /// never both.
    #[test]
    fn an_end_to_end_stream_asks_for_it_in_its_first_message() {
        let ticket = "cd".repeat(32);
        let asked = asked_in(json!({ "t": "session_vnc", "session_id": ID, "ticket": ticket }).to_string().as_bytes()).expect("asked");
        assert_eq!((asked.session_id.as_str(), &asked.ticket), (ID, &ticket));
        for not in [json!({ "t": "hello", "token": "x" }), json!({ "t": "session_vnc", "session_id": ID }), json!({ "t": "session_vnc", "session_id": "x", "ticket": ticket })] {
            assert!(asked_in(not.to_string().as_bytes()).is_none(), "{not}");
        }
    }

    /// A ticket opens one connection of its own session's, soon.
    #[test]
    fn a_ticket_is_spent_by_its_first_use_whatever_it_is_used_for() {
        let vnc = Vnc::new(false);
        let (mine, other): (IntegrationSessionId, IntegrationSessionId) = (ID.parse().unwrap(), "ise_01JD0000000000000000000002".parse().unwrap());
        let keep = |ticket: &str, made: Instant| vnc.held().insert(ticket.into(), Grant { session: mine.clone(), by: Actor::Hub, made });
        keep("a", Instant::now());
        assert_eq!((vnc.spend("a", &mine), vnc.spend("a", &mine)), (Some(Actor::Hub), None));
        keep("b", Instant::now());
        assert_eq!((vnc.spend("b", &other), vnc.spend("b", &mine)), (None, None), "of another session: spent");
        if let Some(before) = Instant::now().checked_sub(TICKET_TTL) {
            keep("c", before);
            assert_eq!(vnc.spend("c", &mine), None, "run out");
        }
        keep("d", Instant::now());
        vnc.clear();
        assert_eq!(vnc.spend("d", &mine), None, "gone as access changes");
    }

    /// What an end-to-end stream holds until it is known (`/e2e`'s slot among
    /// it) is let go of as its ticket is taken, before its bridge is told; one
    /// put out by then is told no, and one with no good ticket never lets go
    /// of it as a known one does.
    #[tokio::test]
    async fn a_ticket_lets_go_of_what_an_end_to_end_stream_holds() {
        struct Holds(bool, Arc<Mutex<Vec<&'static str>>>);
        impl pill_sync::Held for Holds {
            fn let_in(self: Box<Self>) -> bool {
                self.1.lock().unwrap().push("let in");
                self.0
            }
        }
        impl Drop for Holds {
            fn drop(&mut self) {
                self.1.lock().unwrap().push("gone");
            }
        }
        let vnc = Vnc::new(false);
        let session: IntegrationSessionId = ID.parse().unwrap();
        // No hub is behind it, so one let in is closed right after, as 4503.
        for (good, still_in, code) in [(true, true, 4503), (true, false, 4503), (false, true, CLOSED_ACCESS)] {
            let ticket = "ef".repeat(32);
            if good {
                vnc.held().insert(ticket.clone(), Grant { session: session.clone(), by: Actor::Hub, made: Instant::now() });
            }
            let hello = asked_in(json!({ "t": "session_vnc", "session_id": ID, "ticket": ticket }).to_string().as_bytes()).unwrap();
            let (line, _to_hub, mut from_hub) = DirectLine::new(1 << 10);
            let (let_in, told) = oneshot::channel();
            let did = Arc::new(Mutex::new(Vec::new()));
            vnc.clone().serve_line(line, LineAsked { hello, let_in }, Some(Box::new(Holds(still_in, did.clone())))).await;
            assert_eq!(*did.lock().unwrap(), if good { vec!["let in", "gone"] } else { vec!["gone"] });
            assert_eq!(told.await.is_ok(), good && still_in, "its bridge, good ticket: {good}, still in: {still_in}");
            assert!(matches!(from_hub.recv().await, Some(pill_sync::DirectMessage::Close(why, _)) if why == code), "{code}");
        }
    }

    /// Never read nor written: what a gone end's connection looks like.
    fn quiet() -> impl futures_util::Stream<Item = Result<Message, String>> + Unpin {
        futures_util::stream::pending()
    }

    fn sent() -> (impl futures_util::Sink<Message, Error = String> + Unpin, tokio::sync::mpsc::UnboundedReceiver<Message>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        (Box::pin(futures_util::sink::unfold(tx, |tx, message| async move { tx.send(message).map_err(|_| "gone".to_owned()).map(|()| tx) })), rx)
    }

    /// An end that says nothing is gone after [`SILENT_MOST`], one that only
    /// answers what it is asked is there, and one that takes nothing is gone:
    /// none holds a person's place at a screen. A stream that sees to itself
    /// is left to.
    #[tokio::test(start_paused = true)]
    async fn an_end_that_is_gone_is_let_go_of_and_one_that_answers_is_not() {
        let began = tokio::time::Instant::now();
        let (mut to, mut asked) = sent();
        pass(&mut quiet(), &mut to, Some(SILENT_MOST)).await;
        assert_eq!(began.elapsed(), SILENT_MOST);
        let pings = std::iter::from_fn(|| asked.try_recv().ok()).filter(|message| matches!(message, Message::Ping(_))).count();
        assert!((2..=3).contains(&pings), "the other end is asked meanwhile: {pings}");

        // Answers alone, for ten minutes: there. And asked all the while,
        // though it is sent a frame every second.
        let every = |secs: u64, what: Message| futures_util::stream::unfold(what, move |what| async move {
            tokio::time::sleep(Duration::from_secs(secs)).await;
            Some((Ok::<_, String>(what.clone()), what))
        });
        let (mut to, _kept) = sent();
        let answers = tokio::time::timeout(Duration::from_secs(600), pass(&mut Box::pin(every(25, Message::Pong(Vec::new()))), &mut to, Some(SILENT_MOST))).await;
        assert!(answers.is_err(), "still carried");
        let (mut to, mut asked) = sent();
        let _ = tokio::time::timeout(Duration::from_secs(100), pass(&mut Box::pin(every(1, Message::Binary(vec![1]))), &mut to, Some(SILENT_MOST))).await;
        let pings = std::iter::from_fn(|| asked.try_recv().ok()).filter(|message| matches!(message, Message::Ping(_))).count();
        assert!((3..=4).contains(&pings), "{pings}");

        // One that takes nothing it is sent.
        let began = tokio::time::Instant::now();
        let mut stuck = Box::pin(futures_util::sink::unfold((), |(), _: Message| std::future::pending::<Result<(), String>>()));
        pass(&mut Box::pin(every(1, Message::Binary(vec![1]))), &mut stuck, Some(SILENT_MOST)).await;
        assert_eq!(began.elapsed(), Duration::from_secs(1) + SILENT_MOST);

        let (mut to, _kept) = sent();
        assert!(tokio::time::timeout(Duration::from_secs(600), pass(&mut quiet(), &mut to, None)).await.is_err(), "its own to see to");
    }
}
