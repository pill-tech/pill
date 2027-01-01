//! What the tests share: a stand-in provider that does as it is told, a
//! caller that notes when each piece arrives, and a gateway on a hub held
//! in memory.
//!
//! The names here are made up. `north` is a provider, `small-one` a model.

#![allow(dead_code)]

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Full};
use hyper::body::{Body, Bytes, Frame, SizeHint};
use hyper::http::HeaderMap;
use hyper_util::rt::TokioIo;
use pill_gateway::hub::{AccountView, RequestRecord, Threads, Whose};
use pill_gateway::memory::MemoryHub;
use pill_gateway::{Config, Gateway};
use pill_proto::{AccountKind, AccountState, ThreadId};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::rustls;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

pub const LIVE_TOKEN: &str = "live-token-for-tests";
pub const MODEL: &str = "small-one";

/// Runs the async part of a test on a runtime of its own.
pub fn run<T>(test: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
        .block_on(test)
}

pub fn thread_id(n: u32) -> ThreadId {
    ThreadId::parse(&format!("thr_{n:0>26}")).unwrap()
}

/// What a certificate made here is for.
#[derive(Clone, Copy, PartialEq)]
pub enum CertificateFor {
    /// A server: `CA:FALSE`, for signatures and serverAuth alone.
    Server,
    /// A CA (`CA:TRUE`, with its subjectKeyIdentifier), as `openssl req
    /// -x509` makes by default.
    Ca,
}

/// A certificate that signs itself, for this common name and these names
/// (each an IP address or a DNS name; none: no subjectAltName at all), and
/// its key: both in PEM. Made in the test itself (rcgen, an ECDSA P-256
/// key), so no program has to be on the machine that runs it.
pub fn self_signed(common_name: &str, names: &[&str], made_for: CertificateFor) -> (String, String) {
    let key = rcgen::KeyPair::generate().unwrap();
    let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    let mut params = rcgen::CertificateParams::new(names).unwrap();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params.distinguished_name.push(rcgen::DnType::CommonName, common_name);
    match made_for {
        CertificateFor::Server => {
            params.is_ca = rcgen::IsCa::ExplicitNoCa;
            params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
            params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
        }
        CertificateFor::Ca => {
            params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        }
    }
    let certificate = params.self_signed(&key).unwrap();
    (certificate.pem(), key.serialize_pem())
}

/// The `pill-gateway` program: beside this test or one folder up (cargo's
/// `deps/`), else where cargo built it. Beside first: where a test and the
/// program are copied to another machine together to be run there, a
/// program left at the built path by an earlier run is not this one.
pub fn gateway_program() -> std::path::PathBuf {
    let built = std::path::PathBuf::from(env!("CARGO_BIN_EXE_pill-gateway"));
    let here = std::env::current_exe().expect("this test's own path");
    let name = built.file_name().expect("the program's file name");
    here.ancestors()
        .skip(1)
        .take(2)
        .map(|dir| dir.join(name))
        .find(|beside| beside.is_file())
        .or_else(|| built.is_file().then(|| built.clone()))
        .unwrap_or_else(|| {
            panic!(
                "{} is neither beside this test ({}) nor where cargo built it ({})",
                name.to_string_lossy(),
                here.display(),
                built.display()
            )
        })
}

// ------------------------------------------------------- a stand-in provider

/// A request the stand-in received.
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// When all of it had arrived.
    pub at: Instant,
    /// When its head had arrived: the request line and the headers.
    pub began: Instant,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// One thing the stand-in does while answering.
#[derive(Clone, Debug)]
pub enum Step {
    /// The status and headers of an answer sent in pieces.
    Head(u16, Vec<(&'static str, String)>),
    /// A whole answer at once, with its length.
    Whole(u16, Vec<(&'static str, String)>, Vec<u8>),
    /// One piece.
    Piece(Vec<u8>),
    /// Several pieces written at once.
    Burst(Vec<u8>, usize),
    Sleep(u64),
    /// Nothing, until this is set or the connection is closed from the other
    /// side.
    Until(Arc<AtomicBool>),
    /// The proper end of an answer sent in pieces.
    End,
    /// Break the connection off.
    Cut,
    /// The same piece again and again, this many milliseconds apart, until
    /// the connection is closed from the other side.
    Forever(Vec<u8>, u64),
    /// Nothing, until the connection is closed from the other side.
    Hang,
}

type Script = Arc<dyn Fn(&Seen, usize) -> Vec<Step> + Send + Sync>;

#[derive(Clone)]
struct Shared {
    script: Script,
    seen: Arc<Mutex<Vec<Seen>>>,
    left: Arc<Mutex<Vec<Instant>>>,
    short: Arc<Mutex<Vec<usize>>>,
}

/// A port nobody answers at, for as long as this is held or until
/// [`Standin::start_held`]: a connection to it is refused at once, and no
/// other test can take it.
///
/// It is the port a live connection was made from. Not one only bound:
/// Linux refuses a connection there, but macOS says nothing, and it times
/// out. Nor a listener's just closed: another test may take it, or a
/// process just started hold a copy of it a moment longer. Bound by hand
/// before it connects: the system may give a port it picks by itself to
/// another connection too, and on Linux one from the port to itself is
/// answered.
pub struct Held {
    client: socket2::Socket,
    /// Where the connection goes. Closed, the connection would end.
    _peer: std::net::TcpListener,
}

impl Held {
    pub fn port() -> Held {
        Self::at("127.0.0.1:0".parse().unwrap())
    }

    /// The port at `at` held again, as a provider that went away left it
    /// ([`Standin::stop`]): bound at once (its closed connections' ports
    /// reused), so while it refuses no other test can take it.
    pub fn at(at: SocketAddr) -> Held {
        let peer = std::net::TcpListener::bind((at.ip(), 0)).unwrap();
        let client = Self::socket(at);
        client.bind(&at.into()).unwrap();
        client.connect(&peer.local_addr().unwrap().into()).unwrap();
        Held { client, _peer: peer }
    }

    pub fn addr(&self) -> SocketAddr {
        self.client.local_addr().unwrap().as_socket().unwrap()
    }

    /// Listens on the port from now. The connection holds it until then, so
    /// no other test can take it in between.
    pub fn listen(self) -> std::net::TcpListener {
        let at = self.addr();
        let listener = Self::socket(at);
        listener.bind(&at.into()).unwrap();
        listener.listen(128).unwrap();
        listener.into()
    }

    /// Its address may be bound again beside it, as [`Self::listen`] does.
    /// The system still never picks it for another.
    fn socket(at: SocketAddr) -> socket2::Socket {
        let socket = socket2::Socket::new(socket2::Domain::for_address(at), socket2::Type::STREAM, Some(socket2::Protocol::TCP)).unwrap();
        socket.set_reuse_address(true).unwrap();
        socket
    }
}

/// A provider that answers each request as its script says.
pub struct Standin {
    pub addr: SocketAddr,
    shared: Shared,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Standin {
    /// `script` is given each request and its number, from 0.
    pub fn start(script: impl Fn(&Seen, usize) -> Vec<Step> + Send + Sync + 'static) -> Standin {
        Self::start_at("127.0.0.1:0".parse().unwrap(), script)
    }

    /// The same, at an address given: a provider that comes back where it
    /// was.
    pub fn start_at(
        at: SocketAddr,
        script: impl Fn(&Seen, usize) -> Vec<Step> + Send + Sync + 'static,
    ) -> Standin {
        Self::start_on(at, None, script)
    }

    /// A provider reached over TLS, which shows this certificate. Both are
    /// given in PEM.
    pub fn start_tls(
        certificate: &[u8],
        key: &[u8],
        script: impl Fn(&Seen, usize) -> Vec<Step> + Send + Sync + 'static,
    ) -> Standin {
        let chain = CertificateDer::pem_slice_iter(certificate)
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let key = PrivateKeyDer::from_pem_slice(key).unwrap();
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let at = "127.0.0.1:0".parse().unwrap();
        Self::start_on(at, Some(acceptor), script)
    }

    /// A provider that answers at a port held for it ([`Held`]): refused
    /// until now, listening from now, and no other test's in between.
    pub fn start_held(
        held: Held,
        script: impl Fn(&Seen, usize) -> Vec<Step> + Send + Sync + 'static,
    ) -> Standin {
        Self::start_listening(held.listen(), None, script)
    }

    fn start_on(
        at: SocketAddr,
        tls: Option<tokio_rustls::TlsAcceptor>,
        script: impl Fn(&Seen, usize) -> Vec<Step> + Send + Sync + 'static,
    ) -> Standin {
        Self::start_listening(std::net::TcpListener::bind(at).unwrap(), tls, script)
    }

    fn start_listening(
        listener: std::net::TcpListener,
        tls: Option<tokio_rustls::TlsAcceptor>,
        script: impl Fn(&Seen, usize) -> Vec<Step> + Send + Sync + 'static,
    ) -> Standin {
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let shared = Shared {
            script: Arc::new(script),
            seen: Arc::default(),
            left: Arc::default(),
            short: Arc::default(),
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let for_conns = shared.clone();
        runtime.spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let _ = stream.set_nodelay(true);
                let shared = for_conns.clone();
                match tls.clone() {
                    None => drop(tokio::spawn(answer(stream, shared))),
                    Some(tls) => drop(tokio::spawn(async move {
                        // A caller that does not accept the certificate
                        // ends the handshake, and nothing is read from it.
                        if let Ok(stream) = tls.accept(stream).await {
                            answer(stream, shared).await;
                        }
                    })),
                }
            }
        });
        Standin {
            addr,
            shared,
            runtime: Some(runtime),
        }
    }

    /// Every request received so far.
    pub fn seen(&self) -> Vec<Seen> {
        self.shared.seen.lock().unwrap().clone()
    }

    /// When each connection was closed from the other side in the middle
    /// of an answer.
    pub fn left(&self) -> Vec<Instant> {
        self.shared.left.lock().unwrap().clone()
    }

    /// Requests whose connection ended before all of their body had come:
    /// for each, how much of the body had.
    pub fn short(&self) -> Vec<usize> {
        self.shared.short.lock().unwrap().clone()
    }

    /// The provider goes away: its address refuses connections from now
    /// on, and every connection it had is closed.
    pub fn stop(mut self) {
        if let Some(runtime) = self.runtime.take() {
            // From a thread of its own: a runtime may not be shut down from
            // inside another.
            let stopping =
                std::thread::spawn(move || runtime.shutdown_timeout(Duration::from_secs(2)));
            stopping.join().unwrap();
        }
    }
}

impl Drop for Standin {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// A connection the stand-in answers on: plain, or under TLS.
trait Line: AsyncRead + AsyncWrite + Unpin + Send {
    /// The socket under it.
    fn socket(&self) -> &TcpStream;
}

impl Line for TcpStream {
    fn socket(&self) -> &TcpStream {
        self
    }
}

impl Line for tokio_rustls::server::TlsStream<TcpStream> {
    fn socket(&self) -> &TcpStream {
        self.get_ref().0
    }
}

async fn read_request(stream: &mut impl Line, buf: &mut Vec<u8>, shared: &Shared) -> Option<Seen> {
    let head_end = loop {
        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        let mut chunk = [0u8; 16 * 1024];
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let began = Instant::now();
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_owned();
    let path = first.next()?.to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(n, _)| n == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let in_chunks = headers
        .iter()
        .any(|(n, v)| n == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked"));
    // The body: as long as it said, or in chunks until the last one.
    let (body, used) = loop {
        if in_chunks {
            if let Some((body, used)) = out_of_chunks(&buf[head_end..]) {
                break (body, head_end + used);
            }
        } else if buf.len() >= head_end + length {
            break (buf[head_end..head_end + length].to_vec(), head_end + length);
        }
        let mut chunk = [0u8; 64 * 1024];
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => {
                // The connection ended with the request unfinished.
                shared.short.lock().unwrap().push(buf.len() - head_end);
                return None;
            }
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    buf.drain(..used);
    Some(Seen {
        method,
        path,
        headers,
        body,
        at: Instant::now(),
        began,
    })
}

/// A body sent in chunks, once its last chunk has come: the body, and how
/// many bytes it took on the wire.
fn out_of_chunks(wire: &[u8]) -> Option<(Vec<u8>, usize)> {
    let mut body = Vec::new();
    let mut at = 0;
    loop {
        let line = wire[at..].windows(2).position(|w| w == b"\r\n")?;
        let size = std::str::from_utf8(&wire[at..at + line]).ok()?;
        let size = usize::from_str_radix(size.split(';').next()?.trim(), 16).ok()?;
        at += line + 2;
        if wire.len() < at + size + 2 {
            return None;
        }
        if size == 0 {
            return Some((body, at + 2));
        }
        body.extend_from_slice(&wire[at..at + size]);
        at += size + 2;
    }
}

fn head(status: u16, headers: &[(&'static str, String)], framing: &str) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status} Stand-In\r\n");
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str(framing);
    out.push_str("\r\n\r\n");
    out.into_bytes()
}

fn piece(bytes: &[u8]) -> Vec<u8> {
    let mut out = format!("{:x}\r\n", bytes.len()).into_bytes();
    out.extend_from_slice(bytes);
    out.extend_from_slice(b"\r\n");
    out
}

/// Waits, and says whether the other side closed the connection meanwhile.
async fn other_side_left(stream: &mut impl Line, ms: u64) -> bool {
    let mut byte = [0u8; 1];
    if ms == 0 {
        // Only a look, and a turn given to the others: a timer of no time
        // still waits for the clock's next tick, and on Windows that is
        // about 15 ms, which would make "as fast as the line takes them"
        // 64 KiB per tick.
        return tokio::select! {
            biased;
            read = stream.read(&mut byte) => matches!(read, Ok(0) | Err(_)),
            _ = tokio::task::yield_now() => false,
        };
    }
    tokio::select! {
        _ = tokio::time::sleep(Duration::from_millis(ms)) => false,
        read = stream.read(&mut byte) => matches!(read, Ok(0) | Err(_)),
    }
}

async fn answer(mut stream: impl Line, shared: Shared) {
    let mut buf = Vec::new();
    loop {
        let Some(seen) = read_request(&mut stream, &mut buf, &shared).await else {
            return;
        };
        let number = {
            let mut all = shared.seen.lock().unwrap();
            all.push(seen.clone());
            all.len() - 1
        };
        let left = |shared: &Shared| shared.left.lock().unwrap().push(Instant::now());
        for step in (shared.script)(&seen, number) {
            let wrote = match step {
                Step::Head(status, headers) => {
                    stream
                        .write_all(&head(status, &headers, "transfer-encoding: chunked"))
                        .await
                }
                Step::Whole(status, headers, body) => {
                    let mut out =
                        head(status, &headers, &format!("content-length: {}", body.len()));
                    out.extend_from_slice(&body);
                    stream.write_all(&out).await
                }
                Step::Piece(bytes) => stream.write_all(&piece(&bytes)).await,
                Step::Burst(bytes, times) => {
                    let one = piece(&bytes);
                    let mut all = Vec::with_capacity(one.len() * times);
                    for _ in 0..times {
                        all.extend_from_slice(&one);
                    }
                    stream.write_all(&all).await
                }
                Step::Sleep(ms) => {
                    if other_side_left(&mut stream, ms).await {
                        left(&shared);
                        return;
                    }
                    Ok(())
                }
                Step::Until(told) => {
                    while !told.load(Ordering::SeqCst) {
                        if other_side_left(&mut stream, 5).await {
                            left(&shared);
                            return;
                        }
                    }
                    Ok(())
                }
                Step::End => stream.write_all(b"0\r\n\r\n").await,
                Step::Cut => {
                    // Closed with a reset, as a broken connection is.
                    let _ =
                        socket2::SockRef::from(stream.socket()).set_linger(Some(Duration::ZERO));
                    return;
                }
                Step::Forever(bytes, ms) => loop {
                    if stream.write_all(&piece(&bytes)).await.is_err()
                        || other_side_left(&mut stream, ms).await
                    {
                        left(&shared);
                        return;
                    }
                },
                Step::Hang => {
                    while !other_side_left(&mut stream, 60_000).await {}
                    left(&shared);
                    return;
                }
            };
            if wrote.is_err() {
                left(&shared);
                return;
            }
        }
    }
}

// --------------------------------------------------------------- the caller

/// What a caller got back.
#[derive(Debug)]
pub struct Reply {
    /// 0 when the connection broke before any status came.
    pub status: u16,
    pub headers: HeaderMap,
    /// Each piece of the body, with when it arrived, counted from when the
    /// request was sent.
    pub pieces: Vec<(Duration, Vec<u8>)>,
    pub head_after: Duration,
    pub ended_after: Duration,
    /// The connection broke before the answer was whole.
    pub broken: bool,
}

impl Reply {
    pub fn body(&self) -> Vec<u8> {
        self.pieces
            .iter()
            .flat_map(|(_, bytes)| bytes.iter().copied())
            .collect()
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body()).into_owned()
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body()).unwrap_or(serde_json::Value::Null)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
}

pub fn request(
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> hyper::Request<Full<Bytes>> {
    let mut request = hyper::Request::builder()
        .method(method)
        .uri(path)
        .header("host", "gateway.test");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request
        .body(Full::new(Bytes::copy_from_slice(body)))
        .unwrap()
}

/// Sends one request on a connection of its own and reads the whole answer.
pub async fn ask(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Reply {
    let stream = TcpStream::connect(addr).await.unwrap();
    ask_on(stream, method, path, headers, body).await
}

/// Sends one request on a connection already open.
pub async fn ask_on(
    stream: TcpStream,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Reply {
    send_on(stream, request(method, path, headers, body)).await
}

/// A request's body sent a piece at a time, as a large one arrives.
pub struct Slowly {
    /// Each piece, and how long is waited before it goes.
    pieces: VecDeque<(u64, Bytes)>,
    wait: Option<Pin<Box<tokio::time::Sleep>>>,
    /// What is still to go, if the caller says how long the whole is.
    left: Option<u64>,
    /// When each piece went.
    pub sent: Arc<Mutex<Vec<Instant>>>,
}

impl Slowly {
    /// `body` in pieces of `piece` bytes, `gap_ms` apart. With `says_length`
    /// the request says how long it is; without, it is sent in chunks.
    pub fn new(body: &[u8], piece: usize, gap_ms: u64, says_length: bool) -> Slowly {
        Slowly {
            pieces: body
                .chunks(piece)
                .enumerate()
                .map(|(n, piece)| {
                    (
                        if n == 0 { 0 } else { gap_ms },
                        Bytes::copy_from_slice(piece),
                    )
                })
                .collect(),
            wait: None,
            left: says_length.then_some(body.len() as u64),
            sent: Arc::default(),
        }
    }
}

impl Body for Slowly {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let this = self.get_mut();
        let Some((gap_ms, _)) = this.pieces.front() else {
            return Poll::Ready(None);
        };
        let gap = Duration::from_millis(*gap_ms);
        let wait = this
            .wait
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(gap)));
        if wait.as_mut().poll(cx).is_pending() {
            return Poll::Pending;
        }
        this.wait = None;
        let (_, piece) = this.pieces.pop_front().expect("it was just looked at");
        this.sent.lock().unwrap().push(Instant::now());
        if let Some(left) = this.left.as_mut() {
            *left -= piece.len() as u64;
        }
        Poll::Ready(Some(Ok(Frame::data(piece))))
    }

    fn size_hint(&self) -> SizeHint {
        self.left.map(SizeHint::with_exact).unwrap_or_default()
    }
}

/// A model request with a body of the caller's making, on a connection of
/// its own.
pub async fn ask_with<B>(addr: SocketAddr, path: &str, token: &str, body: B) -> Reply
where
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let request = hyper::Request::builder()
        .method("POST")
        .uri(path)
        .header("host", "gateway.test")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(body)
        .unwrap();
    send_on(TcpStream::connect(addr).await.unwrap(), request).await
}

/// Sends one request, with whatever body, and reads the whole answer.
pub async fn send_on<B>(stream: TcpStream, request: hyper::Request<B>) -> Reply
where
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let _ = stream.set_nodelay(true);
    let started = Instant::now();
    let mut reply = Reply {
        status: 0,
        headers: HeaderMap::new(),
        pieces: Vec::new(),
        head_after: Duration::ZERO,
        ended_after: Duration::ZERO,
        broken: false,
    };
    let Ok((mut sender, conn)) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await
    else {
        reply.broken = true;
        return reply;
    };
    tokio::spawn(async move {
        let _ = conn.await;
    });
    match sender.send_request(request).await {
        Ok(response) => {
            reply.status = response.status().as_u16();
            reply.headers = response.headers().clone();
            reply.head_after = started.elapsed();
            let mut body = response.into_body();
            loop {
                match body.frame().await {
                    None => break,
                    Some(Ok(frame)) => {
                        if let Ok(data) = frame.into_data() {
                            reply.pieces.push((started.elapsed(), data.to_vec()));
                        }
                    }
                    Some(Err(_)) => {
                        reply.broken = true;
                        break;
                    }
                }
            }
        }
        Err(_) => reply.broken = true,
    }
    reply.ended_after = started.elapsed();
    reply
}

/// A model request in the format posted to `/v1/messages`.
pub async fn ask_messages(addr: SocketAddr, token: &str, stream: bool) -> Reply {
    let body = messages_body(MODEL, stream);
    let bearer = format!("Bearer {token}");
    let headers = [
        ("authorization", bearer.as_str()),
        ("content-type", "application/json"),
    ];
    ask(addr, "POST", "/v1/messages", &headers, body.as_bytes()).await
}

pub fn messages_body(model: &str, stream: bool) -> String {
    format!(
        r#"{{"model":"{model}","max_tokens":64,"stream":{stream},"messages":[{{"role":"user","content":"a question that is nobody's business"}}]}}"#
    )
}

/// A model request in the format posted to `/v1/responses`.
pub async fn ask_responses(addr: SocketAddr, token: &str, stream: bool) -> Reply {
    let body = format!(
        r#"{{"model":"{MODEL}","stream":{stream},"input":"a question that is nobody's business"}}"#
    );
    let bearer = format!("Bearer {token}");
    let headers = [
        ("authorization", bearer.as_str()),
        ("content-type", "application/json"),
    ];
    ask(addr, "POST", "/v1/responses", &headers, body.as_bytes()).await
}

// ------------------------------------------------------- canned good answers

pub fn event_stream() -> Vec<(&'static str, String)> {
    vec![("content-type", "text/event-stream".into())]
}

pub fn json() -> Vec<(&'static str, String)> {
    vec![("content-type", "application/json".into())]
}

pub fn event(name: &str, data: &str) -> Vec<u8> {
    format!("event: {name}\ndata: {data}\n\n").into_bytes()
}

/// A short streamed answer in the format posted to `/v1/messages`.
pub fn messages_stream() -> Vec<Step> {
    vec![
        Step::Head(200, event_stream()),
        Step::Piece(event(
            "message_start",
            r#"{"type":"message_start","message":{"id":"m1","usage":{"input_tokens":12,"cache_read_input_tokens":4,"output_tokens":1}}}"#,
        )),
        Step::Piece(event(
            "content_block_delta",
            r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"an answer that is nobody's business"}}"#,
        )),
        Step::Piece(event(
            "message_delta",
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":9}}"#,
        )),
        Step::Piece(event("message_stop", r#"{"type":"message_stop"}"#)),
        Step::End,
    ]
}

/// A short whole answer in the format posted to `/v1/messages`.
pub fn messages_whole() -> Vec<Step> {
    let body = r#"{"id":"m1","type":"message","content":[{"type":"text","text":"an answer that is nobody's business"}],"usage":{"input_tokens":12,"output_tokens":9}}"#;
    vec![Step::Whole(200, json(), body.as_bytes().to_vec())]
}

/// A short streamed answer in the format posted to `/v1/responses`.
pub fn responses_stream() -> Vec<Step> {
    vec![
        Step::Head(200, event_stream()),
        Step::Piece(event(
            "response.created",
            r#"{"type":"response.created","response":{"id":"r1"}}"#,
        )),
        Step::Piece(event(
            "response.output_text.delta",
            r#"{"type":"response.output_text.delta","delta":"an answer that is nobody's business"}"#,
        )),
        Step::Piece(event(
            "response.completed",
            r#"{"type":"response.completed","response":{"id":"r1","usage":{"input_tokens":20,"input_tokens_details":{"cached_tokens":8},"output_tokens":7,"output_tokens_details":{"reasoning_tokens":3},"total_tokens":27}}}"#,
        )),
        Step::End,
    ]
}

// ------------------------------------------------------------- the gateway

pub fn account(name: &str, format: &str, at: SocketAddr) -> AccountView {
    AccountView {
        name: name.into(),
        provider: "north".into(),
        kind: AccountKind::Key,
        format: format.into(),
        address: format!("http://{at}"),
        credential: format!("credential-of-{name}"),
        key_in: None,
        models: BTreeMap::from([(MODEL.to_string(), format!("{MODEL}-at-{name}"))]),
        state: AccountState::Ok,
        cause: None,
        until: None,
        locks: vec![],
        windows: vec![],
        billed_by_use: false,
        threads: 0,
        created_rev: Default::default(),
        renew_lead_ms: None,
        harnesses: Vec::new(),
        only_harnesses: false,
        withheld: Default::default(),
        leased: false,
        model_caps: Default::default(),
    }
}

pub fn key_of(account: &str) -> String {
    format!("key-of-{account}")
}

/// A gateway on a hub held in memory.
pub struct World {
    pub hub: MemoryHub,
    pub gateway: Gateway,
    pub addr: SocketAddr,
}

impl World {
    pub fn start(accounts: Vec<AccountView>, tweak: impl FnOnce(&mut Config)) -> World {
        Self::start_with(MemoryHub::default(), accounts, tweak, |hub| hub.hub())
    }

    /// The same, on a hub given, and with a say in what the gateway is
    /// handed of it.
    pub fn start_with(
        hub: MemoryHub,
        accounts: Vec<AccountView>,
        tweak: impl FnOnce(&mut Config),
        wire: impl FnOnce(&MemoryHub) -> pill_gateway::hub::Hub,
    ) -> World {
        for account in accounts {
            hub.secrets.put(&account.credential, &key_of(&account.name));
            hub.accounts.put(account);
        }
        hub.secrets.put("live", LIVE_TOKEN);
        let mut config = Config {
            listen: vec!["127.0.0.1:0".parse().unwrap()],
            live: Some("127.0.0.1:0".parse().unwrap()),
            live_token: "live".into(),
            workers: 1,
            batch_every_ms: 20,
            ..Config::default()
        };
        tweak(&mut config);
        let gateway = Gateway::start(config, wire(&hub)).unwrap();
        World {
            addr: gateway.addrs()[0],
            hub,
            gateway,
        }
    }

    /// Starts a thread, and gives its token.
    pub fn thread(&self, n: u32) -> String {
        let token = format!("token-of-thread-{n}");
        self.hub.threads.start(&token, thread_id(n), None, None);
        token
    }

    /// The records of at least `count` requests, waiting for them to be
    /// written.
    pub fn records(&self, count: usize) -> Vec<RequestRecord> {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            self.gateway.flush();
            let records = self.hub.usage.records();
            if records.len() >= count || Instant::now() > until {
                return records;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Waits until `check` holds, for at most `ms`. Says whether it did.
pub async fn within(ms: u64, mut check: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        if check() {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The hub's threads, with one token that stops the loop that asks about
/// it: asking blocks the thread it is asked on, as a stuck loop would.
pub struct Freezing {
    pub inner: Arc<dyn Threads>,
    pub token: &'static str,
    pub for_ms: u64,
}

impl Threads for Freezing {
    fn whose<'a>(&'a self, token: &'a str) -> pill_gateway::hub::Fut<'a, Whose> {
        if token == self.token {
            std::thread::sleep(Duration::from_millis(self.for_ms));
        }
        self.inner.whose(token)
    }
}

pub const FREEZE: &str = "token-that-stops-the-loop";

/// A world whose worker loop stops for `for_ms` whenever the token
/// [`FREEZE`] is asked about.
pub fn freezing_world(
    accounts: Vec<AccountView>,
    for_ms: u64,
    tweak: impl FnOnce(&mut Config),
) -> World {
    World::start_with(MemoryHub::default(), accounts, tweak, |hub| {
        let mut wired = hub.hub();
        wired.threads = Arc::new(Freezing {
            inner: hub.threads.clone(),
            token: FREEZE,
            for_ms,
        });
        wired
    })
}

/// Reads from a raw connection until it is closed from the other side.
/// Says how long that took, or None if it was still open after `ms`.
pub async fn closed_within(stream: &mut TcpStream, ms: u64) -> Option<Duration> {
    let started = Instant::now();
    let mut buf = [0u8; 4096];
    loop {
        match tokio::time::timeout(
            Duration::from_millis(ms).saturating_sub(started.elapsed()),
            stream.read(&mut buf),
        )
        .await
        {
            Err(_) => return None,
            Ok(Ok(0)) | Ok(Err(_)) => return Some(started.elapsed()),
            Ok(Ok(_)) => {}
        }
    }
}

// ------------------------------------------------------------ small helpers

/// Sets every wait from one figure, in order, so a test can be short.
pub fn short_waits(config: &mut Config, total_ms: u64) {
    let waits = &mut config.waits;
    waits.total_ms = total_ms;
    waits.head_ms = total_ms * 3 / 4;
    waits.first_byte_ms = total_ms * 3 / 4;
    waits.first_byte_plain_ms = total_ms * 3 / 4;
    waits.silence_ms = total_ms * 3 / 4;
    waits.keep_alive_ms = total_ms / 8;
    waits.lock_ms = total_ms / 4;
    waits.connect_ms = total_ms / 4;
}

/// The time now, as the record counts it.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// A model request as bytes, for a caller that writes to its socket itself.
pub fn raw_post(path: &str, token: &str, body: &str) -> Vec<u8> {
    format!(
        "POST {path} HTTP/1.1\r\nhost: gateway.test\r\nauthorization: Bearer {token}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// Reads one whole answer from a raw connection: its status, and its body
/// as far as it came within `ms`. For a caller that may be answered while
/// it is still sending.
pub async fn read_answer(stream: &mut (impl AsyncRead + Unpin), ms: u64) -> (u16, String) {
    let started = Instant::now();
    let mut got = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let whole = |got: &[u8]| -> Option<(u16, String)> {
        let head_end = got.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
        let head = String::from_utf8_lossy(&got[..head_end]).to_ascii_lowercase();
        let status = head.split(' ').nth(1)?.parse().ok()?;
        let length: usize = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|value| value.trim().parse().ok())?;
        let body = got.get(head_end..head_end + length)?;
        Some((status, String::from_utf8_lossy(body).into_owned()))
    };
    while let Some(left) = Duration::from_millis(ms).checked_sub(started.elapsed()) {
        if let Some(answer) = whole(&got) {
            return answer;
        }
        match tokio::time::timeout(left, stream.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => got.extend_from_slice(&buf[..n]),
            _ => break,
        }
    }
    whole(&got).unwrap_or((0, String::from_utf8_lossy(&got).into_owned()))
}

/// Sends a request and reads the answer until `mark` has come, then hangs
/// up at once, as a caller does that has what it wanted. Gives what it
/// read, and whether the mark came within `ms`.
pub async fn hang_up_after(
    addr: SocketAddr,
    path: &str,
    token: &str,
    body: &str,
    mark: &str,
    ms: u64,
) -> (String, bool) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let _ = stream.set_nodelay(true);
    let started = Instant::now();
    stream
        .write_all(&raw_post(path, token, body))
        .await
        .unwrap();
    let mut got = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    while let Some(left) = Duration::from_millis(ms).checked_sub(started.elapsed()) {
        match tokio::time::timeout(left, stream.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => got.extend_from_slice(&buf[..n]),
            _ => break,
        }
        if String::from_utf8_lossy(&got).contains(mark) {
            return (String::from_utf8_lossy(&got).into_owned(), true);
        }
    }
    (String::from_utf8_lossy(&got).into_owned(), false)
}

/// Sends a streamed model request and takes what comes for `ms`, then goes
/// away. Gives the size of each read and when it came.
pub async fn take_for(addr: SocketAddr, token: &str, ms: u64) -> Vec<(Duration, usize)> {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let _ = stream.set_nodelay(true);
    let started = Instant::now();
    stream
        .write_all(&raw_post(
            "/v1/messages",
            token,
            &messages_body(MODEL, true),
        ))
        .await
        .unwrap();
    let mut reads = Vec::new();
    let mut buf = vec![0u8; 256 * 1024];
    while let Some(left) = Duration::from_millis(ms).checked_sub(started.elapsed()) {
        match tokio::time::timeout(left, stream.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => reads.push((started.elapsed(), n)),
            _ => break,
        }
    }
    reads
}
