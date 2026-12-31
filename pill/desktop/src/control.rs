//! What the hub this app runs may know and ask of the app's own update: where
//! it stands, told as it moves, its download, and a restart that puts a staged
//! one in, now or in a moment. So every other screen of the hub (a phone, a
//! tablet, a browser) says how the update stands here, and its owner can take
//! it and restart this computer's Pill from there.
//!
//! A loopback HTTP/1.1 server for that one hub and nobody else:
//!
//! - bound to `127.0.0.1`, on a port the OS picks, before the hub is started;
//! - every request carries the token of this launch (256 random bits, in
//!   `Authorization: Bearer`), compared in constant time. The hub alone is
//!   given it, in its environment ([`Access::env`]), and takes it out of there
//!   before it starts anything of its own;
//! - `Host` is exactly this address, so a name made to resolve here is refused;
//! - a request with an `Origin` is a web page's, and is refused;
//! - a request is at most [`MAX_REQUEST`] bytes, had within [`READ_FOR`].
//!
//! `GET /updater/state` answers where the update stands ([`Snapshot`]).
//! `GET /updater/events` says it again, a line of JSON each time it moves,
//! first as it is now, with an empty line every [`BEAT`] between.
//! `POST /updater/restart` restarts Pill into the staged update, checked again
//! first as the page's own button does (`UpdaterService::ready_to_restart`):
//! `200` and the app quits [`GRACE`] later, or `409` and why not.
//!
//! Three more, each `200` with the version it is about, or `409` and why not.
//! What they ask is JSON, and each of its fields may be left out:
//!
//! - `POST /updater/download` `{auto_restart}` downloads the build found. Asked
//!   for by a person (`true`), Pill restarts into it by itself
//!   [`AUTO_RESTART_DELAY_MS`] after it is ready; else it waits there.
//! - `POST /updater/schedule_restart` `{delay_ms, auto}` begins that countdown
//!   for one that is ready. `auto`: auto-update asks it, not a person.
//! - `POST /updater/cancel_restart` `{auto}` calls the countdown off. `auto`:
//!   only one that auto-update began.
//!
//! Nothing here is ever logged: not the token, not a request.

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;
use zeroize::Zeroizing;

use crate::update::{Fault, InstallMode, Phase, UpdaterState, AUTO_RESTART_DELAY_MS, BUSY, PUT_OFF, UNPROVEN};

/// Where the hub finds this server, and the token it shows: `pill-hub` reads
/// them by these names (`crates/hub/src/desktop_control.rs`).
pub const URL_ENV: &str = "PILL_DESKTOP_CONTROL_URL";
pub const TOKEN_ENV: &str = "PILL_DESKTOP_CONTROL_TOKEN";

/// The longest request taken, its head and its body.
const MAX_REQUEST: usize = 4 * 1024;
/// How long a request may take to come whole.
const READ_FOR: Duration = Duration::from_secs(5);
/// How long an answer, or a line of the events, may take to be taken.
const WRITE_FOR: Duration = Duration::from_secs(5);
/// How often the events say they are still there.
const BEAT: Duration = Duration::from_secs(5);
/// Open connections; one more is closed at once.
const MAX_CONNECTIONS: usize = 16;
/// Between a restart taken and the app quitting: the hub tells every screen
/// that Pill is updating before it is stopped.
pub const GRACE: Duration = Duration::from_millis(150);
/// The most of a release's notes told, in bytes.
const NOTES_MOST: usize = 64 * 1024;
/// Where a build is had by hand, when the app cannot put one in itself.
const DOWNLOAD_PAGE: &str = "https://pill.dev/download";

/// Where the app's update stands, as the hub is told it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub phase: Phase,
    pub running_version: String,
    /// The newer version `phase` is about.
    pub available_version: Option<String>,
    pub release_notes: Option<String>,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub install_mode: InstallMode,
    /// A restart asked now would put the update in.
    pub can_restart: bool,
    /// This version is on probation: nothing takes its place yet.
    pub unproven: bool,
    /// Pill is being put somewhere else (`UpdaterService::hold`).
    pub held: bool,
    pub held_reason: Option<&'static str>,
    pub fault: Option<&'static str>,
    pub manual_url: Option<&'static str>,
    /// When the app restarts into it by itself, in Unix milliseconds.
    pub restart_at: Option<u64>,
    /// That restart is auto-update's, not one a person asked for: the hub may
    /// take it back.
    pub restart_auto: bool,
    /// When it last moved, in Unix milliseconds.
    pub updated_at_ms: u64,
}

impl Snapshot {
    pub fn of(state: &UpdaterState, unproven: bool, held: bool, now_ms: u64) -> Snapshot {
        let by_hand = state.install_mode != InstallMode::SelfUpdate || state.phase == Phase::Error;
        Snapshot {
            phase: state.phase,
            running_version: state.current_version.clone(),
            available_version: state.version.clone(),
            release_notes: state.notes.as_deref().map(|notes| start_of(notes, NOTES_MOST).to_owned()),
            downloaded_bytes: state.bytes_done,
            total_bytes: state.bytes_total,
            install_mode: state.install_mode,
            can_restart: state.phase == Phase::Ready && state.install_mode == InstallMode::SelfUpdate && !unproven && !held,
            unproven,
            held,
            held_reason: held.then_some(BUSY),
            fault: state.error_code,
            manual_url: by_hand.then_some(DOWNLOAD_PAGE),
            restart_at: state.restart_at,
            restart_auto: state.restart_auto,
            updated_at_ms: now_ms,
        }
    }

    /// The version a restart now would put in: what the Menu Bar offers.
    pub fn restarts_to(&self) -> Option<&str> {
        self.available_version.as_deref().filter(|_| self.can_restart)
    }

    /// The same but for when it was made.
    fn same(&self, other: &Snapshot) -> bool {
        *self == Snapshot { updated_at_ms: self.updated_at_ms, ..other.clone() }
    }
}

/// The start of `text`, at most `most` bytes, never through a character.
fn start_of(text: &str, most: usize) -> &str {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Where the update stands now, for whoever listens. The newest is always
/// there to be had: one that comes while a listener is behind takes the place
/// of the one before it.
#[derive(Clone, Debug)]
pub struct Board(Arc<watch::Sender<Snapshot>>);

impl Board {
    pub fn new(first: Snapshot) -> Board {
        Board(Arc::new(watch::channel(first).0))
    }

    /// Told to whoever listens, where it says anything new.
    pub fn show(&self, now: Snapshot) {
        self.0.send_if_modified(|was| {
            let moved = !was.same(&now);
            if moved {
                *was = now;
            }
            moved
        });
    }
}

/// Why the app did not do as it was asked: a code of its own, and the words beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub error: &'static str,
}

const NOT_READY: Refusal = Refusal { code: "not_ready", error: "no update is ready to install" };
const UNDER_WAY: Refusal = Refusal { code: "busy", error: "an update is under way" };
const SETTLING: Refusal = Refusal { code: "settling", error: "this version is still settling after the last update" };
const HELD: Refusal = Refusal { code: "held", error: "the app is being moved" };
const UNSUPPORTED: Refusal = Refusal { code: "unsupported", error: "this app does not install its own updates" };
const VERIFY_FAILED: Refusal = Refusal { code: "verify_failed", error: "the downloaded update could not be verified" };
const NO_UPDATE: Refusal = Refusal { code: "no_update", error: "there is no update to download" };
const CALLED_OFF: Refusal = Refusal { code: "put_off", error: "this update was called off" };

/// What `UpdaterService::ready_to_restart`, or one that asks for it later,
/// answered, as the hub is told it: the version it is about, or why it was
/// not done.
pub fn outcome(answer: Result<(UpdaterState, bool), String>) -> Result<String, Refusal> {
    match answer {
        Ok((state, true)) => Ok(state.version.unwrap_or_default()),
        Ok((state, false)) => Err(match state.phase {
            Phase::Downloading | Phase::Verifying | Phase::Restarting => UNDER_WAY,
            Phase::Error if state.error_code == Some(Fault::VerifyFailed.code()) => VERIFY_FAILED,
            _ => NOT_READY,
        }),
        Err(code) => Err(refused(&code, NOT_READY)),
    }
}

/// What `UpdaterService::cancel_restart` answered, as the hub is told it: the
/// version called off, or that it is too late.
pub fn called_off((state, off): (UpdaterState, bool)) -> Result<String, Refusal> {
    off.then(|| state.version.unwrap_or_default()).ok_or(UNDER_WAY)
}

/// What `UpdaterService::download` answered, as the hub is told it: the
/// version that comes, or is there already.
pub fn begun(answer: Result<UpdaterState, String>) -> Result<String, Refusal> {
    match answer {
        Ok(state) => match state.phase {
            Phase::Downloading | Phase::Verifying | Phase::Ready => Ok(state.version.unwrap_or_default()),
            Phase::Restarting => Err(UNDER_WAY),
            Phase::Error if state.error_code == Some(Fault::VerifyFailed.code()) => Err(VERIFY_FAILED),
            _ => Err(NO_UPDATE),
        },
        Err(code) => Err(refused(&code, NO_UPDATE)),
    }
}

/// The updater's own code for a refusal, as the hub is told it.
fn refused(code: &str, other: Refusal) -> Refusal {
    match code {
        UNPROVEN => SETTLING,
        BUSY => HELD,
        PUT_OFF => CALLED_OFF,
        code if code == Fault::ReadOnly.code() || code == Fault::PackageManager.code() => UNSUPPORTED,
        _ => other,
    }
}

/// The app, as this server asks it for its update. Never on an async thread.
pub trait Desk: Send + Sync + 'static {
    /// Checks the staged update again and commits to the restart
    /// ([`outcome`]). Reads the build whole: never on an async thread.
    fn restart(&self) -> Result<String, Refusal>;
    /// The restart was answered: quits, [`GRACE`] from now.
    fn leave(&self);
    /// Downloads the build found ([`begun`]).
    fn download(&self, auto_restart: bool) -> Result<String, Refusal>;
    /// Restarts by itself in `delay_ms` ([`outcome`]).
    fn schedule_restart(&self, delay_ms: u64, auto: bool) -> Result<String, Refusal>;
    /// Calls that off ([`called_off`]).
    fn cancel_restart(&self, auto: bool) -> Result<String, Refusal>;
}

/// What a request asks beside its path: nothing of it need be said.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Asked {
    auto_restart: bool,
    delay_ms: Option<u64>,
    auto: bool,
}

impl Asked {
    fn read(body: &[u8]) -> Option<Asked> {
        if body.is_empty() {
            return Some(Asked::default());
        }
        serde_json::from_slice(body).ok()
    }
}

/// Where the hub finds this server and the token it shows.
#[derive(Clone)]
pub struct Access {
    port: u16,
    token: Zeroizing<String>,
}

/// Never the token.
impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Access").field("port", &self.port).finish_non_exhaustive()
    }
}

impl Access {
    /// What the hub's environment says of it.
    pub fn env(&self) -> [(String, String); 2] {
        [(URL_ENV.to_owned(), format!("http://127.0.0.1:{}", self.port)), (TOKEN_ENV.to_owned(), self.token.to_string())]
    }

    fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }
}

/// The server, its port taken and not answering yet ([`Bound::serve`]).
pub struct Bound {
    listener: std::net::TcpListener,
    access: Access,
}

/// Takes a port of `127.0.0.1` and makes this launch's token.
pub fn bind() -> std::io::Result<Bound> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let mut secret = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *secret).map_err(|err| std::io::Error::other(err.to_string()))?;
    let token = Zeroizing::new(secret.iter().map(|b| format!("{b:02x}")).collect::<String>());
    Ok(Bound { listener, access: Access { port, token } })
}

impl Bound {
    pub fn access(&self) -> Access {
        self.access.clone()
    }

    /// Answers the hub for as long as the app runs. On an async runtime.
    pub async fn serve(self, board: Board, desk: Arc<dyn Desk>) {
        let Ok(listener) = TcpListener::from_std(self.listener) else { return };
        let access = Arc::new(self.access);
        let open = Arc::new(AtomicUsize::new(0));
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                // Out of descriptors, or reset before it was taken: wait a little rather than spin.
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            };
            let slot = Slot::take(&open);
            if slot.is_none() {
                continue;
            }
            let (access, board, desk) = (access.clone(), board.clone(), desk.clone());
            tokio::spawn(async move {
                let _slot = slot;
                answer(&mut socket, &access, &board, desk).await;
                let _ = socket.shutdown().await;
            });
        }
    }
}

/// One of the [`MAX_CONNECTIONS`] connections, given back when dropped.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(open: &Arc<AtomicUsize>) -> Option<Slot> {
        let slot = Slot(open.clone());
        (open.fetch_add(1, Ordering::SeqCst) < MAX_CONNECTIONS).then_some(slot)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A request's line and headers.
struct Head {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

impl Head {
    fn parse(bytes: &[u8]) -> Option<Head> {
        let text = std::str::from_utf8(bytes).ok()?;
        let mut lines = text.split("\r\n");
        // A line end of any other kind: read two ways by two servers, so by neither.
        if lines.clone().any(|line| line.contains(['\r', '\n'])) {
            return None;
        }
        let mut request = lines.next()?.split(' ');
        let (method, path, version) = (request.next()?, request.next()?, request.next()?);
        if request.next().is_some() || !version.starts_with("HTTP/1.") || !path.starts_with('/') {
            return None;
        }
        let mut headers = Vec::new();
        for line in lines.filter(|line| !line.is_empty()) {
            let (name, value) = line.split_once(':')?;
            // A folded line, or a space before the colon: read two ways by two servers, so by neither.
            if name.is_empty() || name.contains(|c: char| c.is_whitespace()) {
                return None;
            }
            headers.push((name.to_owned(), value.trim().to_owned()));
        }
        Some(Head { method: method.to_owned(), path: path.to_owned(), headers })
    }

    fn has(&self, name: &str) -> bool {
        self.headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
    }

    /// The header `name`, when it is there exactly once.
    fn once(&self, name: &str) -> Option<&str> {
        let mut found = self.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name));
        let (_, value) = found.next()?;
        found.next().is_none().then_some(value)
    }
}

/// Whether the hub sent this: 403 for what a web page or a name made to
/// resolve here would send, 401 without the token.
fn admit(head: &Head, access: &Access) -> Result<(), u16> {
    if head.once("host") != Some(access.host().as_str()) || head.has("origin") {
        return Err(403);
    }
    let shown = head.once("authorization").and_then(|value| value.strip_prefix("Bearer ")).unwrap_or_default();
    if bool::from(shown.as_bytes().ct_eq(access.token.as_bytes())) {
        Ok(())
    } else {
        Err(401)
    }
}

/// One request, whole: its head and its body; or the status it is refused
/// with, before its body is read. `None`: the caller went, or was too slow.
async fn take_request(socket: &mut (impl AsyncRead + Unpin), access: &Access) -> Option<Result<(Head, Vec<u8>), u16>> {
    let mut bytes = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let ends = loop {
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if bytes.len() >= MAX_REQUEST {
            return Some(Err(431));
        }
        let room = chunk.len().min(MAX_REQUEST - bytes.len());
        match socket.read(&mut chunk[..room]).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
        }
    };
    let Some(head) = Head::parse(&bytes[..ends - 4]) else { return Some(Err(400)) };
    if let Err(status) = admit(&head, access) {
        return Some(Err(status));
    }
    let body = match (head.has("transfer-encoding"), head.has("content-length")) {
        (true, _) => return Some(Err(400)),
        (false, false) => 0,
        (false, true) => match head.once("content-length").and_then(|n| n.parse::<usize>().ok()) {
            Some(n) => n,
            None => return Some(Err(400)),
        },
    };
    if body > MAX_REQUEST - ends {
        return Some(Err(413));
    }
    while bytes.len() < ends + body {
        let room = chunk.len().min(ends + body - bytes.len());
        match socket.read(&mut chunk[..room]).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
        }
    }
    Some(Ok((head, bytes[ends..ends + body].to_vec())))
}

async fn answer(socket: &mut (impl AsyncRead + AsyncWrite + Unpin), access: &Access, board: &Board, desk: Arc<dyn Desk>) {
    let Ok(Some(request)) = tokio::time::timeout(READ_FOR, take_request(socket, access)).await else { return };
    let (head, body) = match request {
        Ok(asked) => asked,
        Err(status) => {
            say(socket, status, &serde_json::json!({ "ok": false })).await;
            return;
        }
    };
    match (head.method.as_str(), head.path.as_str()) {
        ("GET", "/updater/state") => {
            let now = board.0.borrow().clone();
            say(socket, 200, &now).await;
        }
        ("GET", "/updater/events") => events(socket, board.0.subscribe()).await,
        ("POST", "/updater/restart") => {
            let asked = desk.clone();
            let answered = tokio::task::spawn_blocking(move || asked.restart()).await;
            match answered {
                Ok(Ok(version)) => {
                    say(socket, 200, &serde_json::json!({ "ok": true, "version": version })).await;
                    // Heard or not: the restart is under way.
                    desk.leave();
                }
                Ok(Err(why)) => {
                    say(socket, 409, &serde_json::json!({ "ok": false, "code": why.code, "error": why.error })).await;
                }
                Err(_) => {
                    say(socket, 500, &serde_json::json!({ "ok": false })).await;
                }
            }
        }
        ("POST", path @ ("/updater/download" | "/updater/schedule_restart" | "/updater/cancel_restart")) => {
            let Some(asked) = Asked::read(&body) else {
                say(socket, 400, &serde_json::json!({ "ok": false })).await;
                return;
            };
            let path = path.to_owned();
            let answered = tokio::task::spawn_blocking(move || match path.as_str() {
                "/updater/download" => desk.download(asked.auto_restart),
                "/updater/schedule_restart" => desk.schedule_restart(asked.delay_ms.unwrap_or(AUTO_RESTART_DELAY_MS), asked.auto),
                _ => desk.cancel_restart(asked.auto),
            });
            match answered.await {
                Ok(Ok(version)) => say(socket, 200, &serde_json::json!({ "ok": true, "version": version })).await,
                Ok(Err(why)) => say(socket, 409, &serde_json::json!({ "ok": false, "code": why.code, "error": why.error })).await,
                Err(_) => say(socket, 500, &serde_json::json!({ "ok": false })).await,
            };
        }
        (_, "/updater/state" | "/updater/events" | "/updater/restart" | "/updater/download" | "/updater/schedule_restart" | "/updater/cancel_restart") => {
            say(socket, 405, &serde_json::json!({ "ok": false })).await;
        }
        _ => {
            say(socket, 404, &serde_json::json!({ "ok": false })).await;
        }
    }
}

/// Where the update stands, now and each time it moves, until the hub goes.
async fn events(socket: &mut (impl AsyncRead + AsyncWrite + Unpin), mut moves: watch::Receiver<Snapshot>) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n";
    if !write(socket, head.as_bytes()).await {
        return;
    }
    let mut next = Some(moves.borrow_and_update().clone());
    loop {
        let line = match next.take() {
            Some(snapshot) => match serde_json::to_string(&snapshot) {
                Ok(json) => format!("{json}\n"),
                Err(_) => return,
            },
            None => "\n".to_owned(),
        };
        if !write(socket, line.as_bytes()).await {
            return;
        }
        match hear(socket, &mut moves).await {
            Heard::Moved => next = Some(moves.borrow_and_update().clone()),
            Heard::Nothing => {}
            Heard::Gone => return,
        }
    }
}

/// What came first while the events wait.
enum Heard {
    /// The update moved.
    Moved,
    /// Nothing for a [`BEAT`].
    Nothing,
    /// The hub went (it has nothing more to say, so whatever it sends ends
    /// this too), or the app is going.
    Gone,
}

async fn hear(socket: &mut (impl AsyncRead + Unpin), moves: &mut watch::Receiver<Snapshot>) -> Heard {
    let mut unread = [0u8; 64];
    let mut gone = pin!(socket.read(&mut unread));
    let mut moved = pin!(moves.changed());
    let mut beat = pin!(tokio::time::sleep(BEAT));
    std::future::poll_fn(|cx| {
        if gone.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Heard::Gone);
        }
        if let Poll::Ready(moved) = moved.as_mut().poll(cx) {
            return Poll::Ready(if moved.is_ok() { Heard::Moved } else { Heard::Gone });
        }
        beat.as_mut().poll(cx).map(|()| Heard::Nothing)
    })
    .await
}

async fn say(socket: &mut (impl AsyncWrite + Unpin), status: u16, body: &impl Serialize) -> bool {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Content Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Internal Server Error",
    };
    let body = serde_json::to_string(body).unwrap_or_else(|_| "{}".to_owned());
    let head = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n", body.len());
    write(socket, format!("{head}{body}").as_bytes()).await
}

/// Whether `bytes` were taken, in time.
async fn write(socket: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) -> bool {
    let sent = async {
        socket.write_all(bytes).await?;
        socket.flush().await
    };
    matches!(tokio::time::timeout(WRITE_FOR, sent).await, Ok(Ok(())))
}

#[cfg(test)]
mod tests;
