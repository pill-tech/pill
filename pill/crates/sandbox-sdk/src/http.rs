//! A provider's REST API, called one request at a time: rustls with `ring`
//! (never the system's OpenSSL) over hyper, on a single-threaded runtime.
//!
//! A command run by itself asks one thing after another. A daemon's requests
//! share one client ([`Api::for_daemon`]), each with its own [`Ticket`]: one
//! pool of connections, kept open from one request to the next.

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Bytes, Frame, SizeHint};
use hyper::{Request, Uri};
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioTimer};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::future::Future;
use std::io::{self, Read};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use crate::fail::{codes, Fail};
use crate::ticket::Ticket;

pub use hyper::Method;

/// The most of an answer read: a synced work tree arrives in one.
pub const ANSWER_MOST: usize = 96 * 1024 * 1024;

/// How long a connection nothing is asked on is kept: less than the minute
/// a gateway commonly keeps one, so a request is seldom sent on one the
/// other side is just closing.
const IDLE_MOST: Duration = Duration::from_secs(50);
/// The most a daemon's first look at its key may take: it is to say it is
/// ready within 5 seconds, whatever the network does.
const KEY_LOOK: Duration = Duration::from_secs(2);

/// How much of a file [`Api::put_file`] reads at a time.
const FILE_PIECE: usize = 256 * 1024;
/// How long it has to reach the address it sends the file to.
const FILE_CONNECT: Duration = Duration::from_secs(10);
/// The shortest part of that address that is hidden by itself.
const ADDRESS_KEY_LEAST: usize = 10;
/// How often it looks whether to go on, and whether the file still moves.
const FILE_LOOK: Duration = Duration::from_millis(200);

/// Who a client calls, as its errors say it, and how its refusals map to
/// the spec's codes (`From<ApiError> for Fail`).
#[derive(Debug, PartialEq, Eq)]
pub struct Provider {
    /// Its name in every message: "boat.dev answered 409 (...)".
    pub name: &'static str,
    /// Its own codes passed on as they are, never read as a bad key (a 403
    /// that means something else, as boat.dev's `inbound_closed`).
    pub passed_on: &'static [&'static str],
    /// 402 is `payment_required` and 429 `rate_limited` (Protocol v1.2),
    /// not the provider's own code. Off for boat.dev, which said its own.
    pub v12_codes: bool,
}

/// What a request did not get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// It answered with a status that is not a success. `body` is its
    /// whole JSON answer (`null` if not JSON): a command that timed out
    /// carries the output it had in it.
    Status { provider: &'static Provider, status: u16, code: String, message: String, body: Value },
    /// It could not be asked, or did not answer in time, or not in JSON.
    Network { provider: &'static Provider, why: String },
    /// A request this client never sends, refused before anything went out
    /// (a path that does not start with `/`): a plugin's own mistake, never
    /// worth asking again.
    Refused { provider: &'static Provider, why: String },
    /// Its request was cancelled ([`Ticket::cancel`]): not asked, or no
    /// longer waited for. Never worth asking again.
    Cancelled { provider: &'static Provider },
}

impl ApiError {
    pub fn provider(&self) -> &'static Provider {
        match self {
            ApiError::Status { provider, .. } | ApiError::Network { provider, .. } | ApiError::Refused { provider, .. } | ApiError::Cancelled { provider } => provider,
        }
    }

    pub fn status(&self) -> Option<u16> {
        match self {
            ApiError::Status { status, .. } => Some(*status),
            ApiError::Network { .. } | ApiError::Refused { .. } | ApiError::Cancelled { .. } => None,
        }
    }

    /// The answer's JSON body, for a status error.
    pub fn body(&self) -> Option<&Value> {
        match self {
            ApiError::Status { body, .. } => Some(body),
            ApiError::Network { .. } | ApiError::Refused { .. } | ApiError::Cancelled { .. } => None,
        }
    }

    pub fn code(&self) -> &str {
        match self {
            ApiError::Status { code, .. } => code,
            ApiError::Network { .. } => "network",
            ApiError::Refused { .. } => "refused",
            ApiError::Cancelled { .. } => codes::CANCELLED,
        }
    }

    pub fn is_network(&self) -> bool {
        matches!(self, ApiError::Network { .. })
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self, ApiError::Cancelled { .. })
    }

    /// A request that may be asked again safely if it is idempotent: no
    /// answer, or a gateway's (502, 503, 504).
    pub fn is_transient(&self) -> bool {
        self.is_network() || matches!(self.status(), Some(502..=504))
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Status { provider, status, code, message, .. } if message.is_empty() => write!(f, "{} answered {status} ({code})", provider.name),
            ApiError::Status { provider, status, code, message, .. } => write!(f, "{} answered {status} ({code}): {message}", provider.name),
            ApiError::Network { provider, why } => write!(f, "{} could not be reached: {why}", provider.name),
            ApiError::Refused { provider, why } => write!(f, "{} was not asked: {why}", provider.name),
            ApiError::Cancelled { .. } => f.write_str("cancelled"),
        }
    }
}

/// How a request proves who asks.
#[derive(Clone, PartialEq, Eq)]
pub enum Auth {
    /// `Authorization: Bearer <token>`.
    Bearer(String),
    /// One header of the provider's own (`X-API-Key: <key>`).
    Header(String, String),
    /// Nothing: the request carries it some other way.
    None,
}

impl Auth {
    /// The secret it sends, if any.
    pub fn secret(&self) -> Option<&str> {
        match self {
            Auth::Bearer(token) => Some(token.as_str()),
            Auth::Header(_, value) => Some(value.as_str()),
            Auth::None => None,
        }
    }
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Auth::Bearer(_) => f.write_str("Bearer([redacted])"),
            Auth::Header(name, _) => write!(f, "Header({name}, [redacted])"),
            Auth::None => f.write_str("None"),
        }
    }
}

type Connector = hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>;

/// TLS: rustls with `ring`, never the system's OpenSSL, TLS 1.2 and 1.3
/// only. The system's certificates, else (a minimal container with none)
/// the built-in Mozilla roots.
pub fn tls() -> Result<rustls::ClientConfig, String> {
    let mut roots = rustls::RootCertStore::empty();
    let (added, _ignored) = roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    if added == 0 {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|err| format!("TLS cannot start: {err}"))?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

/// One client, with its key and its address. A clone shares its connections.
#[derive(Clone)]
pub struct Api {
    provider: &'static Provider,
    base: String,
    auth: Auth,
    /// Secrets besides `auth`'s that its errors never show, hidden before
    /// an error is cut ([`Api::with_extra_secrets`]).
    extra_secrets: Vec<String>,
    user_agent: String,
    runtime: Arc<tokio::runtime::Runtime>,
    client: Client<Connector, Full<Bytes>>,
    /// Whose request it asks for ([`Api::with_ticket`]).
    ticket: Ticket,
    /// Set by [`Api::for_daemon`].
    minded: Option<Arc<Minded>>,
}

/// The thread that minds a daemon's connections, ended as this is dropped.
struct Minded(Ticket);

impl Drop for Minded {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Api {
    /// A client of `provider` at `base` (`https://api.example/v1`), asking
    /// as `user_agent`. Plain `http://` is refused unless it is a loopback
    /// address (a test's stand-in): the key would cross the network in
    /// the clear ([`check_base`]).
    pub fn new(provider: &'static Provider, base: &str, auth: Auth, user_agent: &str) -> Result<Api, String> {
        check_base(base)?;
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|err| format!("could not start: {err}"))?;
        let connector = hyper_rustls::HttpsConnectorBuilder::new().with_tls_config(tls()?).https_or_http().enable_http1().build();
        let client = {
            let _inside = runtime.enter();
            Client::builder(TokioExecutor::new()).pool_timer(TokioTimer::new()).pool_idle_timeout(IDLE_MOST).build(connector)
        };
        Ok(Api { provider, base: base.trim_end_matches('/').to_owned(), auth, extra_secrets: Vec::new(), user_agent: user_agent.to_owned(), runtime: Arc::new(runtime), client, ticket: Ticket::default(), minded: None })
    }

    /// This client as a daemon keeps it, for many requests at once
    /// ([`Api::with_ticket`]), checked first: a key no header can carry, or
    /// one the API answers `401` to at `path` (a cheap read), is
    /// `unauthorized`. Any other answer, or none in [`KEY_LOOK`], says nothing
    /// against the key. The look's connection is there for the first request.
    ///
    /// Its connections have a thread of their own: one the other side closes
    /// between two requests is dropped as it closes, never asked on after.
    pub fn for_daemon(mut self, path: &str) -> Result<Api, Fail> {
        if self.auth.secret().is_some_and(|key| !key.bytes().all(|b| b.is_ascii_graphic())) {
            return Err(Fail::new(1, codes::UNAUTHORIZED, format!("{}'s key holds a space, a line break or a character no key has", self.provider.name)));
        }
        let minded = Minded(Ticket::default());
        let (runtime, ended) = (self.runtime.clone(), minded.0.clone());
        let minds = move || runtime.block_on(std::future::poll_fn(|cx| if ended.cancelled_or_wakes(cx.waker()) { Poll::Ready(()) } else { Poll::Pending }));
        std::thread::Builder::new().name("api".into()).spawn(minds).map_err(|err| Fail::new(1, codes::INTERNAL, format!("could not start: {err}")))?;
        self.minded = Some(Arc::new(minded));
        match self.call(Method::GET, path, None, &[], KEY_LOOK) {
            Err(err) if err.status() == Some(401) => Err(err.into()),
            _ => Ok(self),
        }
    }

    /// This client, asking for the request `ticket` is of: a call ends as it
    /// is cancelled ([`ApiError::Cancelled`]), and in time for its answer.
    pub fn with_ticket(&self, ticket: Ticket) -> Api {
        Api { ticket, ..self.clone() }
    }

    /// This client for what must be answered whatever becomes of its request:
    /// making a sandbox, whose id only its answer says, or deleting one.
    pub fn detached(&self) -> Api {
        self.with_ticket(Ticket::default())
    }

    pub fn ticket(&self) -> &Ticket {
        &self.ticket
    }

    /// Whether its request goes on: an error once it is cancelled.
    pub fn go_on(&self) -> Result<(), ApiError> {
        if self.ticket.is_cancelled() {
            return Err(ApiError::Cancelled { provider: self.provider });
        }
        Ok(())
    }

    /// Waits `most` before asking again, or until its request is cancelled:
    /// the next [`Api::call`] says so.
    pub fn pause(&self, most: Duration) {
        self.ticket.sleep(most);
    }

    /// The same client, hiding `secrets` too in every error it gives, before
    /// the error is cut: a second credential a plugin sends in a request's
    /// own headers (a token's secret beside its id), or one it was handed
    /// by the API. Hiding is by value, so a cut never leaves part of one.
    pub fn with_extra_secrets<I, S>(mut self, secrets: I) -> Api
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.extra_secrets.extend(secrets.into_iter().map(Into::into).filter(|s: &String| !s.is_empty()));
        self
    }

    pub fn provider(&self) -> &'static Provider {
        self.provider
    }

    fn network(&self, why: String) -> ApiError {
        ApiError::Network { provider: self.provider, why }
    }

    /// One request: its JSON answer (`null` for an empty one), or why not.
    /// `path` starts with `/`: anything else is refused before it is sent,
    /// as `@host/x` after the base would name another host than the one
    /// [`check_base`] let through.
    pub fn call(&self, method: Method, path: &str, body: Option<&Value>, headers: &[(&str, &str)], within: Duration) -> Result<Value, ApiError> {
        let (status, _, body) = self.ask(method, path, body, headers, "application/json", within)?;
        self.read(status, &body)
    }

    /// One request whose answer may come as server-sent events, read to its
    /// end: the events in their order, or the whole JSON answer from a
    /// server that does not stream it. A refusal is as [`Api::call`]'s.
    pub fn call_events(&self, method: Method, path: &str, body: Option<&Value>, headers: &[(&str, &str)], within: Duration) -> Result<Answered, ApiError> {
        let (status, kind, body) = self.ask(method, path, body, headers, "text/event-stream, application/json", within)?;
        let streams = kind.split(';').next().is_some_and(|k| k.trim().eq_ignore_ascii_case("text/event-stream"));
        if (200..300).contains(&status) && streams {
            return Ok(Answered::Events(events(&String::from_utf8_lossy(&body))));
        }
        self.read(status, &body).map(Answered::Whole)
    }

    /// The secrets it sends and those it was told to hide.
    fn secrets(&self) -> Vec<&str> {
        self.auth.secret().into_iter().chain(self.extra_secrets.iter().map(String::as_str)).collect()
    }

    /// `text` with every secret of this client's hidden. What a plugin cuts
    /// of an answer it hides first: [`crate::finish`] looks for a whole
    /// secret, and would not know the part of one a cut left.
    pub fn redact(&self, text: &str) -> String {
        crate::redact_secrets(text, &self.secrets())
    }

    /// `text` as a note says it: on one line, no secret or address's key in
    /// it, and then cut to `most` characters.
    pub fn brief(&self, text: &str, most: usize) -> String {
        let hidden = crate::redact_url_tokens(&self.redact(text));
        hidden.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
    }

    /// Says `what` on stderr as a warning, [`Api::brief`] and in one line of
    /// its own: a daemon's requests share one stderr, so it names what it is
    /// about. A stderr nobody reads any more is no reason to fail.
    pub fn warn(&self, what: &str) {
        use std::io::Write;
        let _ = std::io::stderr().write_all(format!("warning: {}\n", self.brief(what, 1000)).as_bytes());
    }

    /// An answer's JSON, or its error with every secret hidden.
    fn read(&self, status: u16, body: &[u8]) -> Result<Value, ApiError> {
        answer_hiding(self.provider, status, body, &self.secrets())
    }

    /// Sends one request: its status, content type and whole body.
    fn ask(&self, method: Method, path: &str, body: Option<&Value>, headers: &[(&str, &str)], accept: &str, within: Duration) -> Result<(u16, String, Bytes), ApiError> {
        if !path.starts_with('/') {
            return Err(ApiError::Refused { provider: self.provider, why: format!("a request's path starts with `/`, not `{}`", crate::redact_url_tokens(&path.chars().take(40).collect::<String>())) });
        }
        self.go_on()?;
        let within = self.ticket.answer_left().map_or(within, |left| within.min(left));
        if within.is_zero() {
            return Err(self.network("no time was left to ask".into()));
        }
        let uri: Uri = format!("{}{}", self.base, path).parse().map_err(|err| self.network(format!("not an address: {err}")))?;
        // A bodyless POST, PUT or PATCH says its length is 0: hyper sends no
        // `Content-Length` for an empty body, and some APIs (Morph's
        // `/pause`) refuse one without it (411 Length Required).
        let says_empty = body.is_none() && matches!(method, Method::POST | Method::PUT | Method::PATCH) && !headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("content-length"));
        let mut req = Request::builder().method(method).uri(uri);
        match &self.auth {
            Auth::Bearer(token) => req = req.header("Authorization", format!("Bearer {token}")),
            Auth::Header(name, value) => req = req.header(name.as_str(), value.as_str()),
            Auth::None => {}
        }
        req = req.header("Accept", accept).header("User-Agent", self.user_agent.as_str());
        if body.is_some() {
            req = req.header("Content-Type", "application/json");
        }
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        if says_empty {
            req = req.header("Content-Length", "0");
        }
        let bytes = body.map(|b| Bytes::from(b.to_string())).unwrap_or_default();
        let req = req.body(Full::new(bytes)).map_err(|err| self.network(format!("the request could not be made: {err}")))?;
        let client = &self.client;
        let provider = self.provider;
        let asked = async move {
            let res = client.request(req).await.map_err(|err| ApiError::Network { provider, why: describe_error(&err) })?;
            let status = res.status().as_u16();
            let kind = res.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
            let body = Limited::new(res.into_body(), ANSWER_MOST)
                .collect()
                .await
                .map_err(|err| ApiError::Network { provider, why: format!("the answer could not be read: {err}") })?
                .to_bytes();
            Ok::<_, ApiError>((status, kind, body))
        };
        self.runtime.block_on(async {
            let mut asked = std::pin::pin!(tokio::time::timeout(within, asked));
            std::future::poll_fn(|cx| {
                if self.ticket.cancelled_or_wakes(cx.waker()) {
                    return Poll::Ready(Err(ApiError::Cancelled { provider }));
                }
                asked.as_mut().poll(cx).map(|came| came.unwrap_or_else(|_| Err(self.network(format!("no answer within {} s", within.as_secs())))))
            })
            .await
        })
    }
}

/// A file on its way ([`Api::put_file`]).
pub struct FileSent<'a> {
    /// Opened to read, at its start.
    pub file: File,
    /// Its size: a file that turns out shorter is not sent whole, and fails.
    pub bytes: u64,
    /// The longest nothing of it may move, its answer once it is all sent
    /// included, before its address is said not to answer.
    pub stall: Duration,
    /// Looked at as it is sent: once false, it is let go of.
    pub go_on: &'a dyn Fn() -> bool,
}

/// A file's bytes as a request's body.
struct FileBody {
    file: File,
    left: u64,
    moved: Arc<Mutex<Moved>>,
}

/// What of a file was sent, and when last.
struct Moved {
    hash: Sha256,
    bytes: u64,
    at: Instant,
}

impl Body for FileBody {
    type Data = Bytes;
    type Error = io::Error;

    /// Read as it is asked for, on the thread that waits for the answer and
    /// does nothing else meanwhile.
    fn poll_frame(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        if self.left == 0 {
            return Poll::Ready(None);
        }
        let mut piece = vec![0; FILE_PIECE.min(usize::try_from(self.left).unwrap_or(FILE_PIECE))];
        let read = loop {
            match self.file.read(&mut piece) {
                Ok(0) => break Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the file is shorter than it was")),
                Ok(n) => break Ok(n),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => break Err(err),
            }
        };
        Poll::Ready(Some(read.map(|n| {
            piece.truncate(n);
            self.left -= n as u64;
            let mut moved = self.moved.lock().unwrap_or_else(PoisonError::into_inner);
            moved.hash.update(&piece);
            moved.bytes += n as u64;
            moved.at = Instant::now();
            Frame::data(Bytes::from(piece))
        })))
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left)
    }
}

impl Api {
    /// Sends a file to `url`, an address the API gave for it alone: a `PUT`
    /// with no key of this client's, the file read as it goes. Answers the
    /// SHA-256 of what was sent, in lowercase hex: a success said before all
    /// of it was is none. The address is a secret,
    /// hidden in every error. Never followed elsewhere (a redirect is a
    /// refusal), and `https://`, but for a loopback address given by an API
    /// that is at one itself ([`check_base`]): no other may have a file put to
    /// a service of this machine in the clear.
    ///
    /// On a runtime and a connection of its own: a slow disk here holds up
    /// none of a daemon's other requests.
    pub fn put_file(&self, url: &str, sent: FileSent<'_>, within: Duration) -> Result<String, ApiError> {
        let provider = self.provider;
        let refused = |why: String| ApiError::Refused { provider, why };
        self.go_on()?;
        check_base(url).map_err(|_| refused("the address given for the file is not an https:// one".into()))?;
        let uri: Uri = url.parse().map_err(|_| refused("the address given for the file cannot be read".into()))?;
        let clear = |uri: &Uri| uri.scheme_str() == Some("http");
        if clear(&uri) && !self.base.parse::<Uri>().is_ok_and(|base| clear(&base)) {
            return Err(refused("the address given for the file is not an https:// one".into()));
        }
        let within = self.ticket.answer_left().map_or(within, |left| within.min(left));
        if within.is_zero() {
            return Err(self.network("no time was left to ask".into()));
        }
        let moved = Arc::new(Mutex::new(Moved { hash: Sha256::new(), bytes: 0, at: Instant::now() }));
        let path = uri.path_and_query().map(|p| p.as_str().to_owned()).unwrap_or_default();
        let req = Request::builder()
            .method(Method::PUT)
            .uri(uri)
            .header("Accept", "application/json")
            .header("User-Agent", self.user_agent.as_str())
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", sent.bytes)
            .body(FileBody { file: sent.file, left: sent.bytes, moved: moved.clone() })
            .map_err(|_| refused("the request for the file could not be made".into()))?;
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|err| refused(format!("could not start: {err}")))?;
        let mut tcp = hyper_util::client::legacy::connect::HttpConnector::new();
        tcp.enforce_http(false);
        tcp.set_connect_timeout(Some(FILE_CONNECT));
        let connector: Connector = hyper_rustls::HttpsConnectorBuilder::new().with_tls_config(tls().map_err(refused)?).https_or_http().enable_http1().wrap_connector(tcp);
        let mut secrets = self.secrets();
        secrets.extend([url, path.as_str()]);
        // Whichever part of it is its key, should it be said alone: any long
        // enough to be one, as a short one is a word errors may say.
        secrets.extend(path.split(['/', '?', '&', '=']).filter(|part| part.len() >= ADDRESS_KEY_LEAST));
        let network = |why: String| ApiError::Network { provider, why: crate::redact_secrets(&why, &secrets) };
        let (status, body) = runtime.block_on(async {
            let client: Client<Connector, FileBody> = Client::builder(TokioExecutor::new()).pool_max_idle_per_host(0).build(connector);
            let asked = async {
                let res = client.request(req).await.map_err(|err| network(describe_error(&err)))?;
                let status = res.status().as_u16();
                let body = Limited::new(res.into_body(), 1024 * 1024).collect().await.map_err(|err| network(format!("the answer could not be read: {err}")))?;
                Ok::<_, ApiError>((status, body.to_bytes()))
            };
            let mut asked = std::pin::pin!(tokio::time::timeout(within, asked));
            let mut look = std::pin::pin!(tokio::time::sleep(FILE_LOOK));
            std::future::poll_fn(|cx| {
                if self.ticket.cancelled_or_wakes(cx.waker()) {
                    return Poll::Ready(Err(ApiError::Cancelled { provider }));
                }
                if let Poll::Ready(came) = asked.as_mut().poll(cx) {
                    return Poll::Ready(came.unwrap_or_else(|_| Err(network(format!("no answer within {} s", within.as_secs())))));
                }
                while look.as_mut().poll(cx).is_ready() {
                    if !(sent.go_on)() {
                        return Poll::Ready(Err(refused("the file was let go of".into())));
                    }
                    if moved.lock().unwrap_or_else(PoisonError::into_inner).at.elapsed() >= sent.stall {
                        return Poll::Ready(Err(network(format!("nothing of the file moved for {} s", sent.stall.as_secs()))));
                    }
                    look.as_mut().reset(tokio::time::Instant::now() + FILE_LOOK);
                }
                Poll::Pending
            })
            .await
        })?;
        if !(200..300).contains(&status) {
            return answer_hiding(provider, status, &body, &secrets).and(Err(network(format!("it answered {status}"))));
        }
        let mut moved = moved.lock().unwrap_or_else(PoisonError::into_inner);
        if moved.bytes != sent.bytes {
            return Err(network(format!("it answered {status} with {} of the file's {} bytes sent", moved.bytes, sent.bytes)));
        }
        Ok(crate::util::hex(&std::mem::take(&mut moved.hash).finalize()))
    }
}

/// What [`Api::call_events`] got.
#[derive(Debug, Clone, PartialEq)]
pub enum Answered {
    Events(Vec<Event>),
    /// The whole answer, as JSON: the server did not stream it.
    Whole(Value),
}

/// One server-sent event: its name (empty for none) and its data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    pub data: String,
}

/// The server-sent events in `text`: each ended by a blank line, comments
/// (`: ping`) passed over, several `data` lines joined by a line break. One
/// cut before its blank line is none.
pub fn events(text: &str) -> Vec<Event> {
    let mut out = Vec::new();
    let (mut name, mut data) = (String::new(), None::<String>);
    for line in text.split_inclusive('\n') {
        // Cut before its line ended.
        let Some(line) = line.strip_suffix('\n') else { break };
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            if let Some(data) = data.take() {
                out.push(Event { name: std::mem::take(&mut name), data });
            }
            name.clear();
            continue;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => name = value.to_owned(),
            "data" => match &mut data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => data = Some(value.to_owned()),
            },
            _ => {}
        }
    }
    out
}

/// Whether `base` is an address a key may be sent to: `https://` anywhere,
/// `http://` only to a loopback host (`127.0.0.1`, `localhost`, `[::1]`).
pub fn check_base(base: &str) -> Result<(), String> {
    let uri: Uri = base.parse().map_err(|err| format!("`{}` is not an address: {err}", crate::redact_url_tokens(base)))?;
    let host = uri.host().unwrap_or("");
    match uri.scheme_str() {
        Some("https") if !host.is_empty() => Ok(()),
        Some("http") if matches!(host.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "[::1]" | "::1") => Ok(()),
        Some("http") => Err(format!("`http://{host}` would send the key in the clear: use https:// (plain http:// is for a loopback address alone)")),
        _ => Err(format!("`{}` is not an https:// address", crate::redact_url_tokens(base))),
    }
}

/// An answer's status and body as a result: its JSON on success, else its
/// error's code and message, from `{"code", "message"}`, `{"error": {...}}`
/// or `{"error": "<code>"}`, each cut to 500 characters.
pub fn answer(provider: &'static Provider, status: u16, body: &[u8]) -> Result<Value, ApiError> {
    answer_hiding(provider, status, body, &[])
}

/// [`answer`], with every one of `secrets` hidden in the error's code and
/// message before they are cut: a cut never leaves part of a key behind.
pub fn answer_hiding(provider: &'static Provider, status: u16, body: &[u8], secrets: &[&str]) -> Result<Value, ApiError> {
    let blank = body.iter().all(u8::is_ascii_whitespace);
    let parsed: Value = if blank { Value::Null } else { serde_json::from_slice(body).unwrap_or(Value::Null) };
    if (200..300).contains(&status) {
        if parsed.is_null() && !blank {
            return Err(ApiError::Network { provider, why: format!("{} answered {status} not in JSON", provider.name) });
        }
        return Ok(parsed);
    }
    let err = parsed.get("error").filter(|e| e.is_object());
    let field = |key: &str| {
        parsed
            .get(key)
            .and_then(Value::as_str)
            .or_else(|| err.and_then(|e| e.get(key)).and_then(Value::as_str))
            .or_else(|| if key == "code" { parsed.get("error").and_then(Value::as_str) } else { None })
            .map(|s| crate::redact_secrets(s, secrets).chars().take(500).collect::<String>())
    };
    let (code, message) = (field("code").unwrap_or_else(|| format!("http_{status}")), field("message").unwrap_or_default());
    Err(ApiError::Status { provider, status, code, message, body: parsed })
}

fn describe_error(err: &hyper_util::client::legacy::Error) -> String {
    use std::error::Error;
    let mut said = err.to_string();
    let mut source = err.source();
    while let Some(inner) = source {
        said = format!("{said}: {inner}");
        source = inner.source();
    }
    said
}

/// A path segment, escaped so an id can never reach another path.
pub fn segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    // `.` and `..` alone are path steps, not names.
    if out == "." || out == ".." {
        out = out.replace('.', "%2E");
    }
    out
}

/// A query value, escaped.
pub fn query(raw: &str) -> String {
    segment(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_sent_events_are_read_whole() {
        let e = |name: &str, data: &str| Event { name: name.into(), data: data.into() };
        let text = ": ping\n\nevent: stdout\ndata: {\"data\":\"a\\n\"}\n\nevent:exit\r\ndata: one\r\ndata: two\r\n\r\ndata: bare\n\nevent: named only\n\ndata: x\n\nevent: cut\ndata: never";
        assert_eq!(events(text), [e("stdout", "{\"data\":\"a\\n\"}"), e("exit", "one\ntwo"), e("", "bare"), e("", "x")]);
        assert_eq!(events("data: no blank line\n"), []);
        assert_eq!(events(""), []);
    }

    /// Streamed or whole, a refusal is read alike, with no secret in it.
    #[test]
    fn a_streamed_answer_is_events_or_the_whole_answer() {
        use crate::testing::{MockApi, Reply};
        static P: Provider = Provider { name: "p", passed_on: &[], v12_codes: true };
        let mock = MockApi::start(|req| match req.path() {
            "/stream" => Reply::events("event: exit\ndata: {}\n\n"),
            "/whole" => Reply::json(200, serde_json::json!({ "exitCode": 0 })),
            _ => Reply::error(409, "machine_not_running", &format!("key {}", req.header("x-api-key").unwrap_or_default())),
        });
        let api = Api::new(&P, &mock.url, Auth::Header("X-API-Key".into(), "k-0123456789".into()), "t").unwrap();
        let ask = |path: &str| api.call_events(Method::POST, path, None, &[], Duration::from_secs(5));
        assert_eq!(ask("/stream").unwrap(), Answered::Events(vec![Event { name: "exit".into(), data: "{}".into() }]));
        assert_eq!(ask("/whole").unwrap(), Answered::Whole(serde_json::json!({ "exitCode": 0 })));
        let refused = ask("/other").unwrap_err();
        assert_eq!((refused.status(), refused.code()), (Some(409), "machine_not_running"));
        assert!(!refused.to_string().contains("k-0123456789"), "{refused}");
        assert_eq!(mock.seen()[0].header("accept"), Some("text/event-stream, application/json"));
        api.call(Method::GET, "/whole", None, &[], Duration::from_secs(5)).unwrap();
        assert_eq!(mock.seen().last().unwrap().header("accept"), Some("application/json"));
    }
    use crate::testing::{Fault, MockApi, Reply};
    use crate::Fail;
    use serde_json::json;

    static ACME: Provider = Provider { name: "acme", passed_on: &[], v12_codes: true };
    const KEY: &str = "acme_key_0123456789";

    fn client(mock: &MockApi) -> Api {
        Api::new(&ACME, &mock.url, Auth::Bearer(KEY.into()), "pill-sandbox-acme/0").unwrap()
    }

    /// The request heads a raw listener got, exactly as on the wire, each
    /// answered `200 {}`.
    fn raw_heads(asks: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let mut heads = Vec::new();
            for _ in 0..asks {
                let (mut conn, _) = listener.accept().unwrap();
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = conn.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                }
                let head = String::from_utf8_lossy(&got).split("\r\n\r\n").next().unwrap_or("").to_ascii_lowercase();
                let length: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                let mut body_seen = got.len() - (head.len() + 4).min(got.len());
                while body_seen < length {
                    body_seen += conn.read(&mut buf).unwrap();
                }
                conn.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").unwrap();
                heads.push(head);
            }
            heads
        });
        (url, served)
    }

    #[test]
    fn a_bodyless_post_says_its_length_is_0_once() {
        let (url, served) = raw_heads(5);
        let api = Api::new(&ACME, &url, Auth::Bearer(KEY.into()), "pill-sandbox-acme/0").unwrap();
        let within = Duration::from_secs(5);
        api.call(Method::POST, "/instance/i/pause", None, &[], within).unwrap();
        api.call(Method::PUT, "/x", None, &[], within).unwrap();
        api.call(Method::GET, "/x", None, &[], within).unwrap();
        api.call(Method::POST, "/x", None, &[("content-length", "0")], within).unwrap();
        api.call(Method::POST, "/x", Some(&json!({ "a": 1 })), &[], within).unwrap();
        let heads = served.join().unwrap();
        let lengths = |head: &str| head.lines().filter(|l| l.starts_with("content-length:")).map(|l| l["content-length:".len()..].trim().to_owned()).collect::<Vec<_>>();
        assert_eq!(lengths(&heads[0]), ["0"], "{}", heads[0]);
        assert_eq!(lengths(&heads[1]), ["0"], "{}", heads[1]);
        assert!(lengths(&heads[2]).is_empty(), "a GET says no length: {}", heads[2]);
        assert_eq!(lengths(&heads[3]), ["0"], "the caller's own, never a second: {}", heads[3]);
        assert_eq!(lengths(&heads[4]), [r#"{"a":1}"#.len().to_string()], "{}", heads[4]);
    }

    #[test]
    fn a_segment_never_leaves_its_place() {
        assert_eq!(segment("sbx_01ABC-x.y"), "sbx_01ABC-x.y");
        assert_eq!(segment("a/../b?c#d"), "a%2F..%2Fb%3Fc%23d");
        assert_eq!(segment(".."), "%2E%2E");
        assert_eq!(segment("é"), "%C3%A9");
    }

    #[test]
    fn answers_and_their_errors() {
        assert_eq!(answer(&ACME, 200, b"  "), Ok(Value::Null));
        assert_eq!(answer(&ACME, 201, br#"{"id":"x"}"#), Ok(json!({ "id": "x" })));
        assert_eq!(answer(&ACME, 200, b"<html>").unwrap_err().to_string(), "acme could not be reached: acme answered 200 not in JSON");
        let nested = answer(&ACME, 409, br#"{"error":{"code":"busy","message":"later"}}"#).unwrap_err();
        assert_eq!((nested.code(), nested.to_string()), ("busy", "acme answered 409 (busy): later".to_owned()));
        assert_eq!(answer(&ACME, 400, br#"{"error":"bad_thing"}"#).unwrap_err().code(), "bad_thing");
        assert_eq!(answer(&ACME, 500, b"oops").unwrap_err().code(), "http_500");
        assert!(answer(&ACME, 503, b"").unwrap_err().is_transient() && !answer(&ACME, 500, b"").unwrap_err().is_transient());
    }

    #[test]
    fn the_key_and_the_agent_are_sent_and_never_shown() {
        let mock = MockApi::start(|_| Reply::json(200, json!({ "ok": true })));
        let api = client(&mock);
        assert_eq!(api.call(Method::POST, "/things/a%2Fb", Some(&json!({ "x": 1 })), &[("Idempotency-Key", "k1")], Duration::from_secs(5)).unwrap(), json!({ "ok": true }));
        let seen = mock.seen().pop().unwrap();
        assert_eq!((seen.method.as_str(), seen.target.as_str(), &seen.body), ("POST", "/things/a%2Fb", &json!({ "x": 1 })));
        assert_eq!(seen.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
        assert_eq!((seen.header("user-agent"), seen.header("idempotency-key"), seen.header("content-type")), (Some("pill-sandbox-acme/0"), Some("k1"), Some("application/json")));
        assert!(!format!("{:?}", Auth::Bearer(KEY.into())).contains(KEY));
        let header = Api::new(&ACME, &mock.url, Auth::Header("X-API-Key".into(), KEY.into()), "a").unwrap();
        header.call(Method::GET, "/x", None, &[], Duration::from_secs(5)).unwrap();
        let seen = mock.seen().pop().unwrap();
        assert_eq!((seen.header("x-api-key"), seen.header("authorization")), (Some(KEY), None));
    }

    #[test]
    fn plain_http_is_for_a_loopback_address_alone() {
        for ok in ["https://api.example.com/v1", "https://10.0.0.5:8443", "http://127.0.0.1:9", "http://localhost:8080/api", "http://[::1]:3000"] {
            assert!(check_base(ok).is_ok(), "{ok}");
        }
        for bad in ["http://api.example.com", "http://10.0.0.5", "http://127.0.0.2", "http://localhost.evil.com", "http://[::2]", "ftp://a", "api.example.com", "https://", ""] {
            assert!(check_base(bad).is_err(), "{bad:?}");
        }
        let refused = Api::new(&ACME, "http://boxd.example.net/api", Auth::Bearer(KEY.into()), "a").err().unwrap();
        assert!(refused.contains("https://") && !refused.contains(KEY), "{refused}");
    }

    #[test]
    fn a_key_is_hidden_before_an_error_is_cut() {
        // The key starts at character 495: cut at 500, its first five would stay.
        let message = format!("{}{KEY}", "x".repeat(495));
        let mock = MockApi::start(move |_| Reply::error(500, &format!("e{KEY}"), &message));
        let err = client(&mock).call(Method::GET, "/x", None, &[], Duration::from_secs(5)).unwrap_err();
        let ApiError::Status { code, message, .. } = &err else { panic!("{err}") };
        assert!(!message.contains(&KEY[..5]) && !code.contains(&KEY[..5]), "{err}");
        assert!(message.starts_with(&"x".repeat(495)) && message.chars().count() == 500, "{message}");
        assert_eq!(code, "e[redacted]");
        // Without the key to hide, the cut keeps what fits.
        assert_eq!(answer(&ACME, 500, format!(r#"{{"message":"{}"}}"#, "y".repeat(600)).as_bytes()).unwrap_err().to_string().len(), "acme answered 500 (http_500): ".len() + 500);
    }

    #[test]
    fn extra_secrets_are_hidden_before_an_error_is_cut_too() {
        const SECOND: &str = "acme_token_secret_9876";
        // The second credential starts at character 497: cut at 500, its first three would stay.
        let message = format!("{}{SECOND} and {KEY}", "x".repeat(497));
        let mock = MockApi::start(move |_| Reply::error(500, &format!("c{SECOND}"), &message));
        let api = client(&mock).with_extra_secrets([SECOND, ""]);
        let err = api.call(Method::GET, "/x", Some(&json!({ "secret": SECOND })), &[("X-Token-Secret", SECOND)], Duration::from_secs(5)).unwrap_err();
        let ApiError::Status { code, message, .. } = &err else { panic!("{err}") };
        assert!(!message.contains(&SECOND[..3]) && !code.contains(&SECOND[..5]) && !err.to_string().contains(KEY), "{err}");
        assert_eq!(code, "c[redacted]");
        assert_eq!(api.redact(&format!("a {SECOND} b {KEY} c")), "a [redacted] b [redacted] c", "what a plugin cuts itself, the same");
        // The header still went out: hiding is in what the client says alone.
        assert_eq!(mock.seen().pop().unwrap().header("x-token-secret"), Some(SECOND));
    }

    #[test]
    fn a_note_is_one_line_with_no_secret_cut_or_whole() {
        let api = Api::new(&ACME, "http://127.0.0.1:9", Auth::Bearer(KEY.into()), "a").unwrap();
        assert_eq!(api.brief(&format!("a\r\n  b\t{KEY} at https://x.example/?_token=s3cr3t\n"), 100), "a b [redacted] at https://x.example/?_token=[redacted]");
        assert_eq!(api.brief(&format!("a {KEY}"), 5), "a [re", "hidden before it is cut");
    }

    #[test]
    fn a_path_that_could_name_another_host_is_never_sent() {
        let mock = MockApi::start(|_| Reply::json(200, json!({})));
        let api = client(&mock);
        for bad in ["@evil.example/x", "evil", "", "?q=1", "x/../y"] {
            let err = api.call(Method::GET, bad, None, &[], Duration::from_secs(5)).unwrap_err();
            assert!(matches!(err, ApiError::Refused { .. }) && !err.is_transient() && err.code() == "refused", "{bad:?}: {err}");
            let fail: Fail = err.into();
            assert_eq!((fail.exit, fail.code.as_str()), (1, "internal"), "{bad:?}");
        }
        assert!(mock.seen().is_empty(), "{:?}", mock.seen());
        assert!(api.call(Method::GET, "/ok", None, &[], Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn faults_are_the_spec_s_errors() {
        for (status, code) in [(401, "unauthorized"), (402, "payment_required"), (403, "unauthorized"), (404, "not_found"), (409, "conflict"), (429, "rate_limited"), (502, "http_502")] {
            let mock = MockApi::start(move |_| if status == 502 { Reply::raw(502, "bad gateway") } else { Reply::error(status, "conflict", "no") });
            let fail: Fail = client(&mock).call(Method::GET, "/x", None, &[], Duration::from_secs(5)).unwrap_err().into();
            assert_eq!((fail.exit, fail.code.as_str()), (1, code), "{status}");
        }
        let truncated = MockApi::start(|_| Reply::fault(Fault::Truncated(r#"{"id": "sbx_"#.into())));
        let err = client(&truncated).call(Method::GET, "/x", None, &[], Duration::from_secs(5)).unwrap_err();
        assert!(err.is_network(), "{err}");
        let not_json = MockApi::start(|_| Reply::raw(200, r#"{"id": "sbx_"#));
        assert!(client(&not_json).call(Method::GET, "/x", None, &[], Duration::from_secs(5)).unwrap_err().to_string().contains("not in JSON"));
        let slow = MockApi::start(|_| Reply::fault(Fault::Stall(Duration::from_secs(5))));
        let started = std::time::Instant::now();
        let err = client(&slow).call(Method::GET, "/x", None, &[], Duration::from_millis(300)).unwrap_err();
        assert!(err.is_network() && started.elapsed() < Duration::from_secs(3), "{err}");
        let closed = MockApi::start(|_| Reply::fault(Fault::Close));
        assert!(client(&closed).call(Method::GET, "/x", None, &[], Duration::from_secs(5)).unwrap_err().is_network());
    }

    /// One client for every thread that asks: at once, and on connections
    /// kept from one request to the next.
    #[test]
    fn a_daemon_s_requests_share_its_connections() {
        let mock = MockApi::start_kept(Duration::from_secs(20), |req| {
            std::thread::sleep(Duration::from_millis(if req.path() == "/slow" { 300 } else { 0 }));
            Reply::json(200, json!({ "path": req.path() }))
        });
        let api = client(&mock).for_daemon("/key").unwrap();
        let within = Duration::from_secs(20);
        for n in 0..5 {
            // Time for the connection to be free again.
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(api.with_ticket(Ticket::default()).call(Method::GET, &format!("/{n}"), None, &[], within).unwrap()["path"], format!("/{n}"));
        }
        assert!(mock.connections() <= 2, "one after another, on the connection its key was looked at on");
        let started = std::time::Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| api.with_ticket(Ticket::default()).call(Method::GET, "/slow", None, &[], within).unwrap());
            }
        });
        assert!(started.elapsed() < Duration::from_millis(8 * 300), "one waited for another: {:?}", started.elapsed());
        assert!((2..=10).contains(&mock.connections()), "{}", mock.connections());
    }

    /// A connection closed between two requests is not asked on again.
    #[test]
    fn a_connection_closed_meanwhile_is_let_go_of() {
        let mock = MockApi::start_kept(Duration::from_millis(50), |_| Reply::json(200, json!({})));
        let api = client(&mock).for_daemon("/key").unwrap();
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(250));
            api.call(Method::POST, "/x", Some(&json!({})), &[], Duration::from_secs(20)).unwrap();
        }
        assert_eq!((mock.seen().len(), mock.connections()), (5, 5));
    }

    #[test]
    fn a_key_refused_or_that_none_is_starts_no_daemon() {
        let mock = MockApi::start(|_| Reply::error(401, "unauthorized", &format!("no such key: {KEY}")));
        let refused = client(&mock).for_daemon("/key").err().unwrap();
        assert_eq!(refused.code, "unauthorized");
        assert!(!refused.message.contains(KEY), "{}", refused.message);
        for bad in ["acme key", "acme\nkey", "acm\u{e9}key", ""] {
            let api = Api::new(&ACME, "http://127.0.0.1:9", Auth::Bearer(bad.into()), "a").unwrap();
            if let Some(fail) = api.for_daemon("/key").err() {
                assert_eq!(fail.code, "unauthorized", "{bad:?}");
            } else {
                assert!(bad.is_empty(), "{bad:?} was taken");
            }
        }
        // Trouble that says nothing of the key is no reason not to start.
        for reply in [Reply::error(403, "forbidden", "not this one"), Reply::error(500, "oops", "later"), Reply::fault(Fault::Close)] {
            mock.always(reply);
            assert!(client(&mock).for_daemon("/key").is_ok());
        }
    }

    #[test]
    fn a_cancelled_request_s_call_ends_at_once_but_for_one_that_must_be_answered() {
        let mock = MockApi::start(|req| {
            std::thread::sleep(Duration::from_millis(if req.path() == "/made" { 200 } else { 20_000 }));
            Reply::json(200, json!({ "id": "sb-1" }))
        });
        let ticket = Ticket::default();
        let api = client(&mock).with_ticket(ticket.clone());
        let started = std::time::Instant::now();
        let within = Duration::from_secs(20);
        let (hangs, made) = std::thread::scope(|scope| {
            let hangs = scope.spawn(|| api.call(Method::GET, "/hangs", None, &[], within));
            let made = scope.spawn(|| api.detached().call(Method::POST, "/made", None, &[], within));
            while mock.seen().len() < 2 {
                std::thread::sleep(Duration::from_millis(5));
            }
            ticket.cancel();
            (hangs.join().unwrap(), made.join().unwrap())
        });
        let err = hangs.unwrap_err();
        assert!(err.is_cancelled() && !err.is_network() && !err.is_transient() && err.status().is_none(), "{err:?}");
        assert_eq!(Fail::from(err).code, "cancelled");
        assert_eq!(made.unwrap()["id"], "sb-1");
        assert!(started.elapsed() < Duration::from_secs(10));
        // From then on nothing is asked, and no wait is waited out.
        let asked = mock.seen().len();
        api.pause(within);
        assert!(api.go_on().is_err() && api.call(Method::GET, "/x", None, &[], within).unwrap_err().is_cancelled());
        assert_eq!(mock.seen().len(), asked);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_call_ends_in_time_for_its_request_s_answer() {
        let mock = MockApi::start(|_| Reply::fault(Fault::Stall(Duration::from_secs(20))));
        let api = client(&mock).with_ticket(Ticket::new(Some(Duration::from_millis(3500))));
        let started = std::time::Instant::now();
        assert!(api.call(Method::GET, "/x", None, &[], Duration::from_secs(25)).unwrap_err().is_network());
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        assert!(api.call(Method::GET, "/x", None, &[], Duration::from_secs(25)).unwrap_err().to_string().contains("no time was left"));
        assert_eq!(mock.seen().len(), 1);
    }

    /// A file of `bytes` bytes, each its place's, gone once it is dropped.
    struct Scratch(std::path::PathBuf, Vec<u8>);

    impl Scratch {
        fn new(name: &str, bytes: usize) -> Scratch {
            let at = std::env::temp_dir().join(crate::util::idempotency_key(&format!("pill-put-{name}-")));
            let data: Vec<u8> = (0..bytes).map(|n| (n % 251) as u8).collect();
            std::fs::write(&at, &data).unwrap();
            Scratch(at, data)
        }

        fn sent<'a>(&self, go_on: &'a dyn Fn() -> bool) -> FileSent<'a> {
            FileSent { file: File::open(&self.0).unwrap(), bytes: self.1.len() as u64, stall: Duration::from_secs(20), go_on }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    const SOON: Duration = Duration::from_secs(20);

    #[test]
    fn a_file_is_put_whole_with_no_key() {
        let mock = MockApi::start(|_| Reply::raw(200, "stored"));
        let url = format!("{}/up?sig=sig_0123456789", mock.url);
        for bytes in [0, 1, FILE_PIECE, 3 * FILE_PIECE + 7] {
            let file = Scratch::new("whole", bytes);
            let hash = client(&mock).put_file(&url, file.sent(&|| true), SOON).unwrap();
            assert_eq!(hash, crate::util::sha256_hex(&file.1));
            let seen = mock.seen().pop().unwrap();
            assert_eq!((seen.method.as_str(), seen.target.as_str(), seen.header("content-length")), ("PUT", "/up?sig=sig_0123456789", Some(bytes.to_string().as_str())));
            assert!(seen.raw_body == file.1 && seen.header("authorization").is_none(), "{:?}", seen.headers);
        }
    }

    #[test]
    fn a_file_s_address_is_never_shown_nor_left() {
        let mock = MockApi::start(|req| Reply::error(403, "denied", &format!("no {} for {KEY}, signed {}", req.target, req.query().split('=').nth(1).unwrap_or(""))));
        let file = Scratch::new("address", 10);
        let api = client(&mock);
        let put = |url: &str| api.put_file(url, file.sent(&|| true), SOON).unwrap_err();
        // A service of this machine, named by an API that is not on it.
        let far = Api::new(&ACME, "https://api.example.com", Auth::Bearer(KEY.into()), "a").unwrap();
        let asked = mock.seen().len();
        assert!(matches!(far.put_file(&format!("{}/put", mock.url), file.sent(&|| true), SOON), Err(ApiError::Refused { .. })));
        assert_eq!(mock.seen().len(), asked);
        let err = put(&format!("{}/up?sig=sig_0123456789", mock.url));
        assert_eq!((err.status(), err.code()), (Some(403), "denied"));
        assert!(!err.to_string().contains("sig_0123456789") && !err.to_string().contains(KEY), "{err}");
        for bad in ["http://boat.example/up?sig=sig_0123456789", "ftp://x/?sig=sig_0123456789", "sig_0123456789", ""] {
            let err = put(bad);
            assert!(matches!(err, ApiError::Refused { .. }) && !err.to_string().contains("sig_0123456789"), "{err}");
        }
        // Elsewhere is a refusal: nothing is sent there.
        mock.always(Reply::raw(307, ""));
        mock.forget();
        assert_eq!(put(&format!("{}/up", mock.url)).status(), Some(307));
        assert_eq!(mock.seen().len(), 1);
    }

    #[test]
    fn a_file_answered_before_it_is_all_sent_is_not_said_sent() {
        use std::io::Write;
        // More than the connection holds with nobody reading it.
        let file = Scratch::new("early", 32 * 1024 * 1024);
        let early = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/up?sig=sig_0123456789", early.local_addr().unwrap());
        let (done, ends) = std::sync::mpsc::channel::<()>();
        let answers = std::thread::spawn(move || {
            let (mut asked, _) = early.accept().unwrap();
            let _ = asked.read(&mut [0; 1024]).unwrap();
            asked.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
            let _ = ends.recv();
        });
        let api = Api::new(&ACME, "http://127.0.0.1:9", Auth::Bearer(KEY.into()), "a").unwrap();
        let err = api.put_file(&url, file.sent(&|| true), SOON).unwrap_err();
        drop(done);
        answers.join().unwrap();
        assert!(err.is_network() && err.to_string().contains("it answered 200 with"), "{err}");
    }

    #[test]
    fn a_file_that_does_not_move_is_let_go_of() {
        let mock = MockApi::start(|_| Reply::fault(Fault::Stall(Duration::from_secs(40))));
        let file = Scratch::new("stalls", 10);
        let url = format!("{}/up", mock.url);
        let started = Instant::now();
        let err = client(&mock).put_file(&url, FileSent { stall: Duration::from_millis(500), ..file.sent(&|| true) }, Duration::from_secs(40)).unwrap_err();
        assert!(err.is_network() && err.to_string().contains("nothing of the file moved"), "{err}");
        assert!(matches!(client(&mock).put_file(&url, file.sent(&|| false), Duration::from_secs(40)), Err(ApiError::Refused { .. })));
        let err = client(&mock).put_file(&url, file.sent(&|| true), Duration::from_millis(300)).unwrap_err();
        assert!(err.is_network() && err.to_string().contains("no answer within"), "{err}");
        let ticket = Ticket::default();
        let waits = ticket.clone();
        let cancels = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            waits.cancel();
        });
        assert!(client(&mock).with_ticket(ticket).put_file(&url, file.sent(&|| true), Duration::from_secs(40)).unwrap_err().is_cancelled());
        cancels.join().unwrap();
        // With no time, nothing is sent.
        mock.forget();
        let err = client(&mock).put_file(&url, file.sent(&|| true), Duration::ZERO).unwrap_err();
        assert!(err.is_network() && err.to_string().contains("no time was left") && mock.seen().is_empty(), "{err}");
        // One cut short since it was measured is never said sent.
        let short = FileSent { bytes: 11, ..file.sent(&|| true) };
        assert!(client(&mock).put_file(&url, short, SOON).unwrap_err().is_network());
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
    }
}
