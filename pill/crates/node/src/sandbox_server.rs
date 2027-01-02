//! `pill-node sandbox-server`: the node inside a cloud thread sandbox, which
//! its hub dials instead of the node dialling the hub.
//!
//! It is the same node (the engine, the turn driver, the harnesses, the
//! store) with three differences:
//!
//! - **It listens.** On `127.0.0.1:41932` by default (`--listen`,
//!   `PILL_SANDBOX_LISTEN`): `GET /healthz` says it is up and nothing more;
//!   `GET /ws` takes the hub's WebSocket, only with the sandbox's secret
//!   (`Authorization: Bearer <secret>` or `X-Pill-Sandbox-Secret`), checked
//!   in constant time before any upgrade. The session on it is the one
//!   `link` keeps with a dialled hub ([`crate::link::serve_ws`]).
//!   It listens before the rest of the start ([`Options::listen_early`]), so
//!   no dial is refused: a hub that comes sooner than the node is ready has
//!   its `/ws` held, before the upgrade is answered, until it is.
//! - **One session at a time.** A hub that connects again (after a drop, a
//!   restart, a half-open line) replaces the session that stands: that one
//!   is closed, the new one welcomed, and no running turn is touched. The
//!   store keeps what the hub has not acknowledged, so the new session
//!   hears all a turn said while nobody was connected.
//! - **No key on its disk.** Harnesses reach the gateway through the
//!   loopback tunnel ([`crate::gateway_tunnel`]), over the hub's session.
//!   It never updates itself and reads no past sessions or usage of the
//!   machine it runs on.
//!
//! The secret comes from `--secret-file` / `PILL_SANDBOX_SECRET_FILE` (a
//! file that is this user's alone, mode 600) or `PILL_SANDBOX_SECRET`, read
//! before any other thread exists and then wiped from the process's
//! environment, so no harness inherits it. It is never logged: [`Secret`]'s
//! `Debug` prints nothing of it.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use hyper::body::Incoming;
use hyper::header::{self, HeaderValue};
use hyper::{Request, Response, StatusCode};
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::protocol::Role;

use crate::node::Node;

/// Where it listens when nobody says.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:41932";
/// The shortest secret taken.
pub const SECRET_MIN: usize = 16;
/// How long a session being replaced is given to close before it is cut.
const REPLACE_GRACE: Duration = Duration::from_secs(3);
/// How long a port held by another socket is tried again before the start
/// fails. Past a minute: a dial into the port while nothing listened may
/// have connected it to itself (Linux's ephemeral range holds the default
/// port), and that socket keeps the port for its `TIME_WAIT`, a minute,
/// whatever `SO_REUSEADDR` says.
const BIND_RETRY: Duration = Duration::from_secs(75);
/// The most bytes the kernel holds unsent on a hub's connection
/// ([`cap_unsent`]): two of the line's bulk turns
/// ([`crate::link::BULK_TURN_BYTES`]).
#[cfg(any(target_os = "linux", target_os = "macos"))]
const UNSENT_MAX: libc::c_int = 256 * 1024;
#[cfg(target_os = "linux")]
const TCP_NOTSENT_LOWAT: libc::c_int = libc::TCP_NOTSENT_LOWAT;
/// As macOS's `<netinet/tcp.h>` has it: the `libc` crate leaves it out.
#[cfg(target_os = "macos")]
const TCP_NOTSENT_LOWAT: libc::c_int = 0x201;
/// The variable naming the file written once the server listens, so the
/// hub's bootstrap knows it started (it is taken out of the environment).
pub const READY_FILE_VAR: &str = "PILL_SANDBOX_READY_FILE";

pub const USAGE: &str = "pill-node sandbox-server [--listen <address:port>] [--secret-file <path>] (or PILL_SANDBOX_LISTEN, PILL_SANDBOX_SECRET_FILE, PILL_SANDBOX_SECRET); the secret is required, at least 16 bytes";

/// The secret a hub proves it holds. Never printed, compared in constant
/// time, and wiped from memory when dropped.
pub struct Secret(Vec<u8>);

impl Secret {
    pub fn new(text: &str) -> anyhow::Result<Self> {
        let text = text.trim();
        anyhow::ensure!(!text.is_empty(), "the sandbox secret is empty");
        anyhow::ensure!(text.len() >= SECRET_MIN, "the sandbox secret is shorter than {SECRET_MIN} bytes");
        anyhow::ensure!(!text.chars().any(char::is_whitespace), "the sandbox secret is one word, with no spaces or line breaks");
        Ok(Self(text.as_bytes().to_vec()))
    }

    /// Whether `given` is the secret. Both are hashed first, so the time it
    /// takes says nothing of either, their lengths included.
    pub fn matches(&self, given: &[u8]) -> bool {
        let (a, b) = (Sha256::digest(&self.0), Sha256::digest(given));
        a.iter().zip(b.iter()).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        for byte in self.0.iter_mut() {
            // SAFETY: a plain write to memory this owns; volatile so it is kept.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

/// How the sandbox server was started.
#[derive(Debug)]
pub struct Options {
    pub listen: SocketAddr,
    pub secret: Secret,
    /// Written (the address listened on) once the server listens.
    pub ready_file: Option<std::path::PathBuf>,
    /// The port, where it was free at once ([`Options::listen_early`]).
    pub early: Option<std::net::TcpListener>,
}

impl Options {
    /// Listens now, before the node's store is opened or its runtime is
    /// made: a dial from here on waits in the kernel's queue until the
    /// server takes it, where it would have been refused and tried again
    /// only after the hub's backoff. A port that is not free is left to
    /// [`Server::bind`], which waits for it and says so.
    pub fn listen_early(&mut self) {
        self.early = std::net::TcpListener::bind(self.listen).ok();
    }
}

/// A step of a sandbox server's start that is timed ([`BootTimes`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootStep {
    /// The node's store opened.
    Store,
    /// The engine started.
    Engine,
    /// Antigravity's loopback proxy started (beside the engine).
    Proxy,
}

/// How long this sandbox server's start took, step by step: said once, in
/// one line, as its first hello goes out ([`BootTimes::hello_sent`]).
#[derive(Debug)]
pub struct BootTimes {
    began: Instant,
    store: AtomicU64,
    engine: AtomicU64,
    proxy: AtomicU64,
    /// From the start to a hub's session being taken.
    serve_ready: AtomicU64,
    said: AtomicBool,
}

static BOOT: OnceLock<BootTimes> = OnceLock::new();

fn millis(took: Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

impl BootTimes {
    fn new() -> Self {
        Self { began: Instant::now(), store: AtomicU64::new(0), engine: AtomicU64::new(0), proxy: AtomicU64::new(0), serve_ready: AtomicU64::new(0), said: AtomicBool::new(false) }
    }

    /// The start begins: its clock runs from here.
    pub fn begin() {
        let _ = BOOT.set(Self::new());
    }

    /// This process's, where it is a sandbox server.
    pub fn of_this_start() -> Option<&'static Self> {
        BOOT.get()
    }

    /// `step` took `took`.
    pub fn took(&self, step: BootStep, took: Duration) {
        let slot = match step {
            BootStep::Store => &self.store,
            BootStep::Engine => &self.engine,
            BootStep::Proxy => &self.proxy,
        };
        slot.store(millis(took), Ordering::Release);
    }

    /// The node is the server's: a hub's session is taken from here on.
    fn serve_ready(&self) {
        self.serve_ready.store(millis(self.began.elapsed()), Ordering::Release);
    }

    /// A hello went out, `took` after its session began: the first says the
    /// whole start in one line. `store_ms`, `engine_ms`, `proxy_ms` and
    /// `hello_ms` are each step's own; `serve_ready_ms` and `total_ms` run
    /// from the start. True where it said so.
    pub fn hello_sent(&self, took: Duration) -> bool {
        if self.said.swap(true, Ordering::AcqRel) {
            return false;
        }
        let read = |slot: &AtomicU64| slot.load(Ordering::Acquire);
        tracing::info!(
            store_ms = read(&self.store),
            engine_ms = read(&self.engine),
            proxy_ms = read(&self.proxy),
            serve_ready_ms = read(&self.serve_ready),
            hello_ms = millis(took),
            total_ms = millis(self.began.elapsed()),
            "sandbox server: started"
        );
        true
    }
}

/// Where the secret was said to be.
#[derive(Debug, PartialEq)]
enum SecretFrom {
    File(std::path::PathBuf),
    Env,
}

/// The listen address and where the secret is, from the arguments after
/// `sandbox-server` and the variables `var` reads.
fn parse(args: impl IntoIterator<Item = String>, var: impl Fn(&str) -> Option<String>) -> anyhow::Result<(SocketAddr, SecretFrom)> {
    let mut listen = var("PILL_SANDBOX_LISTEN");
    let mut file = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => listen = Some(args.next().ok_or_else(|| anyhow::anyhow!("--listen needs an address and port: {USAGE}"))?),
            "--secret-file" => file = Some(args.next().ok_or_else(|| anyhow::anyhow!("--secret-file needs the path of the file with the secret: {USAGE}"))?),
            // Never said back: a secret passed here by mistake stays out of the log.
            _ => anyhow::bail!("pill-node sandbox-server: an unexpected argument: {USAGE}"),
        }
    }
    let listen = listen.unwrap_or_else(|| DEFAULT_LISTEN.to_owned());
    let listen: SocketAddr = listen.trim().parse().map_err(|err| anyhow::anyhow!("--listen {listen}: {err}"))?;
    let from = match file.or_else(|| var("PILL_SANDBOX_SECRET_FILE")) {
        Some(path) => SecretFrom::File(path.into()),
        None if var("PILL_SANDBOX_SECRET").is_some() => SecretFrom::Env,
        None => anyhow::bail!("pill-node sandbox-server has no secret: {USAGE}"),
    };
    Ok((listen, from))
}

/// Read the options and the secret, and wipe the secret's variables from
/// this process's environment. Called first thing in `main`.
///
/// # Safety
///
/// No other thread may exist yet, nor read or write the environment while
/// it runs: it removes variables and overwrites the C library's environment
/// strings in place (`remove_var`, and on Linux a raw write through
/// `environ`). Call it before any runtime, logger or thread is started.
pub unsafe fn options_from_args(args: impl IntoIterator<Item = String>) -> anyhow::Result<Options> {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
    let parsed = parse(args, var);
    let ready_file = var(READY_FILE_VAR).map(std::path::PathBuf::from);
    // SAFETY: our caller promises no other thread exists.
    unsafe { std::env::remove_var(READY_FILE_VAR) };
    let secret = parsed.as_ref().ok().map(|(_, from)| match from {
        SecretFrom::File(path) => crate::node::own_secret(path, "--secret-file").and_then(|text| Secret::new(&text)),
        SecretFrom::Env => Secret::new(&var("PILL_SANDBOX_SECRET").unwrap_or_default()),
    });
    // Wiped whatever happens, before anything can start a process.
    // SAFETY: our caller promises no other thread exists.
    unsafe { forget_secret() };
    let (listen, _) = parsed?;
    let secret = secret.expect("read when the arguments were")?;
    Ok(Options { listen, secret, ready_file, early: None })
}

/// Take the sandbox secret's variables out of this process, so nothing it
/// starts inherits them. On Linux the variable's value is first overwritten
/// where the process was started with it, so `/proc/<pid>/environ` (which
/// any process of the same user can read) no longer shows it either.
///
/// # Safety
///
/// As [`options_from_args`]: no other thread exists.
unsafe fn forget_secret() {
    #[cfg(target_os = "linux")]
    // SAFETY: no other thread exists (our caller's promise); see `wipe_initial`.
    unsafe {
        wipe_initial("PILL_SANDBOX_SECRET")
    };
    for name in ["PILL_SANDBOX_SECRET", "PILL_SANDBOX_SECRET_FILE"] {
        // SAFETY: no other thread exists (our caller's promise).
        unsafe { std::env::remove_var(name) };
    }
}

/// Overwrite the value of `name` in place in the environment's strings.
///
/// # Safety
/// No other thread may read or write the environment meanwhile.
#[cfg(target_os = "linux")]
unsafe fn wipe_initial(name: &str) {
    unsafe extern "C" {
        static mut environ: *mut *mut libc::c_char;
    }
    let prefix = format!("{name}=");
    // SAFETY: `environ` is the C library's null-terminated array of
    // null-terminated strings; nothing else touches it now. Each string is
    // writable memory (the start-up stack, or the heap for one set later)
    // and is only overwritten up to its own terminator.
    unsafe {
        let mut entry = environ;
        if entry.is_null() {
            return;
        }
        while !(*entry).is_null() {
            let text = *entry;
            let length = libc::strlen(text);
            let bytes = std::slice::from_raw_parts(text as *const u8, length);
            if bytes.starts_with(prefix.as_bytes()) {
                std::ptr::write_bytes(text.add(prefix.len()), 0, length - prefix.len());
            }
            entry = entry.add(1);
        }
    }
}

type Body = UnsyncBoxBody<Bytes, Infallible>;

/// The sandbox server, bound and not yet serving.
pub struct Server {
    listener: tokio::net::TcpListener,
    secret: Arc<Secret>,
}

impl Server {
    /// Listens on the address asked. A port another socket holds is tried
    /// again for [`BIND_RETRY`], saying so, before the start fails; once it
    /// listens, its ready file (if one was named) says where. A port taken
    /// early ([`Options::listen_early`]) is used as it is, with the dials
    /// already waiting on it.
    pub async fn bind(options: Options) -> anyhow::Result<Self> {
        let listener = match options.early {
            Some(early) => {
                early.set_nonblocking(true)?;
                tokio::net::TcpListener::from_std(early)?
            }
            None => bind_retrying(options.listen, BIND_RETRY).await?,
        };
        if !options.listen.ip().is_loopback() {
            tracing::warn!(listen = %options.listen, "sandbox server: listening beyond loopback; only the sandbox's secret guards it");
        }
        if let Some(path) = &options.ready_file {
            let at = listener.local_addr().map(|a| a.to_string()).unwrap_or_else(|_| options.listen.to_string());
            if let Err(err) = std::fs::write(path, format!("{at}\n")) {
                tracing::warn!(error = %err, path = %path.display(), "sandbox server: could not say it listens");
            }
        }
        Ok(Self { listener, secret: Arc::new(options.secret) })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// The next connection, its socket set up. An option the kernel refuses
    /// is done without: the connection is taken all the same.
    async fn accept(&self) -> std::io::Result<tokio::net::TcpStream> {
        let (stream, _) = self.listener.accept().await?;
        let _ = stream.set_nodelay(true);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Err(err) = cap_unsent(&stream) {
            tracing::debug!(error = %err, "sandbox server: a connection's unsent bytes could not be capped");
        }
        Ok(stream)
    }

    /// Starts taking connections, before there is a node to give them: see
    /// [`Serving`].
    pub fn start(self) -> Serving {
        let (give, node) = watch::channel(None);
        Serving { task: tokio::spawn(self.serve(node)), give }
    }

    /// Take connections for as long as the node runs. `node` is none until
    /// it is ready: what needs it waits ([`node_once_ready`]).
    async fn serve(self, node: watch::Receiver<Option<Arc<Node>>>) {
        if let Ok(addr) = self.listener.local_addr() {
            tracing::info!(listen = %addr, "sandbox server: waiting for its hub");
        }
        let sessions = Arc::new(Sessions::default());
        loop {
            let stream = match self.accept().await {
                Ok(stream) => stream,
                Err(err) => {
                    tracing::debug!(error = %err, "sandbox server: a connection could not be accepted");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            };
            let (node, secret, sessions) = (node.clone(), self.secret.clone(), sessions.clone());
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |request| {
                    let (node, secret, sessions) = (node.clone(), secret.clone(), sessions.clone());
                    async move { Ok::<_, Infallible>(answer(request, node, &secret, &sessions).await) }
                });
                let connection = hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service).with_upgrades();
                if let Err(err) = connection.await {
                    tracing::debug!(error = %err, "sandbox server: a connection ended with an error");
                }
            });
        }
    }
}

/// A server taking connections while the node still starts. `/healthz`, a
/// wrong secret and a request that is no upgrade are answered at once; a
/// hub's `/ws` is held until [`Serving::ready`] gives the node.
pub struct Serving {
    task: tokio::task::JoinHandle<()>,
    give: watch::Sender<Option<Arc<Node>>>,
}

impl Serving {
    /// The node is ready: hubs held are let in, and any that comes from here
    /// on. The task that serves them, which runs as long as the node does.
    pub fn ready(self, node: Arc<Node>) -> tokio::task::JoinHandle<()> {
        if let Some(boot) = BootTimes::of_this_start() {
            boot.serve_ready();
        }
        self.give.send_replace(Some(node));
        self.task
    }
}

/// What the hello says this sandbox confines, found beside the start: it is
/// kept for the process, so the hub's wait for the hello holds none of it.
pub fn warm_hello(shared: &crate::node::Shared) {
    let data = shared.config.data.clone();
    tokio::task::spawn_blocking(move || crate::integrations::confinement(&data));
}

/// Where the engine keeps its update checks' policies, in its folder.
const UPDATE_POLICIES: &str = "harness-update-prefs.json";

/// Switches the engine's own update checks off before it starts. Its first
/// one begins as it is put together and runs every harness installed, and a
/// new sandbox would pay for it beside the hello: by the time
/// [`Node::stop_harness_update_checks`] says so, it is under way. Policies
/// already kept are left as they are, and one that cannot be written costs
/// only that first check.
pub fn no_update_checks(engine_dir: &std::path::Path) {
    let kept = engine_dir.join(UPDATE_POLICIES);
    if kept.exists() {
        return;
    }
    let off: serde_json::Map<String, serde_json::Value> = zeron_proto::HarnessId::ALL.into_iter().map(|harness| (harness.as_str().to_owned(), "off".into())).collect();
    let written = std::fs::create_dir_all(engine_dir).and_then(|()| std::fs::write(&kept, serde_json::json!({ "policies": off }).to_string()));
    if let Err(err) = written {
        tracing::debug!(error = %err, "sandbox server: the engine's first update check could not be switched off");
    }
}

/// The node, waited for while it starts. None: the start was given up.
async fn node_once_ready(mut node: watch::Receiver<Option<Arc<Node>>>) -> Option<Arc<Node>> {
    node.wait_for(Option::is_some).await.ok()?.clone()
}

/// Caps what the kernel takes from the node before it is sent
/// (`TCP_NOTSENT_LOWAT`, [`UNSENT_MAX`]). The line sends its frames in order
/// of priority, but only those it still holds: once in the send buffer
/// (megabytes, when the way to the hub is slow) a turn's words wait behind
/// all the bulk written before them. What is sent and not yet acknowledged
/// is not counted, so a long way to the hub keeps its throughput.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn cap_unsent(stream: &tokio::net::TcpStream) -> std::io::Result<()> {
    use std::os::fd::AsRawFd as _;
    let (most, len) = (UNSENT_MAX, size_of::<libc::c_int>() as libc::socklen_t);
    // SAFETY: the socket is open for as long as `stream` is borrowed, and the
    // kernel reads one `c_int`, of the length given, from a live local.
    let set = unsafe { libc::setsockopt(stream.as_raw_fd(), libc::IPPROTO_TCP, TCP_NOTSENT_LOWAT, (&raw const most).cast(), len) };
    if set != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Binds `listen`, trying a port in use again (backing off to a second)
/// until `within` passes; any other error fails at once.
async fn bind_retrying(listen: SocketAddr, within: Duration) -> anyhow::Result<tokio::net::TcpListener> {
    let until = tokio::time::Instant::now() + within;
    let mut every = Duration::from_millis(100);
    let mut said = false;
    loop {
        match tokio::net::TcpListener::bind(listen).await {
            Ok(listener) => {
                if said {
                    tracing::info!(listen = %listen, "sandbox server: the port is free again");
                }
                return Ok(listener);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AddrInUse && tokio::time::Instant::now() + every <= until => {
                if !said {
                    said = true;
                    tracing::warn!(listen = %listen, error = %err, "sandbox server: the port is held (another server, or a connection to it from itself waiting out TIME_WAIT); trying again for up to {} s", within.as_secs());
                }
                tokio::time::sleep(every).await;
                every = (every * 2).min(Duration::from_secs(1));
            }
            Err(err) => anyhow::bail!("sandbox server: cannot listen on {listen}: {err}"),
        }
    }
}

fn text(status: StatusCode, content_type: &'static str, body: String) -> Response<Body> {
    let mut response = Response::new(Full::new(Bytes::from(body)).boxed_unsync());
    *response.status_mut() = status;
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn error(status: StatusCode, why: &str) -> Response<Body> {
    text(status, "application/json", serde_json::json!({ "ok": false, "error": why }).to_string())
}

/// The secret the request carries, if any.
fn presented(request: &Request<Incoming>) -> Option<&[u8]> {
    if let Some(value) = request.headers().get("x-pill-sandbox-secret") {
        return Some(value.as_bytes());
    }
    let value = request.headers().get(header::AUTHORIZATION)?.as_bytes();
    let scheme = value.get(..7)?;
    scheme.eq_ignore_ascii_case(b"bearer ").then(|| value[7..].trim_ascii())
}

async fn answer(request: Request<Incoming>, node: watch::Receiver<Option<Arc<Node>>>, secret: &Secret, sessions: &Arc<Sessions>) -> Response<Body> {
    let (method, path) = (request.method().clone(), request.uri().path().to_owned());
    match (&method, path.as_str()) {
        (&hyper::Method::GET, "/healthz") => {
            let body = serde_json::json!({ "ok": true, "mode": "sandbox-server", "version": crate::update::version() });
            text(StatusCode::OK, "application/json", body.to_string())
        }
        (&hyper::Method::GET, "/ws") => {
            // The secret before anything else: no upgrade without it.
            if !presented(&request).is_some_and(|given| secret.matches(given)) {
                let mut response = error(StatusCode::UNAUTHORIZED, "the sandbox's secret is missing or wrong");
                response.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
                return response;
            }
            upgrade(request, node, sessions).await
        }
        (_, "/healthz" | "/ws") => error(StatusCode::METHOD_NOT_ALLOWED, "only GET"),
        _ => error(StatusCode::NOT_FOUND, "not found"),
    }
}

/// Accept the hub's WebSocket, once there is a node to give it, and give it
/// the session. Held before the upgrade is answered: a hub's time for the
/// hello begins only after it. One that gives up meanwhile closes its
/// connection, and the wait ends with it.
async fn upgrade(mut request: Request<Incoming>, node: watch::Receiver<Option<Arc<Node>>>, sessions: &Arc<Sessions>) -> Response<Body> {
    let headers = request.headers();
    let has = |name: header::HeaderName, token: &str| {
        headers.get_all(name).iter().any(|value| value.to_str().is_ok_and(|value| value.split(',').any(|part| part.trim().eq_ignore_ascii_case(token))))
    };
    if !has(header::CONNECTION, "upgrade") || !has(header::UPGRADE, "websocket") {
        return error(StatusCode::BAD_REQUEST, "a WebSocket upgrade is expected here");
    }
    if headers.get(header::SEC_WEBSOCKET_VERSION).map(HeaderValue::as_bytes) != Some(b"13") {
        let mut response = error(StatusCode::UPGRADE_REQUIRED, "WebSocket version 13 only");
        response.headers_mut().insert(header::SEC_WEBSOCKET_VERSION, HeaderValue::from_static("13"));
        return response;
    }
    let Some(key) = headers.get(header::SEC_WEBSOCKET_KEY) else {
        return error(StatusCode::BAD_REQUEST, "the WebSocket key is missing");
    };
    let accept = tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes());
    let Some(node) = node_once_ready(node).await else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "the node did not start");
    };
    let upgrading = hyper::upgrade::on(&mut request);
    let sessions = sessions.clone();
    tokio::spawn(async move {
        let upgraded = match upgrading.await {
            Ok(upgraded) => upgraded,
            Err(err) => {
                tracing::info!(error = %err, "sandbox server: the hub's upgrade did not complete");
                return;
            }
        };
        // Counted below the WebSocket: how the session's writes are timed.
        let (upgraded, progress) = crate::link::Tracked::new(hyper_util::rt::TokioIo::new(upgraded));
        let socket = tokio_tungstenite::WebSocketStream::from_raw_socket(upgraded, Role::Server, None).await;
        sessions.take_over(node, socket, progress).await;
    });
    let mut response = Response::new(Full::new(Bytes::new()).boxed_unsync());
    *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let headers = response.headers_mut();
    headers.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    if let Ok(accept) = HeaderValue::from_str(&accept) {
        headers.insert(header::SEC_WEBSOCKET_ACCEPT, accept);
    }
    response
}

/// The one session that stands.
#[derive(Default)]
struct Sessions {
    current: tokio::sync::Mutex<Option<Running>>,
}

struct Running {
    stop: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl Sessions {
    /// End the session that stands, if any, then run `socket`'s. Nothing a
    /// turn runs belongs to a session, so none is touched.
    async fn take_over<S>(&self, node: Arc<Node>, socket: tokio_tungstenite::WebSocketStream<S>, progress: crate::link::StreamProgress)
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let mut current = self.current.lock().await;
        if let Some(old) = current.take() {
            let _ = old.stop.send(true);
            let mut task = old.task;
            if !task.is_finished() {
                tracing::info!("sandbox server: a hub connected again; the session before it is replaced");
            }
            if tokio::time::timeout(REPLACE_GRACE, &mut task).await.is_err() {
                task.abort();
                let _ = task.await;
            }
        }
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn(async move {
            match crate::link::serve_ws(&node, socket, progress, stopped).await {
                Ok(()) => tracing::info!("sandbox server: the hub's session ended"),
                Err(err) => tracing::info!(error = %err, "sandbox server: the hub's session dropped"),
            }
        });
        *current = Some(Running { stop, task });
    }
}

// --- Harnesses in a sandbox ------------------------------------------------
//
// A sandbox starts from an image with no harness of its own. On a sandbox
// server every harness a turn needs is installed before the turn, never
// asked of the member (`crate::drive`): by the same install the hub's order
// runs (the harness's own published installer, `setup.install` in its
// settings, else the engine's), one at a time per harness
// ([`HarnessInstalls`]), so a turn that arrives while the hub's order is
// still installing it waits for that install instead of failing on a
// missing binary. A harness that cannot run in a sandbox at all (one that
// would run on a sign-in of its own: [`sandbox_refusal`]) is refused at once,
// with why. Antigravity's server (google's `agy_acp_server`, about 1 GB
// unpacked, its archive's digest pinned) may also be baked into the
// provider's image under [`SYSTEM_ADAPTERS_DIR`], for a start with nothing
// to fetch ([`link_system_adapters`]), and the hub's warm base fetches it
// once before it is saved (`pill-node install-harness antigravity`,
// [`install_harness_cli`]). On any other machine harnesses are installed by
// the hub's order, or by a turn that comes before one is there
// (`crate::drive::ready_on_machine_until`), and never updated by a turn.

/// Where a provider's image may hold harness adapters already installed, in
/// the layout the node's own adapters folder has (`<name>/<version>/`,
/// complete once its `.zeron-install-ok` is there).
pub const SYSTEM_ADAPTERS_DIR: &str = "/opt/pill-harnesses/adapters";
/// Names another folder for [`SYSTEM_ADAPTERS_DIR`] (a provider's own
/// layout, or a test's).
pub const SYSTEM_ADAPTERS_VAR: &str = "PILL_SYSTEM_ADAPTERS_DIR";
/// The adapters a provider may bake in: Antigravity's ACP server, and
/// google's CLI its gateway turns run on.
const SYSTEM_ADAPTERS: &[&str] = &["antigravity-acp", "antigravity-cli"];
/// What marks a completed install: the harness crate's own marker.
const INSTALL_MARKER: &str = ".zeron-install-ok";

/// The adapters folder a sandbox server's harnesses read and write: the
/// engine's (`$ZERON_DATA_DIR/adapters`, `{data}/engine/adapters`).
pub fn adapters_dir(data: &std::path::Path) -> std::path::PathBuf {
    data.join("engine").join("adapters")
}

/// Whether the system adapters are looked at: only where nothing names
/// Antigravity's server or the adapters folder already.
fn system_adapters_wanted(var: &impl Fn(&str) -> Option<String>) -> bool {
    var("ANTIGRAVITY_ACP_EXECUTABLE").is_none() && var("ZERON_ADAPTERS_DIR").is_none()
}

/// The system adapters folder this sandbox server looks in, if it looks.
pub fn system_adapters_from_env() -> Option<std::path::PathBuf> {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
    system_adapters_wanted(&var).then(|| var(SYSTEM_ADAPTERS_VAR).unwrap_or_else(|| SYSTEM_ADAPTERS_DIR.to_owned()).into())
}

/// Each completed install under `system` (a provider's image, read-only)
/// that `root` (the node's own adapters folder, writable) lacks, put into
/// `root` as a folder of its own holding links to the system install's
/// files and a copy of its marker. The harness then finds it exactly as one
/// it installed, and trusts it only as it would one: its marker must be a
/// digest the harness pins. `root` stays the node's to write: a later
/// install (a newer pin) goes there beside it, never into the image.
///
/// A version `root` already has (installed, or linked before) is left as
/// it is; an install with no marker, or one others may write, is skipped.
/// Each link folder is made aside and renamed into place, so a half-made
/// one never looks complete. The versions linked, as `<name>/<version>`.
pub fn link_system_adapters(system: &std::path::Path, root: &std::path::Path) -> Vec<String> {
    let mut linked = Vec::new();
    for name in SYSTEM_ADAPTERS {
        let Ok(versions) = std::fs::read_dir(system.join(name)) else { continue };
        for version in versions.flatten() {
            let from = version.path();
            let Some(label) = version.file_name().to_str().map(str::to_owned) else { continue };
            if label.starts_with('.') || !from.is_dir() {
                continue;
            }
            match link_one(&from, &root.join(name), &label) {
                Ok(true) => linked.push(format!("{name}/{label}")),
                Ok(false) => {}
                Err(err) => tracing::warn!(adapter = %name, version = %label, error = %err, "a system adapter could not be linked into the node's adapters folder"),
            }
        }
    }
    linked
}

/// [`link_system_adapters`] for one version: false where there is nothing
/// to do.
fn link_one(from: &std::path::Path, parent: &std::path::Path, version: &str) -> std::io::Result<bool> {
    let Ok(marker) = std::fs::read_to_string(from.join(INSTALL_MARKER)) else { return Ok(false) };
    if others_may_write(from)? {
        tracing::warn!(dir = %from.display(), "a system adapter others may write is not used");
        return Ok(false);
    }
    let to = parent.join(version);
    if std::fs::symlink_metadata(&to).is_ok() {
        return Ok(false);
    }
    std::fs::create_dir_all(parent)?;
    let aside = parent.join(format!(".link-{version}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&aside);
    std::fs::create_dir(&aside)?;
    let made = (|| {
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            if entry.file_name() == INSTALL_MARKER {
                continue;
            }
            symlink(&entry.path(), &aside.join(entry.file_name()))?;
        }
        // The marker last: only a folder with every link in it is complete.
        std::fs::write(aside.join(INSTALL_MARKER), marker)?;
        std::fs::rename(&aside, &to)
    })();
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&aside);
    }
    made.map(|()| true)
}

/// Each managed harness's pinned install under `system` (a provider's
/// image, read-only: [`crate::harness_install::SYSTEM_HARNESSES_DIR`]) that
/// `root` (the node's own harnesses folder, writable) lacks, linked into
/// `root` as [`link_system_adapters`] links adapters: only an install whose
/// `.pill-install-ok` holds the digest this build pins, in a folder others
/// may not write, made aside (`.link-*`) and renamed into place. Its
/// `{root}/bin/<bin>` wrapper is written where `root` has none, or is the
/// image's own where that is the same ([`share_command`]). A later
/// upgrade installs into `root` beside it, never into the image. The
/// versions linked, as `<harness>/<version>`.
pub fn link_system_harnesses(system: &std::path::Path, root: &std::path::Path) -> Vec<String> {
    use crate::harness_install::{pins, write_wrapper};
    let mut linked = Vec::new();
    // First the Node.js its installs run on, where the image had none.
    if let Err(err) = link_system_node(system, root) {
        tracing::warn!(error = %err, "the image's Node.js could not be linked into the node's harnesses folder");
    }
    for pin in pins() {
        let (from, digest) = match system_install(system, pin) {
            Ok(found) => found,
            Err(refused) => {
                if let Some(why) = refused {
                    tracing::warn!(harness = %pin.harness, dir = %system.join(&pin.harness).join(&pin.version).display(), "a system harness is not used: {why}");
                }
                continue;
            }
        };
        let parent = root.join(&pin.harness);
        let to = parent.join(&pin.version);
        if std::fs::symlink_metadata(&to).is_err() {
            match link_harness(&from, &parent, &pin.version, &format!("{digest}\n")) {
                Ok(()) => linked.push(format!("{}/{}", pin.harness, pin.version)),
                Err(err) => {
                    tracing::warn!(harness = %pin.harness, error = %err, "a system harness could not be linked into the node's harnesses folder");
                    continue;
                }
            }
        }
        if std::fs::symlink_metadata(root.join("bin").join(pin.command())).is_err()
            && let Err(err) = write_wrapper(root, pin, &pin.version, &digest)
        {
            tracing::warn!(harness = %pin.harness, error = %err, "a linked harness's command could not be written");
        }
        // A link, or a command that is no longer text, is left as it is.
        let ours = root.join("bin").join(pin.command());
        let shared = match std::fs::symlink_metadata(&ours) {
            Ok(meta) if meta.is_file() => std::fs::read_to_string(&ours).and_then(|text| share_command(system, root, pin, &text)),
            Ok(_) => Ok(false),
            Err(err) => Err(err),
        };
        if let Err(err) = shared {
            tracing::warn!(harness = %pin.harness, error = %err, "a linked harness's command could not be made the image's own");
        }
    }
    linked
}

/// The install of `pin` in `system` and its digest, where a node may use it:
/// its marker holds the digest this build pins, in a folder others may not
/// write. Else why the one there is refused, or nothing where none is there
/// to use. Logs nothing: an install looks twice, and only
/// [`link_system_harnesses`], which comes first, says what it refuses.
fn system_install(system: &std::path::Path, pin: &crate::harness_install::Pin) -> Result<(std::path::PathBuf, String), Option<&'static str>> {
    let Some(digest) = pin.digest() else { return Err(None) };
    let from = system.join(&pin.harness).join(&pin.version);
    let Ok(marker) = std::fs::read_to_string(from.join(crate::harness_install::INSTALL_MARKER)) else { return Err(None) };
    if marker.trim() != digest {
        return Err(Some("its digest is not this build's pin"));
    }
    match others_may_write(&from) {
        Ok(false) => Ok((from, digest)),
        Ok(true) => Err(Some("others may write it")),
        Err(_) => Err(None),
    }
}

/// `{root}/bin/<bin>`, which is to say `text`, made a link to the image's own
/// `{system}/bin/<bin>` where the two say the same but for the folder they
/// are in (false where they do not, and nothing is changed). An image has
/// its commands on `PATH`, and the engine, finding two files of one name,
/// runs each with `--version` for the newest before it is up: a second or
/// more of a sandbox's start, to choose between an install and itself. As
/// one file it asks neither. A command that says anything else (an upgrade's,
/// another build's) is not shared, nor is one whose image others may write,
/// or whose install there a node may not use ([`system_install`]); and an
/// upgrade's rename replaces the link, never the image's file.
pub(crate) fn share_command(system: &std::path::Path, root: &std::path::Path, pin: &crate::harness_install::Pin, text: &str) -> std::io::Result<bool> {
    let (bin, command) = (root.join("bin"), pin.command());
    let (ours, theirs) = (bin.join(&command), system.join("bin").join(&command));
    if cfg!(windows) || !crate::setup::runnable(&theirs) || system_install(system, pin).is_err() {
        return Ok(false);
    }
    let (Some(from), Some(to)) = (root.to_str(), system.to_str()) else { return Ok(false) };
    if text.replace(from, to) != std::fs::read_to_string(&theirs)? || others_may_write(&system.join("bin"))? || others_may_write(&theirs)? {
        return Ok(false);
    }
    if std::fs::read_link(&ours).is_ok_and(|at| at == theirs) {
        return Ok(true);
    }
    std::fs::create_dir_all(&bin)?;
    let aside = bin.join(format!(".link-{command}-{}", std::process::id()));
    let _ = std::fs::remove_file(&aside);
    symlink(&theirs, &aside)?;
    std::fs::rename(&aside, &ours).inspect_err(|_| {
        let _ = std::fs::remove_file(&aside);
    })?;
    Ok(true)
}

/// The managed Node.js of the image's harnesses ([`crate::node_runtime`]),
/// linked as they are: only the build pinned here, in a folder others may
/// not write.
fn link_system_node(system: &std::path::Path, root: &std::path::Path) -> std::io::Result<()> {
    use crate::node_runtime::{NODE_DIR, node_pin};
    let pin = node_pin();
    let (from, parent) = (system.join(NODE_DIR).join(&pin.version), root.join(NODE_DIR));
    let Some((_, sha)) = crate::harness_install::platform().and_then(|platform| pin.platforms.get(platform)) else { return Ok(()) };
    let Ok(marker) = std::fs::read_to_string(from.join(crate::harness_install::INSTALL_MARKER)) else { return Ok(()) };
    if marker.trim() != format!("sha256:{sha}") || others_may_write(&from)? || std::fs::symlink_metadata(parent.join(&pin.version)).is_ok() {
        return Ok(());
    }
    link_harness(&from, &parent, &pin.version, &marker)
}

/// [`link_system_harnesses`] for one version.
fn link_harness(from: &std::path::Path, parent: &std::path::Path, version: &str, marker: &str) -> std::io::Result<()> {
    use crate::harness_install::INSTALL_MARKER;
    std::fs::create_dir_all(parent)?;
    let aside = parent.join(format!(".link-{version}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&aside);
    std::fs::create_dir(&aside)?;
    let made = (|| {
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            if entry.file_name() == INSTALL_MARKER {
                continue;
            }
            symlink(&entry.path(), &aside.join(entry.file_name()))?;
        }
        std::fs::write(aside.join(INSTALL_MARKER), marker)?;
        std::fs::rename(&aside, parent.join(version))
    })();
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&aside);
    }
    made
}

#[cfg(unix)]
pub(crate) fn others_may_write(path: &std::path::Path) -> std::io::Result<bool> {
    use std::os::unix::fs::PermissionsExt;
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o022 != 0)
}

#[cfg(not(unix))]
pub(crate) fn others_may_write(_path: &std::path::Path) -> std::io::Result<bool> {
    Ok(false)
}

#[cfg(unix)]
fn symlink(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

#[cfg(not(unix))]
fn symlink(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    if from.is_dir() { std::os::windows::fs::symlink_dir(from, to) } else { std::os::windows::fs::symlink_file(from, to) }
}

/// One install of each harness at a time on this node, whoever asks for it
/// (the hub's order, or a turn that needs it): one that
/// finds an install of the same harness running waits for it, and finds the
/// harness installed after. Nothing is kept of a failure: the next one
/// tries again.
#[derive(Default)]
pub struct HarnessInstalls {
    locks: std::sync::Mutex<std::collections::HashMap<String, InstallLock>>,
}

/// The lock of one harness's installs. It holds the version the last install
/// under it was ordered to put there: none for the newest, or a turn's.
type InstallLock = Arc<tokio::sync::Mutex<Option<String>>>;

/// A place in line for a harness's installs ([`HarnessInstalls::line_up`]),
/// given up when it is dropped.
pub struct InstallPlace {
    /// Whether another install was ahead of it, which may have put the
    /// harness there.
    pub waited: bool,
    /// Its turn: the lock, held until the guard is dropped.
    pub turn: futures::future::BoxFuture<'static, tokio::sync::OwnedMutexGuard<Option<String>>>,
}

impl HarnessInstalls {
    /// The lock of `harness`'s installs.
    pub fn of(&self, harness: &str) -> Arc<tokio::sync::Mutex<Option<String>>> {
        let id = pill_proto::api::harness_id(harness);
        self.locks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(id).or_default().clone()
    }

    /// A place in line for `harness`'s lock, taken by the time this
    /// returns: those lined up one after another have their turns in that
    /// order, whichever is awaited first.
    pub fn line_up(&self, harness: &str) -> InstallPlace {
        let lock = self.of(harness);
        if let Ok(one) = lock.clone().try_lock_owned() {
            return InstallPlace { waited: false, turn: Box::pin(std::future::ready(one)) };
        }
        // The lock gives a place at the first poll, so it is polled here.
        // Unconstrained: a task whose budget is spent would be told to come
        // back later, with no place given. No waker yet: whoever awaits the
        // turn gives its own, and finds one that came before then.
        let mut turn: futures::future::BoxFuture<'static, _> = Box::pin(tokio::task::unconstrained(lock.lock_owned()));
        let first = turn.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop()));
        match first {
            // Let go since it was tried: whoever held it may still have
            // installed the harness.
            std::task::Poll::Ready(one) => InstallPlace { waited: true, turn: Box::pin(std::future::ready(one)) },
            std::task::Poll::Pending => InstallPlace { waited: true, turn },
        }
    }

    /// Install `harness` with `install` unless `installed` says it is
    /// there, looked at again once this install's turn comes. True when
    /// this call installed it.
    pub async fn ensure<C, CFut, F, Fut>(&self, harness: &str, installed: C, install: F) -> Result<bool, String>
    where
        C: Fn() -> CFut,
        CFut: std::future::Future<Output = bool>,
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<(), String>>,
    {
        if installed().await {
            return Ok(false);
        }
        let lock = self.of(harness);
        let mut one = lock.lock().await;
        if installed().await {
            return Ok(false);
        }
        *one = None;
        install().await.map(|()| true)
    }
}

/// Before an Antigravity turn through the gateway on a sandbox server (one
/// that runs on google's CLI): the CLI installed, unless it is there.
pub async fn ensure_antigravity_cli(installs: &HarnessInstalls) -> Result<bool, String> {
    installs
        .ensure(
            "antigravity-cli",
            || async { zeron_harness::acp::installed_antigravity_cli().is_some() },
            || async {
                tracing::info!("Antigravity's CLI is not installed in this sandbox: installing it before its first turn through the gateway");
                zeron_harness::acp::install_antigravity_cli().await.map(|_| ()).map_err(|err| format!("Antigravity's CLI could not be installed in this sandbox: {err}"))
            },
        )
        .await
}

/// Why a turn of `harness` cannot run on a sandbox server, signed in as
/// `auth` says, where it cannot: it would run on a sign-in of its own kept
/// on the machine, and a sandbox holds none. A turn through the gateway
/// (its settings name the gateway's address or the thread's token: reached
/// through the sandbox's tunnel), or on an account the hub grants
/// (`grant`, or one the node holds already, `held_grant`), runs. One whose
/// settings (as the hub sent them) never point it at the gateway and that is
/// granted no account (a custom harness on a sign-in of its own, or a Muse
/// Code row from before its API route), or one on its own account with no
/// grant, does not: said at once
/// ([`pill_proto::api::sandbox_unfit_text`], in the words the hub's
/// `places.targets` says it in), never a late failure of its sign-in. One
/// whose settings never route it through Pill and that has no account kind
/// (a harness added later, on a sign-in of its own) is told it runs only
/// where it is signed in, never to connect what cannot help it.
pub fn sandbox_refusal(settings: &pill_proto::wire::Settings, harness: &str, auth: Option<&pill_proto::wire::TurnAuth>, held_grant: bool) -> Option<String> {
    use pill_proto::api::{sandbox_unfit_text, SandboxUnfitReason};
    use pill_proto::wire::TurnAuth;
    let table = crate::settings::for_harness(settings, harness);
    let reaches = table.is_some_and(crate::settings::names_gateway);
    let unfit = |needs_account: bool| sandbox_unfit_text(harness, SandboxUnfitReason::of(harness, reaches, needs_account));
    match auth {
        Some(TurnAuth::Account { grant: Some(_) }) => None,
        Some(TurnAuth::Account { grant: None }) => (!held_grant).then(|| unfit(pill_proto::api::harness_kind(harness).account.is_some())),
        // A harness the hub sent no settings for is one it does not run
        // (a test's stand-in, the engine's own): left to run as it is.
        Some(TurnAuth::Api) | None => table.filter(|_| !reaches).map(|_| unfit(false)),
    }
}

pub const INSTALL_USAGE: &str = "pill-node install-harness <antigravity|claude-code|codex|codex-security|opencode|pi|muse> [--dir <folder>] [--version <version>]: installs a shipped harness at its pinned build, its digest checked before it is kept. `install-harness antigravity` installs Antigravity's ACP server and its CLI into the adapters folder (default: ${PILL_NODE_DATA:-$HOME/.pill/node}/engine/adapters, or ZERON_ADAPTERS_DIR); every other harness goes into the harnesses folder (default: ${PILL_NODE_DATA:-$HOME/.pill/node}/engine/harnesses, or PILL_HARNESSES_DIR), its command in <folder>/bin. --version names another build of an npm harness, checked against the registry's digest. Writes nothing else";

/// What `pill-node install-harness` was asked.
#[derive(Debug, PartialEq)]
pub struct InstallArgs {
    pub harness: String,
    pub dir: Option<std::path::PathBuf>,
    pub version: Option<String>,
}

/// The arguments after `install-harness`. None: help was asked for.
pub fn install_args(args: impl IntoIterator<Item = String>) -> anyhow::Result<Option<InstallArgs>> {
    let mut harness = None;
    let mut dir = None;
    let mut version = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--dir" => dir = Some(args.next().filter(|d| !d.trim().is_empty()).ok_or_else(|| anyhow::anyhow!("--dir needs a folder: {INSTALL_USAGE}"))?.into()),
            "--version" => version = Some(crate::harness_install::checked_version(&args.next().ok_or_else(|| anyhow::anyhow!("--version needs a version: {INSTALL_USAGE}"))?).map_err(|err| anyhow::anyhow!("pill-node install-harness: {err}"))?),
            other if other.starts_with('-') => anyhow::bail!("pill-node install-harness: unknown option {other}: {INSTALL_USAGE}"),
            other if harness.is_none() => harness = Some(other.to_owned()),
            other => anyhow::bail!("pill-node install-harness: one harness at a time, not also {other}: {INSTALL_USAGE}"),
        }
    }
    let harness = harness.ok_or_else(|| anyhow::anyhow!("pill-node install-harness: which harness? {INSTALL_USAGE}"))?;
    let id = pill_proto::api::harness_id(&harness);
    anyhow::ensure!(crate::harness_install::SHIPPED.contains(&id.as_str()), "pill-node install-harness: {harness} is not a harness pill-node installs: {INSTALL_USAGE}");
    anyhow::ensure!(id != "antigravity" || version.is_none(), "pill-node install-harness: antigravity installs its pinned build alone (no --version)");
    Ok(Some(InstallArgs { harness: id, dir, version }))
}

/// The person's home as `var` says it: `HOME`, else on Windows, which sets
/// none, `USERPROFILE`.
fn home_of(var: &impl Fn(&str) -> Option<String>) -> Option<String> {
    var("HOME").or_else(|| if cfg!(windows) { var("USERPROFILE") } else { None })
}

/// The adapters folder `install-harness` writes to: `--dir`, else
/// `ZERON_ADAPTERS_DIR`, else the one a sandbox server on this user's
/// default folder reads ([`adapters_dir`]).
pub fn install_dir(dir: Option<&std::path::Path>, var: impl Fn(&str) -> Option<String>) -> anyhow::Result<std::path::PathBuf> {
    if let Some(dir) = dir {
        return Ok(dir.to_owned());
    }
    if let Some(dir) = var("ZERON_ADAPTERS_DIR") {
        return Ok(dir.into());
    }
    let data = match var("PILL_NODE_DATA") {
        Some(data) => std::path::PathBuf::from(data),
        None => std::path::Path::new(&home_of(&var).ok_or_else(|| anyhow::anyhow!("pill-node install-harness: neither --dir, ZERON_ADAPTERS_DIR, PILL_NODE_DATA nor HOME is set"))?).join(".pill").join("node"),
    };
    Ok(adapters_dir(&data))
}

/// The harnesses folder `install-harness <cli harness>` writes to: `--dir`,
/// else `PILL_HARNESSES_DIR`, else the one a node on this user's default
/// folder reads ([`crate::harness_install::harnesses_dir`]).
pub fn install_harnesses_dir(dir: Option<&std::path::Path>, var: impl Fn(&str) -> Option<String>) -> anyhow::Result<std::path::PathBuf> {
    if let Some(dir) = dir {
        return Ok(dir.to_owned());
    }
    if let Some(dir) = var(crate::harness_install::HARNESSES_DIR_VAR) {
        return Ok(dir.into());
    }
    let data = match var("PILL_NODE_DATA") {
        Some(data) => std::path::PathBuf::from(data),
        None => std::path::Path::new(&home_of(&var).ok_or_else(|| anyhow::anyhow!("pill-node install-harness: neither --dir, PILL_HARNESSES_DIR, PILL_NODE_DATA nor HOME is set"))?).join(".pill").join("node"),
    };
    Ok(crate::harness_install::harnesses_dir_with(&data, |_| None))
}

/// `pill-node install-harness <claude-code|codex|codex-security|opencode|pi|muse>`:
/// the harness's pinned build (or `--version`'s), verified, in the
/// harnesses folder, after what a provider's image holds is linked in.
fn install_managed_cli(asked: InstallArgs) -> anyhow::Result<()> {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
    let dir = install_harnesses_dir(asked.dir.as_deref(), var)?;
    let system = crate::harness_install::system_harnesses_dir();
    let done = crate::harness_install::install(&asked.harness, &dir, asked.version.as_deref(), Some(&system)).map_err(|err| anyhow::anyhow!("pill-node install-harness: {} was not installed: {err:#}", asked.harness))?;
    let how = if done.fetched { "installed" } else { "already installed" };
    println!("{} {} {how} in {} ({}); its command: {}", done.harness, done.version, done.folder.display(), done.digest, done.wrapper.display());
    Ok(())
}

/// `pill-node install-harness antigravity [--dir <path>]`: Antigravity's
/// ACP server installed into the adapters folder (its pinned archive,
/// digest checked; nothing when it is there), then its CLI (a failure there
/// is said, and the first gateway turn fetches it). Nothing of a node is
/// made: no id, no key, no store; only the adapters folder is written.
/// Exits 0 once the server is installed.
pub fn install_harness_cli(args: impl IntoIterator<Item = String>) -> anyhow::Result<()> {
    let Some(asked) = install_args(args)? else {
        println!("{INSTALL_USAGE}");
        return Ok(());
    };
    if asked.harness != "antigravity" {
        return install_managed_cli(asked);
    }
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.trim().is_empty());
    let dir = install_dir(asked.dir.as_deref(), var)?;
    std::fs::create_dir_all(&dir).map_err(|err| anyhow::anyhow!("pill-node install-harness: cannot make {}: {err}", dir.display()))?;
    // What the image holds already is linked, not fetched again.
    if let Some(system) = system_adapters_from_env().filter(|system| *system != dir) {
        let linked = link_system_adapters(&system, &dir);
        if !linked.is_empty() {
            println!("linked from {}: {}", system.display(), linked.join(", "));
        }
    }
    // SAFETY: called from `main` before any runtime or other thread starts.
    unsafe {
        std::env::set_var("ZERON_ADAPTERS_DIR", &dir);
        // An override would make the harness skip what it installs.
        std::env::remove_var("ANTIGRAVITY_ACP_EXECUTABLE");
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        zeron_harness::acp::install_harness(zeron_proto::HarnessId::Antigravity).await.map_err(|err| anyhow::anyhow!("pill-node install-harness: Antigravity was not installed: {err}"))?;
        let (installed, pinned) = zeron_harness::acp::managed_antigravity_versions();
        println!("antigravity-acp {} installed in {}", installed.or(pinned.map(str::to_owned)).unwrap_or_default(), dir.display());
        // The install above fetched the CLI too, at best: said, never fetched again.
        match zeron_harness::acp::installed_antigravity_cli() {
            Some(cli) => println!("antigravity-cli {} installed at {}", zeron_harness::acp::pinned_antigravity_cli_version().unwrap_or_default(), cli.display()),
            None => eprintln!("pill-node install-harness: warning: Antigravity's CLI (for turns through the gateway) was not installed; the first such turn fetches it"),
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use futures::FutureExt as _;

    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        move |name| pairs.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
    }

    fn addr(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn the_listen_address_and_the_secrets_place_are_read() {
        let (listen, from) = parse(args(&[]), vars(&[("PILL_SANDBOX_SECRET", "x")])).unwrap();
        assert_eq!(listen, addr(DEFAULT_LISTEN));
        assert_eq!(from, SecretFrom::Env);
        let (listen, from) = parse(args(&["--listen", "127.0.0.1:5000", "--secret-file", "/s"]), vars(&[("PILL_SANDBOX_SECRET", "x")])).unwrap();
        assert_eq!(listen, addr("127.0.0.1:5000"));
        assert_eq!(from, SecretFrom::File("/s".into()), "a file wins over the variable");
        let (listen, from) = parse(args(&[]), vars(&[("PILL_SANDBOX_LISTEN", "127.0.0.1:6000"), ("PILL_SANDBOX_SECRET_FILE", "/f")])).unwrap();
        assert_eq!((listen, from), (addr("127.0.0.1:6000"), SecretFrom::File("/f".into())));
        assert!(parse(args(&[]), vars(&[])).is_err(), "no secret, no start");
        assert!(parse(args(&["--listen"]), vars(&[("PILL_SANDBOX_SECRET", "x")])).is_err());
        assert!(parse(args(&["--listen", "nowhere"]), vars(&[("PILL_SANDBOX_SECRET", "x")])).is_err());
        assert!(parse(args(&["--bogus"]), vars(&[("PILL_SANDBOX_SECRET", "x")])).is_err());
    }

    /// A port held when the server starts (a connection to it from itself
    /// waiting out TIME_WAIT, here a listener let go) is tried again until
    /// free, and the server then says where it listens; held past the
    /// time given, the start fails saying why.
    #[tokio::test]
    async fn a_port_held_as_it_starts_is_tried_again_and_its_ready_file_says_where() {
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let listen = held.local_addr().unwrap();
        let let_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(held);
        });
        let dir = scratch("ready");
        std::fs::create_dir_all(&dir).unwrap();
        let ready = dir.join("sandbox-server.ready");
        let secret = Secret::new("0123456789abcdef0123").unwrap();
        let started = std::time::Instant::now();
        let server = Server::bind(Options { listen, secret, ready_file: Some(ready.clone()), early: None }).await.expect("bound once the port was let go");
        assert!(started.elapsed() >= Duration::from_millis(300), "it waited for the port: {:?}", started.elapsed());
        assert_eq!(server.local_addr().unwrap(), listen);
        assert_eq!(std::fs::read_to_string(&ready).unwrap().trim(), listen.to_string());
        let_go.join().unwrap();

        // Held all along: fails once the time given passes, saying why.
        let started = std::time::Instant::now();
        let err = bind_retrying(listen, Duration::from_millis(500)).await.unwrap_err().to_string();
        assert!(err.contains("cannot listen on") && err.contains(&listen.to_string()), "{err}");
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        drop(server);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A port taken early holds the dials made before the server is: they
    /// are answered once it serves. One that is busy is left to the wait.
    #[tokio::test]
    async fn a_dial_made_before_the_server_is_up_is_answered_not_refused() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let options = |listen| Options { listen, secret: Secret::new("0123456789abcdef0123").unwrap(), ready_file: None, early: None };
        let mut busy = options(held.local_addr().unwrap());
        busy.listen_early();
        assert!(busy.early.is_none(), "a busy port is left to `bind`");

        let mut early = options(addr("127.0.0.1:0"));
        early.listen_early();
        let at = early.early.as_ref().expect("a free port is taken at once").local_addr().unwrap();
        let mut hub = tokio::net::TcpStream::connect(at).await.expect("nothing serves yet, and the dial is not refused");
        hub.write_all(b"GET /healthz HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n").await.unwrap();

        let server = Server::bind(early).await.unwrap();
        assert_eq!(server.local_addr().unwrap(), at);
        let serving = server.start();
        let mut said = String::new();
        tokio::time::timeout(Duration::from_secs(5), hub.read_to_string(&mut said)).await.expect("answered with no node yet").unwrap();
        assert!(said.starts_with("HTTP/1.1 200"), "{said}");
        serving.task.abort();
    }

    /// While the node starts, a hub with the secret is held with no answer,
    /// and everything that needs no node is answered at once. A start given
    /// up lets the hub go with a refusal.
    #[tokio::test]
    async fn a_hub_is_held_until_the_node_is_ready_and_nothing_else_is() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        async fn ask(at: SocketAddr, secret: &str, upgrade: &str) -> tokio::net::TcpStream {
            let mut stream = tokio::net::TcpStream::connect(at).await.unwrap();
            stream.write_all(format!("GET /ws HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {secret}\r\n{upgrade}\r\n").as_bytes()).await.unwrap();
            stream
        }
        async fn status(stream: &mut tokio::net::TcpStream) -> String {
            let mut head = [0; 12];
            tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut head)).await.expect("answered").unwrap();
            String::from_utf8_lossy(&head[9..]).into_owned()
        }
        const SECRET: &str = "0123456789abcdef0123";
        const UPGRADE: &str = "connection: upgrade\r\nupgrade: websocket\r\nsec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n";

        let server = Server::bind(Options { listen: addr("127.0.0.1:0"), secret: Secret::new(SECRET).unwrap(), ready_file: None, early: None }).await.unwrap();
        let at = server.local_addr().unwrap();
        let Serving { task, give } = server.start();

        let mut hub = ask(at, SECRET, UPGRADE).await;
        assert_eq!(status(&mut ask(at, "not-the-secret-at-all", UPGRADE).await).await, "401");
        assert_eq!(status(&mut ask(at, SECRET, "").await).await, "400");
        let mut byte = [0; 1];
        assert!(tokio::time::timeout(Duration::from_millis(300), hub.read(&mut byte)).await.is_err(), "held, neither answered nor closed");
        drop(give);
        assert_eq!(status(&mut hub).await, "503");
        task.abort();
    }

    /// A hub that goes away while it is held takes its wait with it: nothing
    /// of it is left waiting for the node, and the next hub is held as it was.
    #[tokio::test]
    async fn a_held_hub_that_goes_away_leaves_no_wait_behind() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        // A connection holds a receiver of the node, and so does the request
        // on it that waits for the node: until it is answered or let go.
        const HELD: usize = 2;
        const SECRET: &str = "0123456789abcdef0123";
        let server = Server::bind(Options { listen: addr("127.0.0.1:0"), secret: Secret::new(SECRET).unwrap(), ready_file: None, early: None }).await.unwrap();
        let at = server.local_addr().unwrap();
        let Serving { task, give } = server.start();
        let ask = || async {
            let mut hub = tokio::net::TcpStream::connect(at).await.unwrap();
            let asked = format!("GET /ws HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {SECRET}\r\nconnection: upgrade\r\nupgrade: websocket\r\nsec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n");
            hub.write_all(asked.as_bytes()).await.unwrap();
            hub
        };
        // Waited for, however long this machine takes: the limit is only for
        // a count that never comes.
        let idle = give.receiver_count();
        let holds = async |hubs: usize| {
            tokio::time::timeout(Duration::from_secs(60), async {
                while give.receiver_count() != idle + hubs * HELD {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("{} receivers beside the server's {idle}, not {hubs} hubs held", give.receiver_count() - idle));
        };
        let (first, second, mut kept) = (ask().await, ask().await, ask().await);
        holds(3).await;
        drop((first, second));
        holds(1).await;
        let next = ask().await;
        holds(2).await;
        drop(next);
        holds(1).await;
        assert!(!task.is_finished());
        // The one that stayed was held all along: only now is it answered.
        drop(give);
        let mut head = [0; 12];
        tokio::time::timeout(Duration::from_secs(60), kept.read_exact(&mut head)).await.expect("answered").unwrap();
        assert_eq!(&head, b"HTTP/1.1 503");
        task.abort();
    }

    /// The start is said once, by the first hello alone.
    #[test]
    fn a_start_is_said_once() {
        let boot = BootTimes::new();
        boot.took(BootStep::Store, Duration::from_millis(12));
        boot.took(BootStep::Engine, Duration::from_millis(340));
        boot.took(BootStep::Proxy, Duration::from_millis(5));
        boot.serve_ready();
        let kept = |slot: &AtomicU64| slot.load(Ordering::Acquire);
        assert_eq!((kept(&boot.store), kept(&boot.engine), kept(&boot.proxy)), (12, 340, 5));
        assert!(boot.hello_sent(Duration::from_millis(3)));
        assert!(!boot.hello_sent(Duration::from_millis(3)), "a later session's hello is no start");
    }

    /// A new sandbox's engine finds its update checks off for every harness;
    /// policies already kept stay as they are.
    #[test]
    fn a_new_sandboxs_engine_starts_with_its_update_checks_off() {
        let dir = std::env::temp_dir().join(format!("pill-sandbox-update-checks-{}", uuid::Uuid::new_v4()));
        let engine = dir.join("engine");
        no_update_checks(&engine);
        let kept = engine.join(UPDATE_POLICIES);
        let policies: serde_json::Value = serde_json::from_slice(&std::fs::read(&kept).unwrap()).unwrap();
        for harness in zeron_proto::HarnessId::ALL {
            assert_eq!(policies["policies"][harness.as_str()], "off", "{}", harness.as_str());
        }
        std::fs::write(&kept, r#"{"policies":{"codex":"notify"}}"#).unwrap();
        no_update_checks(&engine);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), r#"{"policies":{"codex":"notify"}}"#);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Every connection the server takes has its unsent bytes capped, and one
    /// whose other end is gone before it is taken stops nothing: the next is
    /// taken, set up and carries bytes both ways.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    async fn every_connection_taken_has_its_unsent_bytes_capped() {
        use std::os::fd::AsRawFd as _;
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        fn unsent_max(stream: &tokio::net::TcpStream) -> libc::c_int {
            let (mut value, mut len): (libc::c_int, _) = (0, size_of::<libc::c_int>() as libc::socklen_t);
            // SAFETY: an open socket, and a `c_int` with its length to write to.
            let got = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::IPPROTO_TCP, TCP_NOTSENT_LOWAT, (&raw mut value).cast(), &raw mut len) };
            assert_eq!(got, 0, "{}", std::io::Error::last_os_error());
            value
        }

        let secret = Secret::new("0123456789abcdef0123").unwrap();
        let server = Server::bind(Options { listen: addr("127.0.0.1:0"), secret, ready_file: None, early: None }).await.unwrap();
        let at = server.local_addr().unwrap();

        // Reset while it waits to be taken. Linux hands it over all the same;
        // elsewhere the accept or the option may fail, which `serve` outlives.
        let gone = tokio::net::TcpStream::connect(at).await.unwrap();
        socket2::SockRef::from(&gone).set_linger(Some(Duration::ZERO)).unwrap();
        drop(gone);
        let taken = tokio::time::timeout(Duration::from_secs(5), server.accept()).await.expect("answered at once");
        #[cfg(target_os = "linux")]
        taken.expect("a connection already reset is taken");
        #[cfg(not(target_os = "linux"))]
        drop(taken);

        for _ in 0..2 {
            let mut hub = tokio::net::TcpStream::connect(at).await.unwrap();
            assert_ne!(unsent_max(&hub), UNSENT_MAX, "the kernel's own default is another");
            let mut taken = tokio::time::timeout(Duration::from_secs(5), server.accept()).await.expect("taken").unwrap();
            assert_eq!(unsent_max(&taken), UNSENT_MAX);
            assert!(taken.nodelay().unwrap());
            let mut got = [0; 4];
            hub.write_all(b"ping").await.unwrap();
            taken.read_exact(&mut got).await.unwrap();
            taken.write_all(b"pong").await.unwrap();
            hub.read_exact(&mut got).await.unwrap();
            assert_eq!(&got, b"pong");
        }
    }

    #[test]
    fn a_secret_is_long_enough_never_printed_and_compared_whole() {
        assert!(Secret::new("").is_err());
        assert!(Secret::new("short").is_err());
        assert!(Secret::new("has a space in it ok").is_err());
        let secret = Secret::new("  0123456789abcdef0123  \n").unwrap();
        assert!(secret.matches(b"0123456789abcdef0123"));
        assert!(!secret.matches(b"0123456789abcdef012"));
        assert!(!secret.matches(b"0123456789abcdef01234"));
        assert!(!secret.matches(b""));
        assert_eq!(format!("{secret:?}"), "Secret(…)");
        let options = Options { listen: addr(DEFAULT_LISTEN), secret, ready_file: None, early: None };
        assert!(!format!("{options:?}").contains("0123456789"));
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-sandbox-harness-{name}-{}-{}", std::process::id(), crate::node::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn put(path: &std::path::Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    /// An image's installs are linked into the node's own adapters folder,
    /// each as a folder of the node's (marker copied, files linked), made
    /// aside and renamed into place; one with no marker, one others may
    /// write and one the node has already are left; a second look links
    /// nothing; the image is never written.
    #[cfg(unix)]
    #[test]
    fn an_images_adapters_are_linked_into_the_nodes_own_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("link");
        let (system, root) = (dir.join("opt/adapters"), dir.join("data/engine/adapters"));
        let acp = system.join("antigravity-acp/1.3.0");
        put(&acp.join("agy_acp_server.par"), "server");
        put(&acp.join("localharness_external"), "harness");
        put(&acp.join(INSTALL_MARKER), "a1928d59\n");
        let cli = system.join("antigravity-cli/1.5.25");
        put(&cli.join("antigravity"), "cli");
        put(&cli.join(INSTALL_MARKER), "b14aeb6b\n");
        // Half-installed (no marker), open to others, and one the node has.
        put(&system.join("antigravity-acp/9.9.9/agy_acp_server.par"), "half");
        let open = system.join("antigravity-acp/1.1.1");
        put(&open.join("agy_acp_server.par"), "open");
        put(&open.join(INSTALL_MARKER), "x\n");
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
        put(&system.join("antigravity-acp/1.2.1/agy_acp_server.par"), "image's");
        put(&system.join("antigravity-acp/1.2.1").join(INSTALL_MARKER), "image\n");
        put(&root.join("antigravity-acp/1.2.1/agy_acp_server.par"), "node's own");
        put(&root.join("antigravity-acp/1.2.1").join(INSTALL_MARKER), "own\n");
        // Something else in the image is not the node's to take.
        put(&system.join("other/1.0.0").join(INSTALL_MARKER), "x\n");
        for path in [&acp, &cli] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o555)).unwrap();
        }

        let mut linked = link_system_adapters(&system, &root);
        linked.sort();
        assert_eq!(linked, vec!["antigravity-acp/1.3.0".to_owned(), "antigravity-cli/1.5.25".to_owned()]);
        let made = root.join("antigravity-acp/1.3.0");
        assert!(std::fs::symlink_metadata(&made).unwrap().file_type().is_dir(), "a folder of the node's own, never a link to the image's");
        for name in ["agy_acp_server.par", "localharness_external"] {
            let entry = made.join(name);
            assert!(std::fs::symlink_metadata(&entry).unwrap().file_type().is_symlink(), "{name}");
            assert_eq!(std::fs::read_link(&entry).unwrap(), acp.join(name));
            assert!(entry.is_file());
        }
        let marker = made.join(INSTALL_MARKER);
        assert!(std::fs::symlink_metadata(&marker).unwrap().file_type().is_file(), "the marker is copied, never linked");
        assert_eq!(std::fs::read_to_string(marker).unwrap(), "a1928d59\n");
        assert_eq!(std::fs::read_link(root.join("antigravity-cli/1.5.25/antigravity")).unwrap(), cli.join("antigravity"));
        assert_eq!(std::fs::read_to_string(root.join("antigravity-acp/1.2.1/agy_acp_server.par")).unwrap(), "node's own", "the node's own install is left as it is");
        for gone in ["antigravity-acp/9.9.9", "antigravity-acp/1.1.1", "other"] {
            assert!(!root.join(gone).exists(), "{gone}");
        }
        let left: Vec<String> = std::fs::read_dir(root.join("antigravity-acp")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.starts_with('.')).collect();
        assert!(left.is_empty(), "nothing made aside is left: {left:?}");
        // Again: nothing to do; the image is as it was.
        assert!(link_system_adapters(&system, &root).is_empty());
        assert_eq!(std::fs::read_dir(&acp).unwrap().count(), 3);
        // No image folder at all: nothing, and no error.
        assert!(link_system_adapters(&dir.join("nowhere"), &root).is_empty());
        for path in [&acp, &cli, &open] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_image_is_looked_at_only_where_nothing_names_the_server_or_the_folder() {
        assert!(system_adapters_wanted(&vars(&[])));
        assert!(!system_adapters_wanted(&vars(&[("ANTIGRAVITY_ACP_EXECUTABLE", "/x/agy")])));
        assert!(!system_adapters_wanted(&vars(&[("ZERON_ADAPTERS_DIR", "/x")])));
        assert_eq!(adapters_dir(std::path::Path::new("/h/.pill/node")), std::path::PathBuf::from("/h/.pill/node/engine/adapters"));
    }

    /// Turns that need the harness at once install it once; an install that
    /// fails is said to the turn and keeps nothing: the next turn tries
    /// again and installs it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_install_at_a_time_and_a_failed_one_is_tried_again() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let installs = Arc::new(HarnessInstalls::default());
        let (there, runs, fail) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(true)));
        let turn = |installs: Arc<HarnessInstalls>, there: Arc<AtomicBool>, runs: Arc<AtomicUsize>, fail: Arc<AtomicBool>| async move {
            let look = there.clone();
            installs
                .ensure(
                    "antigravity",
                    move || {
                        let look = look.clone();
                        async move { look.load(Ordering::SeqCst) }
                    },
                    || async move {
                        runs.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        if fail.load(Ordering::SeqCst) {
                            return Err("offline".to_owned());
                        }
                        there.store(true, Ordering::SeqCst);
                        Ok(())
                    },
                )
                .await
        };
        // The first fails; nothing is kept of it.
        assert_eq!(turn(installs.clone(), there.clone(), runs.clone(), fail.clone()).await, Err("offline".to_owned()));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        // Eight turns at once, the network back: one install, every turn on.
        fail.store(false, Ordering::SeqCst);
        let all: Vec<_> = (0..8).map(|_| tokio::spawn(turn(installs.clone(), there.clone(), runs.clone(), fail.clone()))).collect();
        let mut installed = 0;
        for one in all {
            if one.await.unwrap().unwrap() {
                installed += 1;
            }
        }
        assert_eq!(installed, 1, "one turn installed it, the rest found it done");
        assert_eq!(runs.load(Ordering::SeqCst), 2, "tried again once, never twice at once");
        // Installed: nothing is done.
        assert_eq!(turn(installs.clone(), there.clone(), runs.clone(), fail.clone()).await, Ok(false));
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    /// Places in line are had in the order they were taken, though the last
    /// is awaited first and the task that took them had no budget left.
    #[tokio::test]
    async fn places_in_line_are_had_in_the_order_they_were_taken() {
        let installs = HarnessInstalls::default();
        let first = installs.line_up("codex");
        assert!(!first.waited);
        let first = first.turn.await;
        std::future::poll_fn(|cx| {
            while std::pin::pin!(tokio::task::coop::consume_budget()).poll(cx).is_ready() {}
            std::task::Poll::Ready(())
        })
        .await;
        assert!(!tokio::task::coop::has_budget_remaining());
        let places: Vec<_> = (0..4).map(|n| (n, installs.line_up("codex"))).collect();
        assert!(installs.line_up("pi").turn.now_or_never().is_some(), "another harness's line is its own");
        let had = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut tasks = Vec::new();
        for (n, place) in places.into_iter().rev() {
            assert!(place.waited);
            let had = had.clone();
            tasks.push(tokio::spawn(async move {
                let _one = place.turn.await;
                had.lock().unwrap().push(n);
                tokio::task::yield_now().await;
            }));
            // Awaited, and waiting, before the one taken ahead of it.
            tokio::task::yield_now().await;
        }
        // One given up holds up nobody behind it.
        drop(installs.line_up("codex"));
        let last = installs.line_up("codex");
        drop(first);
        tokio::time::timeout(Duration::from_secs(5), last.turn).await.expect("the last has its turn");
        for task in tasks {
            task.await.unwrap();
        }
        assert_eq!(*had.lock().unwrap(), [0, 1, 2, 3]);
    }

    /// Another harness's install never waits for this one's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn each_harness_installs_apart() {
        let installs = Arc::new(HarnessInstalls::default());
        assert!(Arc::ptr_eq(&installs.of("antigravity"), &installs.of("agy")), "one lock for one harness, whatever it is called");
        let slow = installs.of("antigravity");
        let held = slow.lock().await;
        let other = installs.clone();
        let codex = tokio::time::timeout(Duration::from_secs(2), async move { other.ensure("codex", || async { false }, || async { Ok(()) }).await }).await;
        assert_eq!(codex.expect("codex never waits on Antigravity's install"), Ok(true));
        let waiting = installs.clone();
        let agy = tokio::spawn(async move { waiting.ensure("antigravity", || async { false }, || async { Ok(()) }).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!agy.is_finished(), "a second install of the same harness waits");
        drop(held);
        assert_eq!(agy.await.unwrap(), Ok(true));
    }

    /// Who runs in a sandbox: a turn through the gateway (its settings name
    /// it: Muse Code's too, over OpenAI's Responses API) or on an account the
    /// hub grants. One on a sign-in of its own (any harness whose settings
    /// never name the gateway, or none at all; one on its own account with no
    /// grant) is refused at once, saying why and what to do.
    #[test]
    fn a_harness_on_a_sign_in_of_its_own_is_refused_in_a_sandbox() {
        use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant, HarnessSettings, Settings, TurnAuth};
        // A shipped harness's defaults, as far as reaching the gateway goes:
        // its variables and its files' words.
        let shipped = |name: &str| -> HarnessSettings {
            let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../harnesses/{name}.json"))).unwrap();
            let table: serde_json::Value = serde_json::from_str(&text).unwrap();
            let env = table["env"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned())).collect();
            let files = table["files"].as_array().into_iter().flatten().map(|f| pill_proto::wire::SettingsFile { path: f["path"].as_str().unwrap_or_default().to_owned(), body: f["body"].as_str().unwrap_or_default().to_owned() }).collect();
            HarnessSettings { harness: name.to_owned(), env, files, ..HarnessSettings::default() }
        };
        let names = ["claude-code", "codex", "codex-security", "antigravity", "pi", "opencode", "muse"];
        let settings = Settings { address: Some("http://127.0.0.1:1".into()), harnesses: names.iter().map(|name| shipped(name)).collect(), ..Settings::default() };
        let grant = HarnessGrant { harness: "codex".into(), account: "a".into(), version: 1, expires_at: None, files: vec![GrantFile { path: "{home}/auth.json".into(), write: GrantWrite::Whole { body: "{}".into() } }], revoked: false };
        for name in names {
            let api = sandbox_refusal(&settings, name, Some(&TurnAuth::Api), false);
            assert_eq!(api, None, "{name} reaches the gateway, through the sandbox's tunnel");
            assert_eq!(sandbox_refusal(&settings, name, None, false), None, "{name}: an older hub's turn is taken as on API");
            assert_eq!(sandbox_refusal(&settings, name, Some(&TurnAuth::Account { grant: Some(grant.clone()) }), false), None, "{name}: granted an account");
            assert!(sandbox_refusal(&settings, name, Some(&TurnAuth::Account { grant: None }), false).is_some(), "{name}: on its own sign-in, which a sandbox has none of");
            assert_eq!(sandbox_refusal(&settings, name, Some(&TurnAuth::Account { grant: None }), true), None, "{name}: on a grant the node holds");
        }
        // Each why in the member's words: an account harness with no grant from Pill is told how to get one.
        assert_eq!(
            sandbox_refusal(&settings, "claude-code", Some(&TurnAuth::Account { grant: None }), false).unwrap(),
            "Claude can't run in a cloud sandbox without a Pill sign-in. Sign it in under Settings → Harnesses, connect an API provider or pill-router, or run this thread on a computer where it's signed in."
        );
        // One added later whose settings never route it through Pill, with
        // no account kind: it runs only where it is signed in, and is never
        // told to connect an API provider or pill-router, which cannot help.
        let local_only = Settings { harnesses: vec![HarnessSettings { harness: "hermes".into(), ..HarnessSettings::default() }], ..Settings::default() };
        for auth in [Some(TurnAuth::Api), None, Some(TurnAuth::Account { grant: None })] {
            let why = sandbox_refusal(&local_only, "hermes", auth.as_ref(), false).unwrap();
            assert_eq!(why, "hermes can't run in a cloud sandbox because it uses a sign-in on your computer. Run this thread on a computer where hermes is signed in.", "{auth:?}");
            assert!(!why.contains("API provider") && !why.contains("pill-router"), "{why}");
        }
        // An account harness whose settings were made never to route it
        // through Pill can be routed there again: it is told how.
        let mut unrouted = shipped("codex");
        unrouted.env.clear();
        unrouted.files.clear();
        let unrouted = Settings { harnesses: vec![unrouted], ..Settings::default() };
        assert_eq!(
            sandbox_refusal(&unrouted, "codex", Some(&TurnAuth::Api), false).unwrap(),
            "ChatGPT can't run in a cloud sandbox because it uses a sign-in on your computer. Run this thread on a computer where it's signed in, or connect it to an API provider or pill-router."
        );
        // A harness the hub sent no settings for (a stand-in, the engine's own) is left to run.
        assert_eq!(sandbox_refusal(&settings, "mock", Some(&TurnAuth::Api), false), None);
        // One the hub runs whose row has no settings at all (a Muse Code row
        // from before its API route) is refused, saying why.
        let bare = Settings { harnesses: vec![HarnessSettings { harness: "muse".into(), ..HarnessSettings::default() }], ..Settings::default() };
        let why = sandbox_refusal(&bare, "muse", Some(&TurnAuth::Api), false).expect("no settings name the gateway");
        assert_eq!(why, "Muse can't run in a cloud sandbox because it uses a sign-in on your computer. Run this thread on a computer where it's signed in, or connect it to an API provider or pill-router.");
        assert!(!why.contains('`'), "no raw names: {why}");
        // One added later whose settings point it at the gateway runs.
        let mut added = shipped("muse");
        added.harness = "later".into();
        added.env.insert("LATER_BASE_URL".into(), "{address}/v1".into());
        let settings = Settings { harnesses: vec![added], ..settings };
        assert_eq!(sandbox_refusal(&settings, "later", Some(&TurnAuth::Api), false), None);
    }

    /// OpenCode on its own account in a sandbox: a turn the hub grants it
    /// runs, one with no grant is refused (saying why) until the node holds
    /// one, and the grant is kept in the node's folder alone, OpenCode's
    /// variables on its account naming nothing of the gateway's or of the
    /// machine's own home.
    #[test]
    fn opencode_runs_in_a_sandbox_on_the_hubs_grant_alone() {
        use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant, HarnessSettings, Settings, TurnAuth};
        let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/opencode.json")).unwrap();
        let mut table: HarnessSettings = serde_json::from_str(&text).unwrap();
        assert!(table.account.is_some(), "OpenCode says what changes on its own account");
        let dir = std::env::temp_dir().join(format!("pill-sandbox-opencode-{}", uuid::Uuid::new_v4()));
        // Not installed here yet: the grant is kept all the same.
        table.setup.as_mut().unwrap().command = dir.join("bin/opencode").to_string_lossy().into_owned();
        let settings = Settings { address: Some("http://127.0.0.1:1".into()), harnesses: vec![table.clone()], ..Settings::default() };
        let paths = crate::harness_tools::Paths::with_home(&dir.join("node"), dir.join("realhome"));
        let staging = format!(
            "{}\n",
            serde_json::json!({ "schema_version": 1, "id": "cred_pill_hub_go_v1", "account": "go", "version": 1, "integrationID": "opencode", "methodID": "device", "access": "oc-tok", "expires": 1_799_879_743_589u64 })
        );
        let grant = HarnessGrant {
            harness: "opencode".into(),
            account: "OpenCode Go".into(),
            version: 1,
            expires_at: None,
            files: vec![GrantFile { path: "{home}/xdg/state/pill-opencode-grant.json".into(), write: GrantWrite::Whole { body: staging } }],
            revoked: false,
        };
        let held = || crate::grants::account_name(&paths, "opencode").is_some();
        assert_eq!(sandbox_refusal(&settings, "opencode", Some(&TurnAuth::Account { grant: Some(grant.clone()) }), held()), None, "granted an account");
        let why = sandbox_refusal(&settings, "opencode", Some(&TurnAuth::Account { grant: None }), held()).expect("no grant held: refused");
        assert!(why.starts_with("OpenCode can't run in a cloud sandbox"), "{why}");
        assert_eq!(sandbox_refusal(&settings, "opencode", Some(&TurnAuth::Api), held()), None, "through the sandbox's tunnel");
        // The hub's grant, pushed before the turn: kept in the node's folder.
        assert_eq!(crate::grants::apply(&paths, &settings, &grant), Ok(true));
        assert!(held());
        assert_eq!(sandbox_refusal(&settings, "opencode", Some(&TurnAuth::Account { grant: None }), held()), None, "on a grant the node holds");
        let kept = paths.harness_home("opencode").unwrap().join("xdg/state/pill-opencode-grant.json");
        assert!(kept.is_file() && kept.starts_with(dir.join("node")));
        assert!(!dir.join("realhome").exists(), "nothing written in the machine's own home");
        // Its turn: OpenCode not installed in the sandbox is said, never run on nothing.
        let why = crate::grants::take_turn(&paths, &settings, "opencode", Some(&TurnAuth::Account { grant: None })).unwrap_err();
        assert!(why.contains("OpenCode isn't installed"), "{why}");
        // Back through the sandbox's tunnel: the gateway's settings again.
        let mode = crate::grants::take_turn(&paths, &settings, "opencode", Some(&TurnAuth::Api)).unwrap();
        assert!(crate::settings::reaches_gateway(&table, mode));
        let env = crate::settings::env_for(&settings, &table, Some("tok"), Some("big-pickle"), mode, &paths).unwrap();
        assert_eq!(env.get("PILL_MODEL_KEY").map(String::as_str), Some("tok"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Codex Security in a cloud sandbox (Cloud Sandbox parity): through
    /// the sandbox's tunnel on an API provider or pill-router, or on the
    /// ChatGPT account the hub grants it, kept as a file in its own home in
    /// the node's folder (`homes/codex-security/auth.json`, 0600; no OS
    /// keychain), never in Codex's home or the machine's own; taken back
    /// before the sandbox sleeps, the file is gone and a turn on its account
    /// is refused until the hub grants it again on wake.
    #[test]
    #[cfg(unix)]
    fn codex_security_runs_in_a_sandbox_on_a_file_grant_taken_back_before_it_sleeps() {
        use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant, HarnessSettings, Settings, TurnAuth};
        use std::os::unix::fs::PermissionsExt;
        let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/codex-security.json")).unwrap();
        let table: HarnessSettings = serde_json::from_str(&text).unwrap();
        assert!(table.account.is_some(), "Codex Security says what changes on its own account");
        let settings = Settings { address: Some("http://127.0.0.1:1".into()), harnesses: vec![table.clone()], ..Settings::default() };
        let dir = std::env::temp_dir().join(format!("pill-sandbox-codex-security-{}", uuid::Uuid::new_v4()));
        let paths = crate::harness_tools::Paths::with_home(&dir.join("node"), dir.join("realhome"));
        let grant = |version: u64, revoked: bool| HarnessGrant {
            harness: "codex-security".into(),
            account: "ChatGPT Pro".into(),
            version,
            expires_at: None,
            files: if revoked { Vec::new() } else { vec![GrantFile { path: "{home}/auth.json".into(), write: GrantWrite::Whole { body: "{\"tokens\":{\"access_token\":\"leaf-only\"}}\n".into() } }] },
            revoked,
        };
        let held = || crate::grants::account_name(&paths, "codex-security").is_some();
        assert_eq!(sandbox_refusal(&settings, "codex-security", Some(&TurnAuth::Api), held()), None, "through the sandbox's tunnel");
        assert_eq!(sandbox_refusal(&settings, "codex-security", Some(&TurnAuth::Account { grant: Some(grant(1, false)) }), held()), None, "granted an account");
        let why = sandbox_refusal(&settings, "codex-security", Some(&TurnAuth::Account { grant: None }), held()).expect("no grant held: refused");
        assert_eq!(why, "Codex Security can't run in a cloud sandbox without a Pill sign-in. Sign it in under Settings → Harnesses, connect an API provider or pill-router, or run this thread on a computer where it's signed in.");
        // The hub's grant, pushed before the turn: a file in its own home.
        assert_eq!(crate::grants::apply(&paths, &settings, &grant(1, false)), Ok(true));
        let auth = paths.harness_home("codex-security").unwrap().join("auth.json");
        assert!(auth.is_file() && auth.starts_with(dir.join("node/homes/codex-security")), "{}", auth.display());
        assert_eq!(std::fs::metadata(&auth).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!paths.harness_home("codex").unwrap().join("auth.json").exists(), "never Codex's home");
        assert!(!dir.join("realhome").exists(), "nothing in the machine's own home");
        assert!(held());
        assert_eq!(sandbox_refusal(&settings, "codex-security", Some(&TurnAuth::Account { grant: None }), held()), None, "on the grant the node holds");
        // Before the sandbox sleeps the hub takes it back: the file is gone.
        assert_eq!(crate::grants::apply(&paths, &settings, &grant(2, true)), Ok(true));
        assert!(!auth.exists(), "no credential outlives the take-back");
        assert!(!held());
        assert!(sandbox_refusal(&settings, "codex-security", Some(&TurnAuth::Account { grant: None }), held()).is_some(), "refused until granted again");
        // On wake, granted again.
        assert_eq!(crate::grants::apply(&paths, &settings, &grant(3, false)), Ok(true));
        assert!(auth.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_harness_takes_antigravity_and_a_folder() {
        assert_eq!(install_args(args(&["antigravity"])).unwrap(), Some(InstallArgs { harness: "antigravity".into(), dir: None, version: None }));
        assert_eq!(install_args(args(&["agy", "--dir", "/base/adapters"])).unwrap(), Some(InstallArgs { harness: "antigravity".into(), dir: Some("/base/adapters".into()), version: None }));
        for (given, id) in [("claude", "claude-code"), ("codex", "codex"), ("codex-security", "codex-security"), ("opencode", "opencode"), ("pi", "pi"), ("muse", "muse")] {
            assert_eq!(install_args(args(&[given])).unwrap().unwrap().harness, id);
        }
        assert_eq!(install_args(args(&["pi", "--version", "v1.11.0"])).unwrap().unwrap().version.as_deref(), Some("1.11.0"));
        assert_eq!(install_args(args(&["--dir", "/a", "antigravity"])).unwrap().unwrap().dir, Some("/a".into()));
        assert_eq!(install_args(args(&["--help"])).unwrap(), None);
        for wrong in [&[][..], &["cursor"], &["not-a-harness"], &["antigravity", "codex"], &["antigravity", "--dir"], &["antigravity", "--dir", " "], &["antigravity", "--bogus"], &["antigravity", "--version", "1.5.2"], &["pi", "--version"], &["pi", "--version", "1;rm -rf /"], &["pi", "--version", "../x"]] {
            assert!(install_args(args(wrong)).is_err(), "{wrong:?}");
        }
        let at = |dir: Option<&str>, pairs: &[(&str, &str)]| install_dir(dir.map(std::path::Path::new), vars(pairs)).unwrap();
        assert_eq!(at(Some("/given"), &[("ZERON_ADAPTERS_DIR", "/env"), ("HOME", "/h")]), std::path::PathBuf::from("/given"));
        assert_eq!(at(None, &[("ZERON_ADAPTERS_DIR", "/env"), ("HOME", "/h")]), std::path::PathBuf::from("/env"));
        assert_eq!(at(None, &[("PILL_NODE_DATA", "/data"), ("HOME", "/h")]), std::path::PathBuf::from("/data/engine/adapters"));
        assert_eq!(at(None, &[("HOME", "/h")]), std::path::PathBuf::from("/h/.pill/node/engine/adapters"), "where a sandbox server on its default folder looks");
        assert!(install_dir(None, vars(&[])).is_err());
        let at = |dir: Option<&str>, pairs: &[(&str, &str)]| install_harnesses_dir(dir.map(std::path::Path::new), vars(pairs)).unwrap();
        assert_eq!(at(Some("/given"), &[("PILL_HARNESSES_DIR", "/env")]), std::path::PathBuf::from("/given"));
        assert_eq!(at(None, &[("PILL_HARNESSES_DIR", "/env"), ("HOME", "/h")]), std::path::PathBuf::from("/env"));
        assert_eq!(at(None, &[("PILL_NODE_DATA", "/data")]), std::path::PathBuf::from("/data/engine/harnesses"));
        assert_eq!(at(None, &[("HOME", "/h")]), std::path::PathBuf::from("/h/.pill/node/engine/harnesses"));
        assert!(install_harnesses_dir(None, vars(&[])).is_err());
    }

    /// A managed harness baked read-only into an image is linked into the
    /// node's own folder, with its command, only where its marker is this
    /// build's pinned digest and others may not write it.
    #[cfg(unix)]
    #[test]
    fn an_images_pinned_harnesses_are_linked_with_their_commands() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("link-harnesses");
        let (system, root) = (dir.join("opt/managed"), dir.join("data/engine/harnesses"));
        let pi = crate::harness_install::pin("pi").unwrap();
        let codex = crate::harness_install::pin("codex").unwrap();
        let opencode = crate::harness_install::pin("opencode").unwrap();
        let bake = |pin: &crate::harness_install::Pin, marker: &str| {
            let at = system.join(&pin.harness).join(&pin.version);
            let entry = at.join(pin.entry());
            std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
            crate::test_files::write_executable(&entry, "#!/bin/sh\necho 1\n");
            put(&at.join(crate::harness_install::INSTALL_MARKER), &format!("{marker}\n"));
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
            at
        };
        bake(pi, &pi.digest().unwrap());
        bake(codex, "sha512-not-the-pin");
        let open = bake(opencode, &opencode.digest().unwrap());
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
        let linked = link_system_harnesses(&system, &root);
        assert_eq!(linked, vec![format!("pi/{}", pi.version)]);
        let folder = root.join("pi").join(&pi.version);
        assert!(crate::harness_install::complete(&folder, pi, pi.digest().as_deref()));
        let wrapper = std::fs::read_to_string(root.join("bin/pi")).unwrap();
        assert!(wrapper.contains(&format!("# pill-harness: pi {}", pi.version)) && wrapper.contains(&folder.join(pi.entry()).display().to_string()), "{wrapper}");
        assert!(!root.join("codex").exists() && !root.join("bin/codex").exists(), "not the pinned digest");
        assert!(!root.join("opencode").exists(), "others may write it");
        // Again: nothing more, and a command the node wrote since stays.
        std::fs::write(root.join("bin/pi"), "mine").unwrap();
        assert!(link_system_harnesses(&system, &root).is_empty());
        assert_eq!(std::fs::read_to_string(root.join("bin/pi")).unwrap(), "mine");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An image's command on `PATH` and the node's own are one file, so the
    /// engine picks it with neither run; an upgrade's command, and an image's
    /// that differs or others may write, are left alone, and read, not run.
    #[cfg(unix)]
    #[test]
    fn an_images_command_is_the_nodes_own_so_no_start_compares_the_two() {
        use crate::harness_install::{pin, write_wrapper, INSTALL_MARKER};
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("share-commands");
        let (system, root, ran) = (dir.join("opt/managed"), dir.join("data/engine/harnesses"), dir.join("ran"));
        let pi = pin("pi").unwrap();
        let digest = pi.digest().unwrap();
        let mode = |path: &std::path::Path, mode: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        let bake = |root: &std::path::Path, version: &str| {
            let at = root.join("pi").join(version);
            let entry = at.join(pi.entry());
            std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
            crate::test_files::write_executable(&entry, format!("#!/bin/sh\necho ran >> '{}'\necho {version}\n", ran.display()));
            put(&at.join(INSTALL_MARKER), &digest);
            mode(&at, 0o755);
            write_wrapper(root, pi, version, &digest).unwrap()
        };
        let theirs = bake(&system, &pi.version);
        mode(&system.join("bin"), 0o755);
        let ours = root.join("bin/pi");
        let is_link = || std::fs::symlink_metadata(&ours).unwrap().is_symlink();
        let picked = || zeron_harness::newest_candidate(vec![ours.clone(), theirs.clone()]);

        // One others may write is not shared: the node has its own, a
        // second file for the engine to compare.
        mode(&theirs, 0o777);
        link_system_harnesses(&system, &root);
        assert!(!is_link());
        // From an earlier start, or a build before this: made the image's.
        mode(&theirs, 0o755);
        link_system_harnesses(&system, &root);
        assert!(is_link() && ours.canonicalize().unwrap() == theirs.canonicalize().unwrap());
        assert_eq!(picked(), Some(ours.clone()));
        assert!(!ran.exists(), "the engine ran a harness to pick between one file and itself");
        // Its version is still read from it with nothing run.
        assert_eq!(crate::harness_updates::managed_versions(&root, &["pi".to_owned()]).get("pi"), Some(&pi.version));
        link_system_harnesses(&system, &root);
        assert!(is_link());

        // An upgrade puts its own there, never through the link, and keeps it.
        let image = std::fs::read_to_string(&theirs).unwrap();
        bake(&root, "99.0.0");
        link_system_harnesses(&system, &root);
        assert!(!is_link() && std::fs::read_to_string(&ours).unwrap().contains("pi 99.0.0"));
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), image);
        assert_eq!(picked(), Some(ours.clone()));
        assert!(!ran.exists(), "two builds are compared by what their commands say of them");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An install of a harness the image has already keeps its command the
    /// image's own file: the engine would otherwise have two to compare until
    /// the sandbox's next start. One the image says otherwise of, or others may
    /// write, is the node's own file, and the image's is never written.
    #[cfg(unix)]
    #[test]
    fn an_install_of_what_the_image_has_keeps_its_command_the_images_own() {
        use crate::harness_install::{install, pin, write_wrapper, INSTALL_MARKER};
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = scratch("install-shared");
        let (system, root) = (dir.join("opt/managed"), dir.join("data/engine/harnesses"));
        let pi = pin("pi").unwrap();
        let digest = pi.digest().unwrap();
        let mode = |path: &std::path::Path, mode: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        let at = system.join("pi").join(&pi.version);
        let entry = at.join(pi.entry());
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        crate::test_files::write_executable(&entry, format!("#!/bin/sh\necho {}\n", pi.version));
        put(&at.join(INSTALL_MARKER), &digest);
        mode(&at, 0o755);
        let theirs = write_wrapper(&system, pi, &pi.version, &digest).unwrap();
        mode(&system.join("bin"), 0o755);
        let image = std::fs::read_to_string(&theirs).unwrap();
        let ours = root.join("bin/pi");
        let is_link = || std::fs::symlink_metadata(&ours).unwrap().is_symlink();
        let again = || {
            let done = install("pi", &root, None, Some(&system)).unwrap();
            assert!(!done.fetched && done.wrapper.canonicalize().unwrap() == ours.canonicalize().unwrap());
        };

        link_system_harnesses(&system, &root);
        assert!(is_link());
        let link = std::fs::symlink_metadata(&ours).unwrap().ino();
        again();
        assert!(is_link() && ours.canonicalize().unwrap() == theirs.canonicalize().unwrap());
        assert_eq!(std::fs::symlink_metadata(&ours).unwrap().ino(), link, "the same link, never replaced");

        // A second file, as an install of a build before this left it.
        std::fs::remove_file(&ours).unwrap();
        write_wrapper(&root, pi, &pi.version, &digest).unwrap();
        assert!(!is_link());
        again();
        assert!(is_link());

        // Others may write the image's: the link to it goes.
        mode(&theirs, 0o777);
        again();
        assert!(!is_link() && std::fs::read_to_string(&ours).unwrap().contains(root.canonicalize().unwrap().to_str().unwrap()));
        // So it does where the image's says something else.
        mode(&theirs, 0o755);
        again();
        assert!(is_link());
        let other = format!("{image}# another build's\n");
        std::fs::write(&theirs, &other).unwrap();
        again();
        assert!(!is_link());
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), other, "never written through the link");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What this thread's log warned of.
    #[cfg(unix)]
    #[derive(Clone, Default)]
    struct Warned(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

    #[cfg(unix)]
    impl tracing::Subscriber for Warned {
        fn enabled(&self, of: &tracing::Metadata<'_>) -> bool {
            *of.level() <= tracing::Level::WARN
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Message(String);
            impl tracing::field::Visit for Message {
                fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                    if field.name() == "message" {
                        self.0 = format!("{value:?}");
                    }
                }
            }
            let mut message = Message(String::new());
            event.record(&mut message);
            self.0.lock().unwrap().push(message.0);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// An install looks at the image's harness twice, to link it and then to
    /// share its command, and says once why it is refused.
    #[cfg(unix)]
    #[test]
    fn an_install_says_once_why_the_images_harness_is_refused() {
        use crate::harness_install::{install, pin, write_wrapper, INSTALL_MARKER};
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("install-refused");
        let (system, root) = (dir.join("opt/managed"), dir.join("data/engine/harnesses"));
        let pi = pin("pi").unwrap();
        let digest = pi.digest().unwrap();
        let mode = |path: &std::path::Path, mode: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        let bake = |root: &std::path::Path| {
            let at = root.join("pi").join(&pi.version);
            let entry = at.join(pi.entry());
            std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
            crate::test_files::write_executable(&entry, format!("#!/bin/sh\necho {}\n", pi.version));
            put(&at.join(INSTALL_MARKER), &digest);
            mode(&at, 0o755);
            write_wrapper(root, pi, &pi.version, &digest).unwrap();
            at
        };
        // Installed here already, so its command is looked at too.
        let (image, _) = (bake(&system), bake(&root));
        mode(&system.join("bin"), 0o755);
        let warned = Warned::default();
        let _here = crate::test_log::listen(warned.clone());
        let said = || {
            assert!(!install("pi", &root, None, Some(&system)).unwrap().fetched);
            let mut said = std::mem::take(&mut *warned.0.lock().unwrap());
            said.retain(|what| what.starts_with("a system harness"));
            said
        };
        assert_eq!(said(), [""; 0], "one a node may use is refused by nothing");
        mode(&image, 0o777);
        assert_eq!(said(), ["a system harness is not used: others may write it"]);
        mode(&image, 0o755);
        put(&image.join(INSTALL_MARKER), "sha512-not-the-pin");
        assert_eq!(said(), ["a system harness is not used: its digest is not this build's pin"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
