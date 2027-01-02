//! The OAuth catcher: for one sign-in at a time asked of it, a loopback
//! HTTP/1.1 listener that takes the browser's return
//! (`http://127.0.0.1:<port><path>?code=…&state=…`) so nobody copies an
//! address out of a browser. The page that asked gets the query string as it
//! came (`EVENT`) and hands it to the hub; the code's exchange, its verifier
//! and any client secret stay the hub's, and are never here.
//!
//! Bound to `127.0.0.1`, and to `[::1]` on the same port where there is one,
//! never to another address. A `localhost` redirect may reach either, so
//! there a `[::1]` port another program holds counts as in use: that program
//! could be given the code.
//!
//! A return is taken only as a `GET` of the exact path, addressed to this
//! machine (`Host`), with exactly one `state`, equal in constant time to the
//! one the sign-in was started with. Anything else is refused, with nothing it
//! sent said back, and leaves the catcher listening. The first return taken ends it:
//! whoever takes the capture out of the registry (`take`: the return, a
//! cancel, its time running out, a failure) ends it, once, and says so in one
//! event, sent after its ports are let go.
//!
//! A capture lasts no longer than the page that asked for it: when the main
//! window loads a page or is gone (`page_left`), all of them end and no return
//! is taken any more, so the browser is never told "Sign-in received" with
//! nobody left to hear. Each says `cancelled` as it ends: a page still there
//! after all hears it at once.
//!
//! A page the browser is left on, the return taken or refused, takes the code
//! and the state off its own address (`SCRUB_URL_SCRIPT`) and has a title of
//! its own: a browser makes one of the address where there is none.
//!
//! Captures open at once, their time, each one's connections, the head and
//! the query are capped. Nothing here is ever logged: not a state, not a
//! query, not a port.

use std::collections::HashMap;
use std::future::Future;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tauri::ipc::{InvokeError, InvokeResolver};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, Runtime, Url, WebviewWindow, WindowEvent};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::{watch, Semaphore};
use tokio::task::JoinHandle;

use crate::i18n::{self, DesktopLocale, T};
use crate::notify::MAIN;

/// The commands the hub's page may call, as `build.rs` names them.
pub const COMMANDS: &[&str] = &["oauth_capture_start", "oauth_capture_cancel"];
/// Told to the main window as a capture ends (`Event`).
pub const EVENT: &str = "pill:oauth-capture";
/// Captures open at once; one more is refused.
pub const MAX_CAPTURES: usize = 8;
/// The longest query taken, as the hub keeps it (`CALLBACK_QUERY_MOST`).
pub const MAX_QUERY: usize = 8 * 1024;

/// The longest request head: the query, and what a browser sends beside it
/// (the cookies of every `localhost` site are sent here too).
const MAX_HEAD: usize = 32 * 1024;
const MAX_PATH: usize = 512;
const MAX_STATE: usize = 1024;
/// One capture's connections at once; more wait to be accepted. Well over
/// what one browser opens: six for each of the three loopback names.
const MAX_CONNECTIONS: usize = 64;
const MIN_TTL: Duration = Duration::from_secs(5);
const MAX_TTL: Duration = Duration::from_secs(15 * 60);
/// As long as the hub keeps a sign-in waiting.
const DEFAULT_TTL: Duration = Duration::from_secs(10 * 60);
const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);
/// A refusal's whole time, and the bytes read and dropped after it.
const REFUSE_TIMEOUT: Duration = Duration::from_millis(200);
const REFUSE_DRAIN: usize = 64 * 1024;
/// Why a capture ended, or never began, with its page.
const PAGE_GONE: &str = "the page is gone";
/// Ports the OS picks, tried until one is free on `[::1]` too.
const EPHEMERAL_TRIES: usize = 8;
/// Failed accepts in a row, `ACCEPT_PAUSE` apart, before a listener counts as failing.
const ACCEPT_FAILURES: u32 = 100;
const ACCEPT_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 50 });

// ---------------------------------------------------------------------------
// What the page asks and is told

/// No `Debug`: it holds the sign-in's `state`.
#[derive(Deserialize)]
pub struct StartRequest {
    /// The redirect address's host: `127.0.0.1` or `localhost`.
    pub host: String,
    /// Its port; 0 for one the OS picks.
    pub port: u32,
    pub path: String,
    pub state: String,
    #[serde(default)]
    pub ttl_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Listening,
    PortInUse,
    Error,
}

/// `id` and `port` only while listening, `detail` only for an error.
#[derive(Clone, Debug, Serialize)]
pub struct Started {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl Started {
    fn port_in_use() -> Started {
        Started { id: None, status: Status::PortInUse, port: None, detail: None }
    }

    fn error(detail: impl Into<String>) -> Started {
        Started { id: None, status: Status::Error, port: None, detail: Some(detail.into()) }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Cancelled {
    pub cancelled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Caught,
    Timeout,
    Cancelled,
    Error,
}

/// How a capture ended. `query` only when caught: the browser's, undecoded,
/// with no `?`.
#[derive(Clone, Serialize)]
#[cfg_attr(test, derive(Debug))]
pub struct Event {
    pub id: String,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

// ---------------------------------------------------------------------------
// The commands and their grant

/// From the hub's page in the main window: listens for one sign-in's return.
/// Answered once the ports are bound, so the page knows before it opens the
/// browser whether to ask for a pasted address instead.
///
/// Not an `async fn`: Tauri first runs one's body on a task of its own, by
/// when the page that asked may be gone and the next one counted. This runs as
/// the call comes in, on the thread the page loads are told on, so whose page
/// asked is known; the rest is awaited (`Later`).
#[tauri::command]
pub fn oauth_capture_start(window: WebviewWindow, app: AppHandle, req: StartRequest) -> Later<Started> {
    let start = app.state::<Captures>().start(req);
    Later(Box::pin(async move {
        checked_caller(&window, &app)?;
        Ok(start.await)
    }))
}

/// What a command that is no `async fn` answers later. The macro asks what a
/// command returned how to answer with it (`blocking_kind`, then `block`),
/// and has no way of its own for a future there.
pub struct Later<T>(Pin<Box<dyn Future<Output = Result<T, String>> + Send>>);

pub struct AnswerLater;

impl<T> Later<T> {
    pub fn blocking_kind(&self) -> AnswerLater {
        AnswerLater
    }
}

impl AnswerLater {
    pub fn block<R: Runtime, T: Serialize + Send + 'static>(self, later: Later<T>, resolver: InvokeResolver<R>) {
        resolver.respond_async(async move { later.0.await.map_err(InvokeError::from) });
    }
}

/// From the hub's page in the main window: stops a capture. Its ports are
/// free once this answers. False for one that ended already, or whose return
/// was taken first.
#[tauri::command]
pub async fn oauth_capture_cancel(window: WebviewWindow, app: AppHandle, id: String) -> Result<Cancelled, String> {
    checked_caller(&window, &app)?;
    let captures = app.state::<Captures>().inner().clone();
    Ok(Cancelled { cancelled: captures.end(&id, Kind::Cancelled, None).await })
}

/// Only the main window, on the hub's own page (`host_proof`'s rule).
fn checked_caller(window: &WebviewWindow, app: &AppHandle) -> Result<(), String> {
    let port = app.state::<crate::Shell>().workspace.port()?;
    let url = window.url().map_err(|_| "no page".to_owned())?;
    if !crate::host_proof::is_allowed_caller(window.label(), &url, port) {
        return Err("not allowed".to_owned());
    }
    Ok(())
}

/// The IPC the `main` window on the hub's page gets for the catcher, and
/// nothing else: its two commands and hearing events, for exactly
/// `http://127.0.0.1:<port>`.
pub fn capability(port: u16) -> String {
    let mut permissions: Vec<String> = COMMANDS.iter().map(|c| format!("allow-{}", c.replace('_', "-"))).collect();
    permissions.push("core:event:allow-listen".into());
    permissions.push("core:event:allow-unlisten".into());
    serde_json::json!({
        "identifier": format!("oauth-capture-{port}"),
        "description": "The hub's own page in the main window may listen on loopback for a sign-in's return, and stop.",
        "local": false,
        "remote": { "urls": [crate::script::origin(port)] },
        "windows": [MAIN],
        "permissions": permissions,
    })
    .to_string()
}

/// Gives the hub's page the catcher's IPC, once per port.
pub fn allow_ipc<R: Runtime>(app: &AppHandle<R>, port: u16) -> Result<(), String> {
    static ALLOWED: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    let mut allowed = ALLOWED.lock().unwrap_or_else(|e| e.into_inner());
    if allowed.contains(&port) {
        return Ok(());
    }
    app.add_capability(capability(port)).map_err(|e| format!("the sign-in capture capability: {e}"))?;
    allowed.push(port);
    Ok(())
}

/// The app's captures: the main window is told as each ends, and comes
/// forward when a return was caught (the person is in their browser then).
pub fn for_app(app: &AppHandle) -> Captures {
    let (app, windows) = (app.clone(), app.clone());
    let has_main = move || windows.get_webview_window(MAIN).is_some();
    Captures::new(has_main, move |event| {
        let caught = event.kind == Kind::Caught;
        let _ = app.emit_to(MAIN, EVENT, event);
        if caught {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || crate::tray::show_main(&handle, None));
        }
    })
}

/// The main window's page loads: `Started` is a new page in the old one's
/// place (a reload too), not a route the app changes itself.
pub fn on_page_load(app: &AppHandle, event: PageLoadEvent) {
    if matches!(event, PageLoadEvent::Started) {
        page_left(app);
    }
}

/// Ends the captures when the main window is gone (hidden to the Menu Bar, it is not).
pub fn watch_main_gone(window: &WebviewWindow) {
    let app = window.app_handle().clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            page_left(&app);
        }
    });
}

fn page_left(app: &AppHandle) {
    if let Some(captures) = app.try_state::<Captures>() {
        tauri::async_runtime::spawn(captures.page_left());
    }
}

// ---------------------------------------------------------------------------
// The captures

#[derive(Clone)]
pub struct Captures(Arc<Inner>);

struct Inner {
    /// Whether the main window is there to be told.
    has_main: Box<dyn Fn() -> bool + Send + Sync>,
    tell: Box<dyn Fn(Event) + Send + Sync>,
    registry: Mutex<Registry>,
    /// One start at a time, so the cap and a port taken over hold.
    starting: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct Registry {
    /// Counts the main window's pages: a capture is the page's that asked.
    page: u64,
    open: HashMap<String, Waiting>,
    /// Taken out of `open`, their ports not yet surely free.
    closing: HashMap<String, Closing>,
}

/// A capture still listening.
struct Waiting {
    port: u16,
    listeners: Vec<JoinHandle<()>>,
    ttl: JoinHandle<()>,
}

struct Closing {
    port: u16,
    /// Closed once the ports are free (`Taken`'s other end dropped).
    done: watch::Receiver<()>,
}

/// A capture taken to be ended, and in `closing` until this is dropped.
struct Taken {
    captures: Captures,
    id: String,
    listeners: Vec<JoinHandle<()>>,
    /// Dropped after `drop` has run, so whoever waits finds it out of `closing`.
    _done: watch::Sender<()>,
}

impl Taken {
    /// Waits until it no longer listens: the ports are free once this returns.
    async fn close(mut self) {
        for listener in std::mem::take(&mut self.listeners) {
            let _ = listener.await;
        }
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.captures.lock().closing.remove(&self.id);
    }
}

/// A checked `StartRequest`.
struct Ask {
    host: Host,
    port: u16,
    path: String,
    state: String,
    ttl: Duration,
}

/// What a return must match.
struct Expected {
    id: String,
    page: u64,
    port: u16,
    path: String,
    state: String,
}

/// Until the other end is dropped (nothing is ever sent).
async fn closed(mut done: watch::Receiver<()>) {
    while done.changed().await.is_ok() {}
}

impl Captures {
    pub fn new(has_main: impl Fn() -> bool + Send + Sync + 'static, tell: impl Fn(Event) + Send + Sync + 'static) -> Captures {
        Captures(Arc::new(Inner { has_main: Box::new(has_main), tell: Box::new(tell), registry: Mutex::default(), starting: tokio::sync::Mutex::new(()) }))
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.0.registry.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whoever gets a capture here ends it; nobody else can. It is told to
    /// stop listening at once (`Taken::close` waits until it has).
    fn take(&self, id: &str) -> Option<Taken> {
        self.take_from(&mut self.lock(), id)
    }

    fn take_from(&self, registry: &mut Registry, id: &str) -> Option<Taken> {
        let Waiting { port, listeners, ttl } = registry.open.remove(id)?;
        ttl.abort();
        for listener in &listeners {
            listener.abort();
        }
        let (sender, done) = watch::channel(());
        registry.closing.insert(id.to_owned(), Closing { port, done });
        Some(Taken { captures: self.clone(), id: id.to_owned(), listeners, _done: sender })
    }

    /// Waits for a capture being closed now, if it is, to have let its ports go.
    async fn id_closed(&self, id: &str) {
        let closing = self.lock().closing.get(id).map(|c| c.done.clone());
        if let Some(done) = closing {
            closed(done).await;
        }
    }

    /// As `id_closed`, for every capture on a port.
    async fn port_closed(&self, port: u16) {
        let closing: Vec<_> = self.lock().closing.values().filter(|c| c.port == port).map(|c| c.done.clone()).collect();
        for done in closing {
            closed(done).await;
        }
    }

    /// Whether the page that asked is still the main window's.
    fn has_page(&self, page: u64) -> bool {
        let now = self.lock().page;
        now == page && (self.0.has_main)()
    }

    /// Listens for the page there is as this is called, not the one there may
    /// be once it is awaited.
    pub fn start(&self, req: StartRequest) -> impl Future<Output = Started> + Send + 'static {
        let (captures, page) = (self.clone(), self.lock().page);
        async move {
            match check(req) {
                Ok(ask) => captures.listen(ask, page).await,
                Err(detail) => Started::error(detail),
            }
        }
    }

    async fn listen(&self, ask: Ask, page: u64) -> Started {
        let _one = self.0.starting.lock().await;
        // Nor does it take a port over from the next page's.
        if self.lock().page != page {
            return Started::error(PAGE_GONE);
        }
        // A fixed port one of our own captures holds goes to the newer sign-in.
        if ask.port != 0 {
            let held: Vec<String> = self.lock().open.iter().filter(|(_, w)| w.port == ask.port).map(|(id, _)| id.clone()).collect();
            for id in held {
                self.end(&id, Kind::Cancelled, Some("another sign-in took its port")).await;
            }
            // One ended elsewhere may still be letting the port go.
            self.port_closed(ask.port).await;
        }
        if self.lock().open.len() >= MAX_CAPTURES {
            return Started::error("too many sign-ins are waiting");
        }
        match bind(ask.host, ask.port).await {
            Ok((listeners, port)) => self.open(ask, page, listeners, port),
            Err(BindError::InUse) => Started::port_in_use(),
            Err(BindError::NoAddress) => Started::error("no such address here"),
            Err(BindError::Other(detail)) => Started::error(detail),
        }
    }

    fn open(&self, ask: Ask, page: u64, listeners: Vec<Listener>, port: u16) -> Started {
        let Ok(id) = random_id() else { return Started::error("no random id") };
        let expected = Arc::new(Expected { id: id.clone(), page, port, path: ask.path, state: ask.state });
        let shared = Arc::new(Shared { connections: Arc::new(Semaphore::new(MAX_CONNECTIONS)), healthy: AtomicUsize::new(listeners.len()) });
        // Held until it is in: a return or a timeout finds it there.
        let mut registry = self.lock();
        if registry.page != page {
            return Started::error(PAGE_GONE);
        }
        let listeners = listeners.into_iter().map(|listener| tokio::spawn(accept_loop(self.clone(), listener, expected.clone(), shared.clone()))).collect();
        let ttl = {
            let (captures, id) = (self.clone(), id.clone());
            tokio::spawn(async move {
                tokio::time::sleep(ask.ttl).await;
                captures.end_apart(id, Kind::Timeout, None);
            })
        };
        registry.open.insert(id.clone(), Waiting { port, listeners, ttl });
        Started { id: Some(id), status: Status::Listening, port: Some(port), detail: None }
    }

    /// Ends a capture with no return; false when another ended it. Its ports
    /// are free either way.
    async fn end(&self, id: &str, kind: Kind, detail: Option<&str>) -> bool {
        let Some(taken) = self.take(id) else {
            self.id_closed(id).await;
            return false;
        };
        taken.close().await;
        (self.0.tell)(Event { id: id.to_owned(), kind, query: None, detail: detail.map(str::to_owned) });
        true
    }

    /// As `end`, from one of the capture's own tasks, which `close` stops
    /// and waits for: on a task apart.
    fn end_apart(&self, id: String, kind: Kind, detail: Option<&'static str>) {
        let captures = self.clone();
        tokio::spawn(async move { captures.end(&id, kind, detail).await });
    }

    /// The page that asked is gone: every capture stops here and now, and a
    /// return already taken is not answered as one. Each is said to be
    /// cancelled once its ports are free: a page that is gone does not hear
    /// it and the next one does not know the id, but one still there (a web
    /// view that said a load began, and it did not) need not wait its time
    /// out. All is done once the future is.
    pub fn page_left(&self) -> impl Future<Output = ()> + Send + 'static {
        let (captures, taken) = (self.clone(), self.take_all());
        async move {
            for one in taken {
                let id = one.id.clone();
                one.close().await;
                (captures.0.tell)(Event { id, kind: Kind::Cancelled, query: None, detail: Some(PAGE_GONE.to_owned()) });
            }
        }
    }

    /// Every capture taken to be ended, and the page counted as gone.
    fn take_all(&self) -> Vec<Taken> {
        let mut registry = self.lock();
        registry.page += 1;
        let ids: Vec<String> = registry.open.keys().cloned().collect();
        ids.iter().filter_map(|id| self.take_from(&mut registry, id)).collect()
    }

    /// Pill quits: every listener stops, and nobody is told.
    pub fn shutdown(&self) {
        drop(self.take_all());
    }
}

fn check(req: StartRequest) -> Result<Ask, &'static str> {
    let host = match req.host.as_str() {
        "127.0.0.1" => Host::Ipv4,
        "localhost" => Host::Localhost,
        _ => return Err("not a loopback host"),
    };
    let port = u16::try_from(req.port).map_err(|_| "not a port")?;
    let printable = |s: &str| s.bytes().all(|b| (0x21..=0x7E).contains(&b));
    if !req.path.starts_with('/') || req.path.len() > MAX_PATH || !printable(&req.path) || req.path.contains(['?', '#']) {
        return Err("not a path");
    }
    if req.state.is_empty() || req.state.len() > MAX_STATE || !printable(&req.state) {
        return Err("not a state");
    }
    let ttl = req.ttl_ms.map_or(DEFAULT_TTL, Duration::from_millis).clamp(MIN_TTL, MAX_TTL);
    Ok(Ask { host, port, path: req.path, state: req.state, ttl })
}

/// 128 bits from the OS, as hex.
fn random_id() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

// ---------------------------------------------------------------------------
// The ports

/// The redirect address's host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Host {
    Ipv4,
    /// `127.0.0.1` or `[::1]`, as the browser resolves it.
    Localhost,
}

#[derive(Debug, PartialEq, Eq)]
enum BindError {
    InUse,
    /// This machine has no such address (`[::1]` with IPv6 off).
    NoAddress,
    Other(String),
}

async fn bind(host: Host, port: u16) -> Result<(Vec<Listener>, u16), BindError> {
    if port != 0 {
        return bind_at(host, port).await;
    }
    for _ in 0..EPHEMERAL_TRIES {
        match bind_at(host, 0).await {
            Err(BindError::InUse) => continue,
            bound => return bound,
        }
    }
    Err(BindError::Other("no free port".to_owned()))
}

/// `127.0.0.1:<port>`, then `[::1]` on the port that gave.
async fn bind_at(host: Host, port: u16) -> Result<(Vec<Listener>, u16), BindError> {
    let v4 = listen_on(IpAddr::V4(Ipv4Addr::LOCALHOST), port).await?;
    let port = v4.local_addr().map_err(|e| BindError::Other(e.kind().to_string()))?.port();
    match listen_on(IpAddr::V6(Ipv6Addr::LOCALHOST), port).await {
        Ok(v6) => Ok((vec![v4, v6], port)),
        Err(err) if needs_ipv6(host, &err) => Err(err),
        Err(_) => Ok((vec![v4], port)),
    }
}

/// Whether failing to listen on `[::1]` fails the capture: always for a
/// `localhost` redirect, which may go there to whoever does listen, unless
/// there is no `[::1]` at all. A `127.0.0.1` redirect never goes there.
fn needs_ipv6(host: Host, err: &BindError) -> bool {
    host == Host::Localhost && *err != BindError::NoAddress
}

fn bind_error(err: &std::io::Error) -> BindError {
    match err.kind() {
        ErrorKind::AddrInUse => BindError::InUse,
        // Windows says so of a port another program holds for itself alone
        // (`SO_EXCLUSIVEADDRUSE`, or another account's). Elsewhere it is a
        // port this account may not have (80).
        ErrorKind::PermissionDenied if cfg!(windows) => BindError::InUse,
        ErrorKind::AddrNotAvailable => BindError::NoAddress,
        _ if err.raw_os_error().is_some_and(|code| NO_FAMILY.contains(&code)) => BindError::NoAddress,
        kind => BindError::Other(kind.to_string()),
    }
}

/// The OS's errors for an address family it does not have (no `ErrorKind` says it).
#[cfg(unix)]
const NO_FAMILY: &[i32] = &[libc::EAFNOSUPPORT, libc::EPROTONOSUPPORT];
/// WSAEAFNOSUPPORT.
#[cfg(windows)]
const NO_FAMILY: &[i32] = &[10047];

/// A listener whose port is free once it is dropped. Closing alone is not
/// enough: a program this app starts at that moment holds a copy of every
/// open socket until its `exec`, and the port would stay in use (and take
/// connections) that long. Shut down, no copy listens. Linux does so; where a
/// listener cannot be shut down, this is a plain close.
struct Listener(TcpListener);

impl std::ops::Deref for Listener {
    type Target = TcpListener;

    fn deref(&self) -> &TcpListener {
        &self.0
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

async fn listen_on(ip: IpAddr, port: u16) -> Result<Listener, BindError> {
    let addr = SocketAddr::new(ip, port);
    // macOS lets a port be bound on one address while another program holds
    // it on every address (AirPlay on 5000), so there it is asked first.
    if cfg!(target_os = "macos") && port != 0 && answers(addr).await {
        return Err(BindError::InUse);
    }
    let open = || {
        let socket = if ip.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
        // The port of a sign-in just done is free again at once. Not on
        // Windows, where this would share a port another program listens on.
        #[cfg(unix)]
        socket.set_reuseaddr(true)?;
        socket.bind(addr)?;
        socket.listen(MAX_CONNECTIONS as u32).map(Listener)
    };
    open().map_err(|e: std::io::Error| bind_error(&e))
}

/// Whether something takes connections at a loopback address now.
async fn answers(addr: SocketAddr) -> bool {
    matches!(tokio::time::timeout(Duration::from_millis(250), TcpStream::connect(addr)).await, Ok(Ok(_)))
}

// ---------------------------------------------------------------------------
// One connection

/// What a capture's listeners share.
struct Shared {
    connections: Arc<Semaphore>,
    /// Listeners not failing.
    healthy: AtomicUsize,
}

/// A listener that keeps failing keeps its port (another program could take
/// it, and be given the code) and tries on; the capture ends when all fail.
async fn accept_loop(captures: Captures, listener: Listener, expected: Arc<Expected>, shared: Arc<Shared>) {
    let mut failures: u32 = 0;
    loop {
        // Before the accept: past the most, a connection waits its turn in
        // the listener's queue rather than being dropped.
        let Ok(slot) = shared.connections.clone().acquire_owned().await else { return };
        match listener.accept().await {
            Ok((socket, _)) => {
                if failures >= ACCEPT_FAILURES {
                    shared.healthy.fetch_add(1, Ordering::SeqCst);
                }
                failures = 0;
                let (captures, expected) = (captures.clone(), expected.clone());
                tokio::spawn(async move {
                    connection(&captures, &expected, socket).await;
                    drop(slot);
                });
            }
            Err(_) => {
                drop(slot);
                failures = failures.saturating_add(1);
                if failures == ACCEPT_FAILURES && shared.healthy.fetch_sub(1, Ordering::SeqCst) == 1 {
                    captures.end_apart(expected.id.clone(), Kind::Error, Some("the listener failed"));
                }
                tokio::time::sleep(ACCEPT_PAUSE).await;
            }
        }
    }
}

async fn connection(captures: &Captures, expected: &Expected, mut socket: TcpStream) {
    let head = match tokio::time::timeout(HEAD_TIMEOUT, read_head(&mut socket)).await {
        Ok(Ok(head)) => head,
        Ok(Err(HeadError::TooLarge)) => return refuse(&mut socket, 431).await,
        Ok(Err(HeadError::Gone)) | Err(_) => return,
    };
    let query = match returned(&head, expected) {
        Ok(query) => query,
        Err(status) => return refuse(&mut socket, status).await,
    };
    let Some(taken) = captures.take(&expected.id) else { return refuse(&mut socket, 400).await };
    taken.close().await;
    // Nobody left to give it to: the sign-in is started again in Pill.
    if !captures.has_page(expected.page) {
        return refuse(&mut socket, 400).await;
    }
    // The return is here whether or not the browser reads its page.
    let _ = tokio::time::timeout(ANSWER_TIMEOUT, answer(&mut socket, &completion_page(&query))).await;
    (captures.0.tell)(Event { id: expected.id.clone(), kind: Kind::Caught, query: Some(query), detail: None });
}

enum HeadError {
    TooLarge,
    Gone,
}

/// Reads up to the blank line.
async fn read_head(socket: &mut TcpStream) -> Result<Vec<u8>, HeadError> {
    let mut head = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    loop {
        let n = socket.read(&mut chunk).await.map_err(|_| HeadError::Gone)?;
        if n == 0 {
            return Err(HeadError::Gone);
        }
        let from = head.len().saturating_sub(3);
        head.extend_from_slice(&chunk[..n]);
        let end = head[from..].windows(4).position(|w| w == b"\r\n\r\n").map(|at| from + at);
        if end.unwrap_or(head.len()) > MAX_HEAD {
            return Err(HeadError::TooLarge);
        }
        if let Some(end) = end {
            head.truncate(end);
            return Ok(head);
        }
    }
}

/// The query of the sign-in's return, or the status anything else gets. Only
/// the request line and `Host` need be text: a cookie of another `localhost`
/// site may be any bytes.
fn returned(head: &[u8], expected: &Expected) -> Result<String, u16> {
    let mut lines = lines(head).into_iter();
    let request = lines.next().and_then(|line| std::str::from_utf8(line).ok()).ok_or(400u16)?;
    let mut request = request.split(' ');
    let (Some(method), Some(target), Some(version), None) = (request.next(), request.next(), request.next(), request.next()) else { return Err(400) };
    if !matches!(version, "HTTP/1.0" | "HTTP/1.1") || !target.starts_with('/') || target.contains('#') || !target.bytes().all(|b| (0x21..=0x7E).contains(&b)) {
        return Err(400);
    }
    // A name of another's that resolves here is not this machine's address.
    let mut hosts = lines.filter_map(|line| {
        let colon = line.iter().position(|b| *b == b':')?;
        line[..colon].eq_ignore_ascii_case(b"host").then_some(&line[colon + 1..])
    });
    match (hosts.next().map(std::str::from_utf8), hosts.next()) {
        (Some(Ok(host)), None) if is_own_host(host.trim(), expected.port) => {}
        _ => return Err(400),
    }
    if method != "GET" {
        return Err(405);
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != expected.path {
        return Err(404);
    }
    if query.len() > MAX_QUERY {
        return Err(414);
    }
    let state = state_of(query).ok_or(400u16)?;
    if !bool::from(state.as_bytes().ct_eq(expected.state.as_bytes())) {
        return Err(400);
    }
    // Neither an answer nor a refusal: not the sign-in's return.
    if !has_value(query, "code") && !has_value(query, "error") {
        return Err(400);
    }
    Ok(query.to_owned())
}

/// The head's lines, each ended by CRLF.
fn lines(mut head: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    while let Some(at) = head.windows(2).position(|w| w == b"\r\n") {
        lines.push(&head[..at]);
        head = &head[at + 2..];
    }
    lines.push(head);
    lines
}

/// A `Host` that names this listener: loopback, and its port (left out for 80).
fn is_own_host(host: &str, port: u16) -> bool {
    let host = host.to_ascii_lowercase();
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|name| match host.strip_prefix(name) {
        Some("") => port == 80,
        Some(rest) => rest.strip_prefix(':').is_some_and(|given| given == port.to_string()),
        None => false,
    })
}

/// The query's pairs, decoded as a form.
fn pairs(query: &str) -> Vec<(String, String)> {
    let Ok(mut url) = Url::parse("http://127.0.0.1/") else { return Vec::new() };
    url.set_query(Some(query));
    url.query_pairs().map(|(key, value)| (key.into_owned(), value.into_owned())).collect()
}

fn has_value(query: &str, name: &str) -> bool {
    pairs(query).iter().any(|(key, value)| key == name && !value.is_empty())
}

/// The one `state`; none when it is missing or given twice.
fn state_of(query: &str) -> Option<String> {
    let mut states = pairs(query).into_iter().filter(|(key, _)| key == "state").map(|(_, value)| value);
    let state = states.next()?;
    states.next().is_none().then_some(state)
}

fn response(status: u16, content_type: &str, extra: &str, body: &str) -> String {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        414 => "URI Too Long",
        431 => "Request Header Fields Too Large",
        _ => "Bad Request",
    };
    let body = if body.is_empty() { reason } else { body };
    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}; charset=utf-8\r\nContent-Length: {}\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'sha256-{SCRUB_URL_SCRIPT_SHA256}'; style-src 'sha256-{PAGE_STYLE_SHA256}'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Permissions-Policy: camera=(), geolocation=(), microphone=()\r\n{extra}Connection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The page's look: Pill's ground, text and second text (`unified.css`), Light
/// then Dark, in the system's typeface, as nothing may be loaded.
const PAGE_STYLE: &str = ":root{color-scheme:light dark;--ground:#f4f4f1;--text:#121311;--text-2:#5a5c54}\
    @media(prefers-color-scheme:dark){:root{--ground:#121311;--text:#f4f4f1;--text-2:#9fa197}}\
    body{margin:0;min-height:100vh;min-height:100svh;display:grid;place-items:center;background:var(--ground);color:var(--text);\
    font:400 15px/24px ui-sans-serif,system-ui,sans-serif;-webkit-text-size-adjust:100%}\
    main{padding:24px 24px 12vh;text-align:center;text-wrap:balance}\
    svg{display:block;width:88px;height:auto;margin:0 auto 32px}\
    h1{margin:0;font-size:22px;line-height:28px;font-weight:600;letter-spacing:-.01em}\
    p{margin:6px 0 0;color:var(--text-2)}";

/// `PAGE_STYLE`'s SHA-256, in base64: the one style the policy lets the page
/// have. `pill-proto`'s tests hold it to the style (`oauth_page`).
const PAGE_STYLE_SHA256: &str = "+LmHPUNLcucfvEDrfTU8TpKRchI57qP2Zxh+abRISvc=";

/// What the page runs, and all it runs: it takes the query, the code and the
/// `state` in it, off the address bar and the tab's current history entry. The
/// browser's own history on disk may still have the address as it first came.
/// A path that begins `//` keeps one: as it is, the browser would read a host
/// in it and refuse. It reads and sends nothing.
const SCRUB_URL_SCRIPT: &str = "try{history.replaceState(null,\"\",location.pathname.replace(/^\\/+/,\"/\"))}catch(e){}";

/// `SCRUB_URL_SCRIPT`'s SHA-256, in base64: the one script the policy lets
/// the page run, held to it as the style's is.
const SCRUB_URL_SCRIPT_SHA256: &str = "JVgBvf/txvxtn0ROWp9MAGvuA9VtP+9LSYJmGJ9Xkqk=";

/// The brand's wordmark, as drawn in `client/app/src/usage/pill-dev-wordmark-on-*.svg`
/// (the two differ in the text's colour alone, taken from the page here).
const WORDMARK: &str = r##"<svg viewBox="0 4 679.71 252" role="img" aria-label="pill.dev"><circle cx="56" cy="144" r="42" fill="none" stroke="currentColor" stroke-width="28"/><line x1="14" y1="102" x2="14" y2="200" stroke="currentColor" stroke-width="28"/><circle cx="14" cy="102" r="14" fill="currentColor"/><line x1="14" y1="200" x2="14" y2="242" stroke="#FF4019" stroke-width="28"/><circle cx="14" cy="242" r="14" fill="#FF4019"/><line x1="140.01" y1="102" x2="140.01" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><circle cx="140.01" cy="56.64" r="14" fill="currentColor"/><line x1="185.97" y1="18" x2="185.97" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><line x1="231.93" y1="18" x2="231.93" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><circle cx="279.33" cy="186" r="14" fill="currentColor"/><circle cx="371.78" cy="144" r="42" fill="none" stroke="currentColor" stroke-width="28"/><line x1="413.78" y1="18" x2="413.78" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><path d="M541.58 144 A42 42 0 1 0 524.27 177.98" fill="none" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><line x1="457.58" y1="144" x2="541.58" y2="144" stroke="currentColor" stroke-width="28" stroke-linecap="butt"/><polyline points="583.95,102 624.83,186 665.71,102" fill="none" stroke="currentColor" stroke-width="28" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;

/// How a sign-in ended, in English: the page's title and heading, and the
/// line under it. The hub's page and the phones' say the same, and their
/// tests read these; the Chinese is `i18n`'s.
pub const RECEIVED: (&str, &str) = ("Sign-in received", "You can close this tab and return to Pill.");
pub const CANCELLED: (&str, &str) = ("Sign-in cancelled", "You can close this tab and return to Pill.");
pub const FAILED: (&str, &str) = ("Sign-in failed", "You can close this tab and try again in Pill.");

/// The page the browser is left on, in the hub's words for the same moment
/// (`callback_page`): the code is only received here, the hub has yet to
/// exchange it. It says nothing the request sent.
fn completion_page(query: &str) -> String {
    completion_page_in(i18n::current(), query)
}

fn completion_page_in(locale: DesktopLocale, query: &str) -> String {
    let refused = pairs(query).iter().any(|(key, value)| key == "error" && value == "access_denied");
    let (title, line) = if refused {
        (T::SignInCancelled, T::SignInReturn)
    } else if has_value(query, "error") || !has_value(query, "code") {
        (T::SignInFailed, T::SignInAgain)
    } else {
        (T::SignInReceived, T::SignInReturn)
    };
    response(200, "text/html", "", &page(locale, title, line))
}

/// The page of a return refused: the same look, and not why.
fn failed_page() -> String {
    page(i18n::current(), T::SignInFailed, T::SignInAgain)
}

fn page(locale: DesktopLocale, title: T, line: T) -> String {
    let (lang, title, line) = (locale.lang(), title.of(locale), line.of(locale));
    format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title>\
         <style>{PAGE_STYLE}</style></head><body><main>{WORDMARK}<h1>{title}</h1><p>{line}</p></main><script>{SCRUB_URL_SCRIPT}</script></body></html>"
    )
}

async fn answer(socket: &mut TcpStream, response: &str) -> std::io::Result<()> {
    socket.write_all(response.as_bytes()).await?;
    socket.flush().await?;
    socket.shutdown().await
}

/// A refusal, then what is still being sent is read and dropped, briefly:
/// closing on unread bytes may reset the connection before the status is read.
/// What a browser may be left on with a code in its address is a page
/// (`failed_page`); the rest is a bare status.
async fn refuse(socket: &mut TcpStream, status: u16) {
    let extra = if status == 405 { "Allow: GET\r\n" } else { "" };
    let _ = tokio::time::timeout(REFUSE_TIMEOUT, async {
        let refusal = match status {
            400 | 404 | 414 | 431 => response(status, "text/html", extra, &failed_page()),
            _ => response(status, "text/plain", extra, ""),
        };
        answer(socket, &refusal).await?;
        let mut sink = [0u8; 4096];
        let mut dropped = 0;
        while dropped < REFUSE_DRAIN {
            match socket.read(&mut sink).await? {
                0 => break,
                n => dropped += n,
            }
        }
        std::io::Result::Ok(())
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use tokio::sync::mpsc;

    const STATE: &str = "Zt3-xY_9.abcDEF0123456789~stateSTATEstate123";
    const PATH: &str = "/oauth/callback";
    const V4: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const V6: IpAddr = IpAddr::V6(Ipv6Addr::LOCALHOST);

    fn run<F: Future<Output = ()>>(test: F) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(30), test).await.expect("the test took too long");
        });
    }

    fn captures() -> (Captures, mpsc::UnboundedReceiver<Event>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Captures::new(|| true, move |event| drop(tx.send(event))), rx)
    }

    fn req(host: &str, port: u16) -> StartRequest {
        StartRequest { host: host.into(), port: port.into(), path: PATH.into(), state: STATE.into(), ttl_ms: None }
    }

    /// Started and listening: its id and port.
    async fn listening(captures: &Captures, req: StartRequest) -> (String, u16) {
        let started = captures.start(req).await;
        assert_eq!(started.status, Status::Listening, "{:?}", started.detail);
        let port = started.port.unwrap();
        assert_ne!(port, 0);
        (started.id.unwrap(), port)
    }

    /// A port for a test that lets it go, then asks whether it is closed or
    /// listens on it again.
    struct FixedPort {
        port: u16,
        _lease: std::net::UdpSocket,
    }

    /// Nobody else gets it meanwhile. The OS gives it to no one who asks for
    /// any port (those start at 32768 or above), and the lease, the same port
    /// for UDP, keeps every other test here off it, in this process or another.
    async fn fixed_port() -> FixedPort {
        let from = 20_000 + (std::process::id() % 10_000) as u16;
        for port in from..from + 1_000 {
            let Ok(lease) = std::net::UdpSocket::bind((V4, port)) else { continue };
            if !answers((V4, port).into()).await && !answers((V6, port).into()).await {
                return FixedPort { port, _lease: lease };
            }
        }
        panic!("no free port from {from}");
    }

    async fn send(ip: IpAddr, port: u16, raw: impl AsRef<[u8]>) -> String {
        let mut socket = TcpStream::connect((ip, port)).await.expect("connects");
        socket.write_all(raw.as_ref()).await.unwrap();
        let mut all = Vec::new();
        socket.read_to_end(&mut all).await.unwrap();
        String::from_utf8(all).unwrap()
    }

    async fn get(ip: IpAddr, port: u16, target: &str) -> String {
        let host = if ip.is_ipv4() { "127.0.0.1" } else { "[::1]" };
        send(ip, port, &format!("GET {target} HTTP/1.1\r\nHost: {host}:{port}\r\nAccept: text/html\r\n\r\n")).await
    }

    /// `response` is a refusal as its status has it: Pill's own page, titled,
    /// its address scrubbed, or a bare status; nothing sent is said back.
    fn is_refusal(response: &str) {
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        let has = |header: &str| head.split("\r\n").any(|line| line == header);
        match status(response) {
            400 | 404 | 414 | 431 => {
                assert!(has("Content-Type: text/html; charset=utf-8"), "{head}");
                assert!(has(&format!("Content-Security-Policy: default-src 'none'; script-src 'sha256-{SCRUB_URL_SCRIPT_SHA256}'; style-src 'sha256-{PAGE_STYLE_SHA256}'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")), "{head}");
                assert_eq!(body, failed_page());
            }
            405 => assert!(has("Content-Type: text/plain; charset=utf-8") && has("Allow: GET") && body == "Method Not Allowed", "{response}"),
            other => panic!("{other}"),
        }
        assert!(has(&format!("Content-Length: {}", body.len())) && has("Cache-Control: no-store") && has("Referrer-Policy: no-referrer") && has("X-Content-Type-Options: nosniff"), "{head}");
        assert!(has("Permissions-Policy: camera=(), geolocation=(), microphone=()"), "{head}");
        assert!(!response.contains(STATE) && !response.contains("a%2Fb"), "{response}");
    }

    fn status(response: &str) -> u16 {
        response.split(' ').nth(1).unwrap().parse().unwrap()
    }

    fn good() -> String {
        format!("{PATH}?code=a%2Fb&state={STATE}&scope=x+y")
    }

    async fn is_closed(ip: IpAddr, port: u16) -> bool {
        TcpStream::connect((ip, port)).await.is_err()
    }

    async fn has_ipv6() -> bool {
        TcpListener::bind((V6, 0)).await.is_ok()
    }

    #[test]
    fn a_return_is_caught_once_and_the_ports_let_go() {
        run(async {
            for ip in [V4, V6] {
                if ip == V6 && !has_ipv6().await {
                    eprintln!("skipped: no [::1]");
                    continue;
                }
                let (captures, mut events) = captures();
                let fixed = fixed_port().await;
                let (id, port) = listening(&captures, req("localhost", fixed.port)).await;
                let page = get(ip, port, &good()).await;
                assert_eq!(status(&page), 200);
                assert!(page.contains("<h1>Sign-in received</h1>") && page.contains("close this tab"));
                let event = events.recv().await.unwrap();
                assert_eq!((event.id.as_str(), event.kind), (id.as_str(), Kind::Caught));
                assert_eq!(event.query.as_deref(), Some(&good()[PATH.len() + 1..]), "as the browser sent it");
                assert!(is_closed(V4, port).await && is_closed(V6, port).await, "single use");
                assert!(captures.lock().open.is_empty() && captures.lock().closing.is_empty());
                assert!(!captures.end(&id, Kind::Cancelled, None).await, "nothing left to cancel");
                assert!(events.try_recv().is_err(), "one event");
            }
        });
    }

    #[test]
    fn it_listens_on_loopback_alone() {
        run(async {
            for host in [Host::Ipv4, Host::Localhost] {
                let (listeners, port) = bind(host, 0).await.unwrap();
                assert_eq!(listeners.len(), if has_ipv6().await { 2 } else { 1 });
                for listener in &listeners {
                    let addr = listener.local_addr().unwrap();
                    assert!(addr.ip() == V4 || addr.ip() == V6, "{addr}");
                    assert_eq!(addr.port(), port);
                }
            }
        });
        let code = include_str!("oauth_capture.rs");
        let code = &code[..code.find("#[cfg(test)]").unwrap()];
        assert!(!code.contains("UNSPECIFIED") && !code.contains("0.0.0.0"));
    }

    #[test]
    fn a_wrong_state_is_refused_and_the_right_one_still_taken() {
        run(async {
            let (captures, mut events) = captures();
            let (_, port) = listening(&captures, req("localhost", 0)).await;
            let mut flipped = STATE.to_owned();
            flipped.replace_range(STATE.len() - 1.., "4");
            for query in [
                String::new(),
                "?code=x".into(),
                "?code=x&state=".into(),
                format!("?code=x&state={flipped}"),
                format!("?code=x&state={STATE}x"),
                format!("?code=x&state={}", &STATE[1..]),
                format!("?code=x&State={STATE}"),
                format!("?code=x&state={STATE}&state={STATE}"),
                format!("?code=x&state=wrong&state={STATE}"),
                // The right one, with neither an answer nor a refusal.
                format!("?state={STATE}"),
                format!("?state={STATE}&code=&error="),
            ] {
                let refused = get(V4, port, &format!("{PATH}{query}")).await;
                assert_eq!(status(&refused), 400, "{query}");
                is_refusal(&refused);
            }
            assert!(events.try_recv().is_err(), "nobody told");
            assert_eq!(status(&get(V4, port, &good()).await), 200);
            assert_eq!(events.recv().await.unwrap().kind, Kind::Caught);
        });
    }

    #[test]
    fn a_state_is_read_as_a_form_encodes_it() {
        let expected = Expected { id: String::new(), page: 0, port: 80, path: "/".into(), state: "a+/=b".into() };
        let head = |query: &str| format!("GET /?{query} HTTP/1.1\r\nHost: localhost").into_bytes();
        assert_eq!(returned(&head("state=a%2B%2F%3Db&code=1"), &expected).as_deref(), Ok("state=a%2B%2F%3Db&code=1"));
        assert_eq!(returned(&head("state=a+/=b&code=1"), &expected), Err(400), "a bare + is a space");
    }

    #[test]
    fn only_a_get_of_the_path_on_this_machine_is_a_return() {
        run(async {
            let (captures, mut events) = captures();
            let (_, port) = listening(&captures, req("127.0.0.1", 0)).await;
            let good = good();
            let own = format!("Host: 127.0.0.1:{port}\r\n");
            for (raw, want) in [
                (format!("POST {good} HTTP/1.1\r\n{own}Content-Length: 2\r\n\r\nhi"), 405),
                (format!("HEAD {good} HTTP/1.1\r\n{own}\r\n"), 405),
                (format!("GET /favicon.ico HTTP/1.1\r\n{own}\r\n"), 404),
                (format!("GET {PATH}/?state={STATE} HTTP/1.1\r\n{own}\r\n"), 404),
                (format!("GET /{good} HTTP/1.1\r\n{own}\r\n"), 404),
                (format!("GET http://127.0.0.1:{port}{good} HTTP/1.1\r\n{own}\r\n"), 400),
                (format!("GET {good} HTTP/1.1\r\n\r\n"), 400),
                (format!("GET {good} HTTP/1.1\r\nHost: evil.example:{port}\r\n\r\n"), 400),
                (format!("GET {good} HTTP/1.1\r\nHost: localhost.evil.example:{port}\r\n\r\n"), 400),
                (format!("GET {good} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"), 400),
                (format!("GET {good} HTTP/1.1\r\n{own}{own}\r\n"), 400),
                (format!("GET {good}\r\n{own}\r\n"), 400),
                (format!("GET {good} HTTP/1.9\r\n{own}\r\n"), 400),
                (format!("GET {good} HTTP/2\r\n{own}\r\n"), 400),
                ("nonsense\r\n\r\n".to_owned(), 400),
            ] {
                let refused = send(V4, port, &raw).await;
                assert_eq!(status(&refused), want, "{raw}");
                is_refusal(&refused);
            }
            assert!(events.try_recv().is_err());
            assert_eq!(status(&send(V4, port, &format!("GET {good} HTTP/1.1\r\nhOsT: LOCALHOST:{port}\r\n\r\n")).await), 200);
        });
        assert!(is_own_host("localhost", 80) && is_own_host("[::1]:80", 80) && !is_own_host("localhost", 5000));
    }

    #[test]
    fn an_oversized_query_or_head_is_refused_and_it_still_listens() {
        run(async {
            let (captures, mut events) = captures();
            let (_, port) = listening(&captures, req("127.0.0.1", 0)).await;
            let of = |len: usize| {
                let start = format!("state={STATE}&code=");
                format!("{PATH}?{start}{}", "c".repeat(len - start.len()))
            };
            for (len, want) in [(MAX_QUERY + 1, 414), (MAX_HEAD + 1, 431)] {
                let refused = get(V4, port, &of(len)).await;
                assert_eq!(status(&refused), want);
                is_refusal(&refused);
            }
            assert!(events.try_recv().is_err());
            assert_eq!(status(&get(V4, port, &of(MAX_QUERY)).await), 200);
            assert_eq!(events.recv().await.unwrap().query.unwrap().len(), MAX_QUERY);
        });
    }

    #[test]
    fn a_port_another_program_holds_is_said_at_once() {
        run(async {
            let (captures, mut events) = captures();
            for held in [V4, IpAddr::V4(Ipv4Addr::UNSPECIFIED)] {
                let other = std::net::TcpListener::bind((held, 0)).unwrap();
                let started = captures.start(req("127.0.0.1", other.local_addr().unwrap().port())).await;
                assert_eq!(started.status, Status::PortInUse, "{held}");
                assert_eq!(serde_json::to_value(&started).unwrap(), serde_json::json!({ "status": "port_in_use" }));
            }
            // `[::1]` alone held: in use for `localhost`, which may go there.
            if has_ipv6().await {
                let fixed = fixed_port().await;
                let port = fixed.port;
                let _other = std::net::TcpListener::bind((V6, port)).unwrap();
                assert_eq!(captures.start(req("localhost", port)).await.status, Status::PortInUse);
                assert!(is_closed(V4, port).await, "the half it bound is let go");
                assert_eq!(captures.start(req("127.0.0.1", port)).await.status, Status::Listening);
            }
            assert!(events.try_recv().is_err());
        });
    }

    /// What macOS asks before it binds. One socket holds the port throughout:
    /// once closed, another test could be given it, or a program just started
    /// still listen on a copy of it until its `exec`.
    #[test]
    fn a_listener_on_every_address_answers_on_loopback() {
        run(async {
            let other = TcpSocket::new_v4().unwrap();
            other.bind((Ipv4Addr::UNSPECIFIED, 0).into()).unwrap();
            let addr = SocketAddr::new(V4, other.local_addr().unwrap().port());
            assert!(!answers(addr).await, "bound, not listening");
            let _other = other.listen(1).unwrap();
            assert!(answers(addr).await);
        });
    }

    #[test]
    fn it_ends_when_its_time_runs_out() {
        run(async {
            let (captures, mut events) = captures();
            let fixed = fixed_port().await;
            let ask = Ask { ttl: Duration::from_millis(80), ..check(req("127.0.0.1", fixed.port)).ok().unwrap() };
            let started = captures.listen(ask, 0).await;
            let event = events.recv().await.unwrap();
            assert_eq!((Some(event.id), event.kind, event.query), (started.id, Kind::Timeout, None));
            assert!(is_closed(V4, started.port.unwrap()).await);
            assert!(captures.lock().open.is_empty() && captures.lock().closing.is_empty());
        });
    }

    #[test]
    fn a_cancel_frees_the_port_for_the_next() {
        run(async {
            let (captures, mut events) = captures();
            let fixed = fixed_port().await;
            let (id, port) = listening(&captures, req("localhost", fixed.port)).await;
            assert!(!captures.end("not-an-id", Kind::Cancelled, None).await);
            assert!(captures.end(&id, Kind::Cancelled, None).await);
            assert!(!captures.end(&id, Kind::Cancelled, None).await);
            assert_eq!(events.recv().await.unwrap().kind, Kind::Cancelled);
            assert!(events.try_recv().is_err());
            assert!(is_closed(V4, port).await);
            // A return just taken leaves the port free too.
            for _ in 0..3 {
                listening(&captures, req("localhost", port)).await;
                assert_eq!(status(&get(V4, port, &good()).await), 200);
                assert_eq!(events.recv().await.unwrap().kind, Kind::Caught);
            }
        });
    }

    #[test]
    fn a_newer_sign_in_takes_our_own_port_over() {
        run(async {
            let (captures, mut events) = captures();
            let fixed = fixed_port().await;
            let (old, port) = listening(&captures, req("localhost", fixed.port)).await;
            let mut newer = req("localhost", port);
            newer.state = "another-state".into();
            let (new, _) = listening(&captures, newer).await;
            let event = events.recv().await.unwrap();
            assert_eq!((event.id, event.kind), (old, Kind::Cancelled));
            assert!(event.detail.is_some());
            assert_eq!(status(&get(V4, port, &good()).await), 400, "the old state is nobody's now");
            assert_eq!(status(&get(V4, port, &format!("{PATH}?code=1&state=another-state")).await), 200);
            assert_eq!(events.recv().await.unwrap().id, new);
        });
    }

    #[test]
    fn returns_at_once_are_caught_once() {
        run(async {
            let (captures, mut events) = captures();
            let (_, port) = listening(&captures, req("127.0.0.1", 0)).await;
            let caught = Arc::new(AtomicUsize::new(0));
            let tries: Vec<_> = (0..8)
                .map(|_| {
                    let caught = caught.clone();
                    tokio::spawn(async move {
                        let Ok(mut socket) = TcpStream::connect((V4, port)).await else { return };
                        let _ = socket.write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n", good()).as_bytes()).await;
                        let mut all = Vec::new();
                        let _ = socket.read_to_end(&mut all).await;
                        if all.starts_with(b"HTTP/1.1 200 ") {
                            caught.fetch_add(1, Ordering::SeqCst);
                        }
                    })
                })
                .collect();
            for one in tries {
                one.await.unwrap();
            }
            assert_eq!(caught.load(Ordering::SeqCst), 1);
            assert_eq!(events.recv().await.unwrap().kind, Kind::Caught);
            assert!(events.try_recv().is_err());
        });
    }

    /// A browser's spare connections, open and silent, never hold up the return.
    #[test]
    fn silent_connections_do_not_hold_up_the_return() {
        run(async {
            let (captures, mut events) = captures();
            let (_, port) = listening(&captures, req("127.0.0.1", 0)).await;
            let mut spare = Vec::new();
            for _ in 0..3 * 6 {
                spare.push(TcpStream::connect((V4, port)).await.unwrap());
            }
            assert_eq!(status(&get(V4, port, &good()).await), 200);
            assert_eq!(events.recv().await.unwrap().kind, Kind::Caught);
        });
    }

    #[test]
    fn past_the_most_connections_a_return_waits_its_turn() {
        run(async {
            let (captures, mut events) = captures();
            let (_, port) = listening(&captures, req("127.0.0.1", 0)).await;
            let mut spare = Vec::new();
            for _ in 0..MAX_CONNECTIONS {
                spare.push(TcpStream::connect((V4, port)).await.unwrap());
            }
            let mut waits = tokio::spawn(async move { get(V4, port, &good()).await });
            assert!(tokio::time::timeout(Duration::from_millis(150), &mut waits).await.is_err(), "no slot, and not reset either");
            // Two: the `[::1]` listener keeps one, so the last spare waits as well.
            spare.drain(..2);
            assert_eq!(status(&waits.await.unwrap()), 200);
            assert_eq!(events.recv().await.unwrap().kind, Kind::Caught);
        });
    }

    #[test]
    fn a_refusal_lets_its_slot_go_soon() {
        run(async {
            let (captures, _events) = captures();
            let (_, port) = listening(&captures, req("127.0.0.1", 0)).await;
            // Refused, and never closed by the one who asked.
            let mut held = TcpStream::connect((V4, port)).await.unwrap();
            held.write_all(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 9999\r\n\r\n").await.unwrap();
            let asked = std::time::Instant::now();
            let mut all = Vec::new();
            held.read_to_end(&mut all).await.unwrap();
            // Writes fail once the other end is closed whole.
            while held.write_all(b"x").await.is_ok() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());
        });
    }

    #[test]
    fn a_cookie_of_any_bytes_does_not_spoil_the_return() {
        run(async {
            let (captures, mut events) = captures();
            let (_, port) = listening(&captures, req("127.0.0.1", 0)).await;
            let with = |header: &[u8]| [format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n", good()).as_bytes(), header, b"\r\n\r\n"].concat();
            assert_eq!(status(&send(V4, port, with(b"HOST: \xff")).await), 400, "a second Host, whatever it holds");
            assert_eq!(status(&send(V4, port, [b"GET /\xff HTTP/1.1\r\n".as_slice(), b"\r\n"].concat()).await), 400);
            assert_eq!(status(&send(V4, port, with(b"Cookie: other=\xff\xfe\x80")).await), 200);
            assert_eq!(events.recv().await.unwrap().kind, Kind::Caught);
        });
    }

    #[test]
    fn a_page_that_left_takes_its_captures_with_it() {
        run(async {
            let (captures, mut events) = captures();
            let (mut ports, mut ids) = (Vec::new(), Vec::new());
            for _ in 0..MAX_CAPTURES {
                let fixed = fixed_port().await;
                ids.push(listening(&captures, req("localhost", fixed.port)).await.0);
                ports.push(fixed);
            }
            // One connected before, its request sent after.
            let mut early = TcpStream::connect((V4, ports[0].port)).await.unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
            captures.page_left().await;
            for FixedPort { port, .. } in &ports {
                assert!(is_closed(V4, *port).await && is_closed(V6, *port).await, "refused: the address stays in the browser");
            }
            early.write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", good(), ports[0].port).as_bytes()).await.unwrap();
            let mut all = Vec::new();
            early.read_to_end(&mut all).await.unwrap();
            let refused = String::from_utf8(all).unwrap();
            assert_eq!(status(&refused), 400);
            is_refusal(&refused);
            // A page still there after all is told of each, once, and why.
            let mut told = Vec::new();
            while let Ok(event) = events.try_recv() {
                assert_eq!((event.kind, event.query, event.detail.as_deref()), (Kind::Cancelled, None, Some("the page is gone")));
                told.push(event.id);
            }
            told.sort();
            ids.sort();
            assert_eq!(told, ids);
            // None counts against the next page's, on the same port or another.
            listening(&captures, req("localhost", ports[0].port)).await;
            assert_eq!(status(&get(V4, ports[0].port, &good()).await), 200);
            assert_eq!(events.recv().await.unwrap().kind, Kind::Caught);
        });
    }

    /// The return is taken, and the page leaves before it is answered.
    #[test]
    fn a_return_is_never_answered_as_caught_with_no_page_to_tell() {
        run(async {
            let (tx, mut events) = mpsc::unbounded_channel::<Event>();
            let there = Arc::new(AtomicBool::new(true));
            let main = there.clone();
            let captures = Captures::new(move || main.load(Ordering::SeqCst), move |event| drop(tx.send(event)));
            let fixed = fixed_port().await;
            let (_, port) = listening(&captures, req("127.0.0.1", fixed.port)).await;
            there.store(false, Ordering::SeqCst);
            let refused = get(V4, port, &good()).await;
            assert_eq!(status(&refused), 400, "main is gone, its event not heard yet");
            is_refusal(&refused);
            assert!(is_closed(V4, port).await);
            assert!(events.try_recv().is_err());
            there.store(true, Ordering::SeqCst);
            let page = captures.lock().page;
            assert!(captures.has_page(page));
            captures.page_left().await;
            assert!(!captures.has_page(page), "nor for a page since reloaded");
        });
    }

    #[test]
    fn a_start_the_page_left_during_listens_nowhere() {
        run(async {
            let (captures, _events) = captures();
            let fixed = fixed_port().await;
            let (listeners, port) = bind(Host::Localhost, fixed.port).await.unwrap();
            let page = captures.lock().page;
            captures.page_left().await;
            let started = captures.open(check(req("localhost", port)).ok().unwrap(), page, listeners, port);
            assert_eq!(started.status, Status::Error);
            assert!(is_closed(V4, port).await && captures.lock().open.is_empty());
        });
    }

    /// Asked for just before the page is loaded again, and run just after:
    /// it is the old page's, and takes nothing from the new one's.
    #[test]
    fn a_start_asked_for_before_a_reload_is_not_the_next_pages() {
        run(async {
            let (captures, mut events) = captures();
            let fixed = fixed_port().await;
            let late = captures.start(req("localhost", fixed.port));
            captures.page_left().await;
            let (id, port) = listening(&captures, req("localhost", fixed.port)).await;
            let late = late.await;
            assert_eq!((late.status, late.id, late.detail.as_deref()), (Status::Error, None, Some("the page is gone")));
            assert!(events.try_recv().is_err(), "the new page's goes on");
            assert_eq!(status(&get(V4, port, &good()).await), 200);
            assert_eq!(events.recv().await.unwrap().id, id);
        });
        // The command reads it as the call comes in: Tauri runs an `async fn`
        // on a task of its own, some time later.
        let code = include_str!("oauth_capture.rs");
        assert!(code[..code.find("#[cfg(test)]").unwrap()].contains("pub fn oauth_capture_start("));
    }

    #[test]
    fn a_start_and_a_cancel_wait_for_a_capture_still_closing() {
        run(async {
            let (captures, _events) = captures();
            let fixed = fixed_port().await;
            let (id, port) = listening(&captures, req("localhost", fixed.port)).await;
            let taken = captures.take(&id).unwrap();
            let start = tokio::spawn({
                let captures = captures.clone();
                async move { captures.start(req("localhost", port)).await }
            });
            let cancel = tokio::spawn({
                let (captures, id) = (captures.clone(), id.clone());
                async move { captures.end(&id, Kind::Cancelled, None).await }
            });
            // Another id waits for nothing.
            assert!(!captures.end("another", Kind::Cancelled, None).await);
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(!start.is_finished() && !cancel.is_finished(), "its ports are not surely free yet");
            taken.close().await;
            assert_eq!(start.await.unwrap().status, Status::Listening);
            assert!(!cancel.await.unwrap(), "another ended it");
        });
    }

    /// What a program started just then holds until its `exec`: a copy of each listener.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_copy_of_its_listeners_does_not_keep_the_port() {
        use std::os::fd::AsFd;
        run(async {
            let (captures, _events) = captures();
            let fixed = fixed_port().await;
            let (listeners, port) = bind(Host::Localhost, fixed.port).await.unwrap();
            let copies: Vec<_> = listeners.iter().map(|l| l.as_fd().try_clone_to_owned().unwrap()).collect();
            let started = captures.open(check(req("localhost", port)).ok().unwrap(), 0, listeners, port);
            assert!(captures.end(&started.id.unwrap(), Kind::Cancelled, None).await);
            assert!(is_closed(V4, port).await && is_closed(V6, port).await);
            listening(&captures, req("localhost", port)).await;
            drop(copies);
        });
    }

    /// On several threads, as in the app: whoever ends the old one, the port is never found in use.
    #[test]
    fn a_cancel_and_a_takeover_at_once_never_find_the_port_in_use() {
        tauri::async_runtime::block_on(async {
            let race = async {
                let (captures, _events) = captures();
                let fixed = fixed_port().await;
                let (mut id, port) = listening(&captures, req("localhost", fixed.port)).await;
                for round in 0..300 {
                    let cancel = tokio::spawn({
                        let captures = captures.clone();
                        async move { captures.end(&id, Kind::Cancelled, None).await }
                    });
                    let start = tokio::spawn({
                        let captures = captures.clone();
                        async move { captures.start(req("localhost", port)).await }
                    });
                    let started = start.await.unwrap();
                    assert_eq!(started.status, Status::Listening, "round {round}: {:?}", started.detail);
                    cancel.await.unwrap();
                    id = started.id.unwrap();
                }
            };
            tokio::time::timeout(Duration::from_secs(30), race).await.expect("the test took too long");
        });
    }

    /// Linux fails every accept of a listener shut down under it.
    #[cfg(target_os = "linux")]
    #[test]
    fn one_failing_listener_leaves_the_other_and_both_end_it() {
        use std::os::fd::AsRawFd;
        run(async {
            if !has_ipv6().await {
                eprintln!("skipped: no [::1]");
                return;
            }
            let (captures, mut events) = captures();
            let (listeners, port) = bind(Host::Localhost, 0).await.unwrap();
            let fds: Vec<i32> = listeners.iter().map(|l| l.as_raw_fd()).collect();
            let break_it = |fd: i32| assert_eq!(unsafe { libc::shutdown(fd, libc::SHUT_RDWR) }, 0);
            let started = captures.open(check(req("localhost", port)).ok().unwrap(), 0, listeners, port);
            assert_eq!(started.status, Status::Listening);
            break_it(fds[1]);
            tokio::time::sleep(ACCEPT_PAUSE * ACCEPT_FAILURES * 5).await;
            assert!(events.try_recv().is_err(), "`127.0.0.1` still listens");
            assert_eq!(status(&get(V4, port, &format!("{PATH}?state=wrong")).await), 400);
            break_it(fds[0]);
            let event = events.recv().await.unwrap();
            assert_eq!((Some(event.id), event.kind), (started.id, Kind::Error));
            assert!(captures.lock().open.is_empty());
        });
    }

    #[test]
    fn only_a_missing_ipv6_is_done_without() {
        let of = |kind: ErrorKind| bind_error(&kind.into());
        assert_eq!(of(ErrorKind::AddrInUse), BindError::InUse);
        assert_eq!(of(ErrorKind::AddrNotAvailable), BindError::NoAddress);
        let denied = of(ErrorKind::PermissionDenied);
        if cfg!(windows) {
            assert_eq!(denied, BindError::InUse);
        } else {
            assert!(matches!(denied, BindError::Other(_)), "port 80");
        }
        #[cfg(unix)]
        let others = [libc::EMFILE, libc::ENOBUFS, libc::EINVAL];
        // WSAEMFILE, WSAENOBUFS, WSAEINVAL.
        #[cfg(windows)]
        let others = [10024, 10055, 10022];
        for code in NO_FAMILY {
            assert_eq!(bind_error(&std::io::Error::from_raw_os_error(*code)), BindError::NoAddress, "{code}");
        }
        for code in others {
            let err = bind_error(&std::io::Error::from_raw_os_error(code));
            assert!(matches!(err, BindError::Other(_)), "{code}");
            assert!(needs_ipv6(Host::Localhost, &err) && !needs_ipv6(Host::Ipv4, &err));
        }
        assert!(needs_ipv6(Host::Localhost, &BindError::InUse) && !needs_ipv6(Host::Localhost, &BindError::NoAddress));
    }

    #[test]
    fn at_most_eight_wait_and_quitting_closes_them_all() {
        run(async {
            let (captures, mut events) = captures();
            let mut ports = Vec::new();
            for _ in 0..MAX_CAPTURES {
                let fixed = fixed_port().await;
                listening(&captures, req("127.0.0.1", fixed.port)).await;
                ports.push(fixed);
            }
            let refused = captures.start(req("127.0.0.1", 0)).await;
            assert_eq!(refused.status, Status::Error);
            assert!(refused.id.is_none() && refused.detail.is_some());
            captures.shutdown();
            tokio::time::sleep(Duration::from_millis(50)).await;
            for FixedPort { port, .. } in &ports {
                assert!(is_closed(V4, *port).await);
            }
            assert!(events.try_recv().is_err(), "nobody told while quitting");
        });
    }

    #[test]
    fn what_is_asked_is_checked() {
        let with = |change: fn(&mut StartRequest)| {
            let mut asked = req("127.0.0.1", 1455);
            change(&mut asked);
            check(asked)
        };
        assert!(with(|_| ()).is_ok());
        let bad: [fn(&mut StartRequest); 16] = [
            |r| r.host = "0.0.0.0".into(),
            |r| r.host = "::".into(),
            |r| r.host = "192.168.1.5".into(),
            |r| r.host = "127.0.0.2".into(),
            |r| r.host = "localhost.evil.example".into(),
            |r| r.host = String::new(),
            |r| r.port = 65536,
            |r| r.path = String::new(),
            |r| r.path = "callback".into(),
            |r| r.path = "/a?b".into(),
            |r| r.path = "/a#b".into(),
            |r| r.path = "/a b\r\n".into(),
            |r| r.path = format!("/{}", "a".repeat(MAX_PATH)),
            |r| r.state = String::new(),
            |r| r.state = "a b".into(),
            |r| r.state = "a".repeat(MAX_STATE + 1),
        ];
        for (n, change) in bad.into_iter().enumerate() {
            assert!(with(change).is_err(), "{n}");
        }
        for (ttl_ms, want) in [(None, DEFAULT_TTL), (Some(0), MIN_TTL), (Some(60_000), Duration::from_secs(60)), (Some(u64::MAX), MAX_TTL)] {
            let mut asked = req("localhost", 0);
            asked.ttl_ms = ttl_ms;
            assert_eq!(check(asked).ok().unwrap().ttl, want);
        }
    }

    #[test]
    fn the_page_is_self_contained_and_never_kept() {
        let page = completion_page(&format!("code=x&state={STATE}"));
        let (head, body) = page.split_once("\r\n\r\n").unwrap();
        for header in [
            "Content-Type: text/html; charset=utf-8",
            "Cache-Control: no-store",
            "Referrer-Policy: no-referrer",
            "X-Content-Type-Options: nosniff",
            "Permissions-Policy: camera=(), geolocation=(), microphone=()",
            "Connection: close",
            &format!("Content-Security-Policy: default-src 'none'; script-src 'sha256-{SCRUB_URL_SCRIPT_SHA256}'; style-src 'sha256-{PAGE_STYLE_SHA256}'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"),
        ] {
            assert!(head.split("\r\n").any(|line| line == header), "{header}");
        }
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
        assert!(body.contains(&format!("<style>{PAGE_STYLE}</style>")) && !body.contains("style="), "no style but the one pinned");
        assert!(body.contains("<title>Sign-in received</title>"));
        let refused = failed_page();
        assert!(refused.contains("<title>Sign-in failed</title>") && refused.contains("<h1>Sign-in failed</h1><p>You can close this tab and try again in Pill.</p>"));
        for body in [body, &refused] {
            for loads in ["http", "src=", "href", "url(", "@import", STATE] {
                assert!(!body.contains(loads), "{loads}");
            }
            assert!(SCRUB_URL_SCRIPT.contains("history.replaceState(null,\"\",location.pathname.replace(/^\\/+/,\"/\"))"));
            assert!(body.ends_with(&format!("</main><script>{SCRUB_URL_SCRIPT}</script></body></html>")) && body.matches("<script").count() == 1, "no script but the one pinned");
        }
        // In Chinese it is the same page, with its own words and the script they are in.
        for (locale, lang, received, cancelled) in [(DesktopLocale::ZhCn, "zh-Hans", "已收到登录信息", "已取消登录"), (DesktopLocale::ZhTw, "zh-Hant", "已收到登入資訊", "已取消登入")] {
            let page = completion_page_in(locale, "code=1");
            let (head, body) = page.split_once("\r\n\r\n").unwrap();
            assert!(head.contains(&format!("Content-Length: {}", body.len())), "in bytes, not characters");
            assert!(body.starts_with(&format!("<!doctype html><html lang=\"{lang}\">")) && body.contains(&format!("<h1>{received}</h1>")), "{body}");
            assert!(completion_page_in(locale, "error=access_denied").contains(&format!("<title>{cancelled}</title>")));
        }
        for query in ["error=x&code=", "error=x&code=1", "code=1&error=x", "code=", ""] {
            assert!(completion_page(query).contains("<h1>Sign-in failed</h1>"), "{query}");
        }
        assert!(completion_page("code=1&error=").contains("<h1>Sign-in received</h1>"));
        // The member said no: cancelled, and nothing sent is said back.
        for query in ["error=access_denied&state=<b>x</b>", "code=1&error=access_denied"] {
            let refused = completion_page(query);
            assert!(refused.contains("<h1>Sign-in cancelled</h1>") && !refused.contains("access_denied") && !refused.contains("<b>"), "{query}");
        }
    }

    #[test]
    fn what_the_page_is_told() {
        let event = Event { id: "a".into(), kind: Kind::Caught, query: Some("code=1".into()), detail: None };
        assert_eq!(serde_json::to_value(event).unwrap(), serde_json::json!({ "id": "a", "kind": "caught", "query": "code=1" }));
        for (kind, word) in [(Kind::Timeout, "timeout"), (Kind::Cancelled, "cancelled"), (Kind::Error, "error")] {
            assert_eq!(serde_json::to_value(kind).unwrap(), word);
        }
        let started = Started { id: Some("a".into()), status: Status::Listening, port: Some(1455), detail: None };
        assert_eq!(serde_json::to_value(started).unwrap(), serde_json::json!({ "id": "a", "status": "listening", "port": 1455 }));
        // As the bridge sends it.
        let asked: StartRequest = serde_json::from_value(serde_json::json!({ "host": "localhost", "port": 1455, "path": "/auth/callback", "state": "s" })).unwrap();
        assert!(check(asked).is_ok());
    }

    #[test]
    fn the_commands_are_the_main_windows_on_the_hubs_origin_alone() {
        let text = capability(7420);
        let cap: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(cap["identifier"], "oauth-capture-7420");
        assert_eq!(cap["local"], false);
        assert_eq!(cap["windows"], serde_json::json!(["main"]));
        assert_eq!(cap["remote"]["urls"], serde_json::json!(["http://127.0.0.1:7420"]));
        assert_eq!(cap["permissions"], serde_json::json!(["allow-oauth-capture-start", "allow-oauth-capture-cancel", "core:event:allow-listen", "core:event:allow-unlisten"]));
        let parsed: tauri::utils::acl::capability::CapabilityFile = text.parse().unwrap();
        assert!(matches!(parsed, tauri::utils::acl::capability::CapabilityFile::Capability(_)));
        let manifests: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/acl-manifests.json"))).unwrap();
        let main = include_str!("main.rs");
        let handler = &main[main.find("generate_handler![").unwrap()..];
        let handler = &handler[..handler.find(']').unwrap()];
        // Ended with the page, and with the window.
        assert!(main.contains("oauth_capture::on_page_load(") && main.contains("oauth_capture::watch_main_gone(&window)"));
        for command in COMMANDS {
            let permission = format!("allow-{}", command.replace('_', "-"));
            assert_eq!(manifests["__app-acl__"]["permissions"][&permission]["commands"]["allow"], serde_json::json!([command]));
            assert!(handler.contains(&format!("oauth_capture::{command},")), "{command}");
        }
        for other in [crate::notify::capability(7420), crate::windows::capability(7420), crate::media_proxy::capability(7420)] {
            assert!(!other.contains("oauth-capture"));
        }
    }

    #[test]
    fn nothing_here_writes_to_a_log() {
        let this = include_str!("oauth_capture.rs");
        let code = &this[..this.find("#[cfg(test)]").unwrap()];
        for logs in ["eprintln!", "println!", "dbg!", "log::", "tracing::"] {
            assert!(!code.contains(logs), "{logs}");
        }
    }
}
