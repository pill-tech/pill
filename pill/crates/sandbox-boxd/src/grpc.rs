//! boxd's API over gRPC-Web, HTTP/1.1 and the SDK's TLS: no HTTP/2 stack,
//! no `protoc`, no OpenSSL. Every RPC is a `POST` to
//! `<base>/boxd.api.v1.BoxdApi/<Method>` whose body is length-prefixed
//! frames (`[u8 flags][u32 big-endian length][message]`); the answer's
//! frames are messages, then a trailer frame (`flags & 0x80`) holding
//! `grpc-status` and `grpc-message`. A refusal before any message may
//! come as headers alone (trailers-only). boxd's proxy serves it on the
//! same `:9443` as native gRPC (`tonic-web`), `Exec` included, half-duplex:
//! every request frame is sent, then the answer streams back.
//!
//! The account's `bxd_` key never goes there: it is exchanged at the console
//! (`POST https://app.<zone>/api/v1/auth/token`) for a short JWT, sent as
//! `authorization: Bearer <jwt>`. Both are held as secrets. The exchange is
//! rate-limited, and each call is its own process, so the JWT is kept
//! between calls in a file only this user reads ([`JwtCache`]) until a
//! minute before it expires.

use crate::held;
use crate::net::{network, next_data, open, HttpClient, Net, CONNECT};
use http_body_util::Full;
use hyper::body::Bytes;
use hyper::{HeaderMap, Request};
use pill_sandbox_sdk::http::{answer_hiding, check_base, ApiError, Provider};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The service every RPC is a method of.
pub const SERVICE: &str = "boxd.api.v1.BoxdApi";
/// The API-key exchange, on the console's origin.
pub const EXCHANGE_PATH: &str = "/api/v1/auth/token";
/// A frame whose payload is compressed (never asked for here).
pub const COMPRESSED: u8 = 0x01;
/// The answer's trailers.
pub const TRAILER: u8 = 0x80;
/// The most of one frame read.
pub const FRAME_MOST: usize = 16 * 1024 * 1024;
/// The most of an answer read: a synced work tree arrives in one.
pub const ANSWER_MOST: usize = pill_sandbox_sdk::http::ANSWER_MOST;
const USER_AGENT: &str = concat!("pill-sandbox-boxd/", env!("CARGO_PKG_VERSION"));

/// boxd as its errors name it. 402 is `payment_required` and 429
/// `rate_limited` (Protocol v1.2).
pub static BOXD: Provider = Provider { name: "boxd", passed_on: &[], v12_codes: true };

/// `message` in one request frame.
pub fn frame(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + message.len());
    out.push(0);
    out.extend_from_slice(&(message.len() as u32).to_be_bytes());
    out.extend_from_slice(message);
    out
}

/// Frames taken off an answer as its bytes arrive. A head that says more
/// than [`FRAME_MOST`], or a compressed frame, is refused at once.
#[derive(Debug, Default)]
pub struct Deframer {
    buf: Vec<u8>,
}

impl Deframer {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole frame: its flags and payload.
    pub fn next_frame(&mut self) -> Result<Option<(u8, Vec<u8>)>, String> {
        if self.buf.len() < 5 {
            return Ok(None);
        }
        let flags = self.buf[0];
        let len = u32::from_be_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]) as usize;
        if len > FRAME_MOST {
            return Err(format!("a frame of {len} bytes is past the {FRAME_MOST} this plugin reads"));
        }
        if flags & COMPRESSED != 0 {
            return Err("a frame came compressed, which was never asked for".into());
        }
        if self.buf.len() < 5 + len {
            return Ok(None);
        }
        let payload = self.buf[5..5 + len].to_vec();
        self.buf.drain(..5 + len);
        Ok(Some((flags, payload)))
    }

    pub fn pending(&self) -> usize {
        self.buf.len()
    }
}

/// A gRPC status code's name.
pub fn code_name(code: u32) -> &'static str {
    match code {
        0 => "ok",
        1 => "cancelled",
        2 => "unknown",
        3 => "invalid_argument",
        4 => "deadline_exceeded",
        5 => "not_found",
        6 => "already_exists",
        7 => "permission_denied",
        8 => "resource_exhausted",
        9 => "failed_precondition",
        10 => "aborted",
        11 => "out_of_range",
        12 => "unimplemented",
        13 => "internal",
        14 => "unavailable",
        15 => "data_loss",
        16 => "unauthenticated",
        _ => "unknown",
    }
}

/// The HTTP status a gRPC code stands for (as Connect and gRPC-gateway map
/// them), so the SDK tells it as the spec's code: `unauthenticated` and
/// `permission_denied` are `unauthorized`, `not_found` is `not_found`,
/// `resource_exhausted` is `rate_limited`.
pub fn http_status(code: u32) -> u16 {
    match code {
        1 => 408,
        3 | 9 | 11 => 400,
        4 => 504,
        5 => 404,
        6 | 10 => 409,
        7 => 403,
        8 => 429,
        12 => 501,
        14 => 503,
        16 => 401,
        _ => 500,
    }
}

/// `grpc-message`, percent-decoded as gRPC sends it.
pub fn percent_decode(raw: &str) -> String {
    let b = raw.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A trailer frame's `key: value` lines, keys lowercased.
pub fn trailers(payload: &[u8]) -> BTreeMap<String, String> {
    String::from_utf8_lossy(payload)
        .split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect()
}

/// A non-OK status as the SDK's error, its message hiding `secrets`.
pub fn status_error(code: u32, message: &str, secrets: &[&str]) -> ApiError {
    let said: String = pill_sandbox_sdk::redact_secrets(&percent_decode(message), secrets).chars().take(500).collect();
    ApiError::Status { provider: &BOXD, status: http_status(code), code: code_name(code).to_owned(), message: said, body: Value::Null }
}

/// A status as it came, from headers or a trailer: `None` when it said none.
fn status_of(map: impl Fn(&str) -> Option<String>) -> Option<(u32, String)> {
    let code = map("grpc-status")?;
    let code = code.trim().parse::<u32>().unwrap_or(2);
    Some((code, map("grpc-message").unwrap_or_default()))
}

/// What an RPC answered: its messages, and whether it ran out of time
/// first (what came by then is kept).
#[derive(Debug, Default)]
pub struct Answer {
    pub messages: Vec<Vec<u8>>,
    pub timed_out: bool,
    /// boxd never took the call: no connection was made, or what answered
    /// was a web page that refused it (an HTTP status under 500).
    pub not_taken: bool,
}

/// An RPC that failed, and whether any of its answer's messages had
/// arrived first (an `Exec` that streamed output before it was refused),
/// or boxd never took it ([`Answer::not_taken`]).
#[derive(Debug)]
pub struct ReadError {
    pub err: ApiError,
    pub partial: bool,
    pub not_taken: bool,
}

/// Reads an answer's frames as they arrive until its trailers, or until
/// `budget` runs out (then what came is kept and `timed_out` set).
async fn read(client: HttpClient, req: Request<Full<Bytes>>, budget: Duration, secrets: Vec<String>) -> Result<Answer, ReadError> {
    let mut answer = Answer::default();
    match read_into(client, req, budget, secrets, &mut answer).await {
        Ok(()) => Ok(answer),
        Err(err) => Err(ReadError { err, partial: !answer.messages.is_empty(), not_taken: answer.not_taken }),
    }
}

/// [`read`]'s work, its messages kept in `answer` as they arrive.
async fn read_into(client: HttpClient, req: Request<Full<Bytes>>, budget: Duration, secrets: Vec<String>, answer: &mut Answer) -> Result<(), ApiError> {
    let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let until = tokio::time::Instant::now() + budget;
    let res = match tokio::time::timeout_at(until, open(&client, &BOXD, req)).await {
        Ok(Ok(res)) => res,
        Ok(Err(failed)) => {
            answer.not_taken = !failed.connected;
            return Err(failed.err);
        }
        Err(_) => {
            answer.timed_out = true;
            return Ok(());
        }
    };
    let (head, mut body) = res.into_parts();
    let header = |headers: &HeaderMap, key: &str| headers.get(key).and_then(|v| v.to_str().ok()).map(str::to_owned);
    // Trailers-only: a refusal before any message.
    if let Some((code, message)) = status_of(|k| header(&head.headers, k)) {
        if code != 0 {
            return Err(status_error(code, &message, &held));
        }
    }
    // Not gRPC at all (no `grpc-status`): a web page, a proxy, the wrong
    // port. Its HTTP status says nothing of the machine: a 404 here is
    // never "not found", so `network`, never a machine told gone.
    let status = head.status.as_u16();
    if status != 200 {
        answer.not_taken = status < 500;
        return Err(network(&BOXD, format!("boxd answered HTTP {status}, not gRPC-Web: is the URL boxd's API (port {API_PORT})?")));
    }
    let bad = |why: String| network(&BOXD, format!("boxd's answer could not be read: {why}"));
    let mut frames = Deframer::default();
    let mut total = 0usize;
    loop {
        let piece = match tokio::time::timeout_at(until, next_data(&mut body, &BOXD)).await {
            Ok(piece) => piece?,
            Err(_) => {
                answer.timed_out = true;
                return Ok(());
            }
        };
        let Some(data) = piece else { break };
        total += data.len();
        if total > ANSWER_MOST + FRAME_MOST {
            return Err(bad(format!("it is past {} MiB", ANSWER_MOST / (1024 * 1024))));
        }
        frames.push(&data);
        while let Some((flags, payload)) = frames.next_frame().map_err(bad)? {
            if flags & TRAILER != 0 {
                let t = trailers(&payload);
                return match status_of(|k| t.get(k).cloned()) {
                    Some((0, _)) => Ok(()),
                    Some((4, _)) => {
                        // boxd's own deadline: the call ran past its time.
                        answer.timed_out = true;
                        Ok(())
                    }
                    Some((code, message)) => Err(status_error(code, &message, &held)),
                    None => Err(bad("its trailers hold no status".into())),
                };
            }
            answer.messages.push(payload);
        }
    }
    if frames.pending() > 0 {
        return Err(bad("it was cut short in a frame".into()));
    }
    // HTTP/1.1 trailers in headers (a server that sends them so).
    Err(bad("it ended without its status".into()))
}

/// The port boxd serves its API on: a URL that names none means it, as
/// boxd's SDKs and CLI take it (443 is the cluster's website and console,
/// which answer an RPC with a 404).
pub const API_PORT: u16 = 9443;

/// `base` with [`API_PORT`] when it names no port (upstream
/// `_urls.py::_with_port`): `https://boxd.sh` is `https://boxd.sh:9443`,
/// `https://[::1]` `https://[::1]:9443`; one with a port, or a path, as is.
pub fn with_api_port(base: &str) -> String {
    let url = base.trim_end_matches('/');
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    if rest.is_empty() || rest.contains('/') {
        return url.to_owned();
    }
    let has_port = if rest.starts_with('[') { rest.contains("]:") } else { rest.contains(':') };
    if has_port {
        url.to_owned()
    } else {
        format!("{scheme}://{rest}:{API_PORT}")
    }
}

/// A `Retry-After` in seconds (an HTTP date is not waited on), at most 30.
pub fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let secs: u64 = headers.get("retry-after")?.to_str().ok()?.trim().parse().ok()?;
    Some(Duration::from_secs(secs.min(30)))
}

/// The console's origin for a gRPC base URL, as boxd's SDKs derive it: the
/// port dropped and `app.` in front (`https://boxd.sh:9443` is
/// `https://app.boxd.sh`); a loopback or IP address, or a host already
/// `app.`, as given.
pub fn console_base(base: &str) -> String {
    let url = base.trim_end_matches('/');
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (s, r),
        None => return url.to_owned(),
    };
    let host = rest.split('/').next().unwrap_or("");
    let bare = if host.starts_with('[') { host.split(']').next().map(|h| format!("{h}]")).unwrap_or_default() } else { host.split(':').next().unwrap_or("").to_owned() };
    let is_ip = bare.starts_with('[') || bare.parse::<std::net::Ipv4Addr>().is_ok();
    if bare == "localhost" || is_ip || host.starts_with("app.") {
        return format!("{scheme}://{host}");
    }
    format!("https://app.{bare}")
}

/// Where the exchanged JWT is kept between calls: this folder, else the
/// system's temporary folder (`TMPDIR`).
pub const JWT_DIR_VAR: &str = "PILL_SANDBOX_BOXD_JWT_DIR";
/// A cached JWT is used until this long before it expires.
pub const JWT_MARGIN: Duration = Duration::from_secs(60);
/// A cached JWT that says no expiry is used this long after it was kept.
pub const JWT_UNDATED: Duration = Duration::from_secs(300);
/// The most of a cache file read: a JWT is far shorter.
const JWT_FILE_MOST: u64 = 16 * 1024;
/// How often a rate-limited exchange (429) is asked again.
pub const EXCHANGE_RETRIES: u32 = 3;

/// The cache file for the JWT of `key` at `console`: named by a SHA-256 of
/// the two (never the key, nor any part of it a reader could use).
pub fn jwt_cache_path(dir: &Path, console: &str, key: &str) -> PathBuf {
    let digest = Sha256::new().chain_update(console.as_bytes()).chain_update([0u8]).chain_update(key.as_bytes()).finalize();
    let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    dir.join(format!("pill-boxd-jwt-{hex}.tok"))
}

/// A JWT's `exp` (seconds since 1970), read off its payload unverified:
/// only to know when to stop using it.
pub fn jwt_exp(jwt: &str) -> Option<u64> {
    use base64::Engine;
    let payload = jwt.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let claims: Value = serde_json::from_slice(&bytes).ok()?;
    let exp = claims.get("exp")?;
    exp.as_u64().or_else(|| exp.as_f64().filter(|e| e.is_finite() && *e >= 0.0).map(|e| e as u64))
}

/// Whether a JWT kept `age` ago may still be used at `now_s` for a call of
/// up to `need`: until `need` plus [`JWT_MARGIN`] before its `exp` (so it
/// never expires mid-call), or for [`JWT_UNDATED`] when it says none.
pub fn jwt_usable(jwt: &str, now_s: u64, age: Duration, need: Duration) -> bool {
    match jwt_exp(jwt) {
        Some(exp) => now_s.saturating_add(need.as_secs()).saturating_add(JWT_MARGIN.as_secs()) < exp,
        None => age < JWT_UNDATED,
    }
}

/// A JWT as boxd's exchange gives one: printable, no spaces.
fn jwt_shaped(jwt: &str) -> bool {
    !jwt.is_empty() && jwt.bytes().all(|b| b.is_ascii_graphic())
}

/// The JWT kept between calls: a file of this user's alone (mode `0600`,
/// written whole by a rename), read back only when it is a regular file,
/// not a link, owned by this user, and readable by no one else.
#[derive(Debug, Clone)]
pub struct JwtCache {
    pub path: PathBuf,
}

impl JwtCache {
    pub fn new(path: PathBuf) -> JwtCache {
        JwtCache { path }
    }

    /// The JWT kept, when it is safe to read and still usable for a call
    /// of up to `need`.
    #[cfg(unix)]
    pub fn load(&self, need: Duration) -> Option<String> {
        use std::io::Read;
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let first = std::fs::symlink_metadata(&self.path).ok()?;
        // SAFETY: geteuid cannot fail and touches nothing.
        let me = unsafe { libc::geteuid() };
        let safe = |m: &std::fs::Metadata| m.file_type().is_file() && m.uid() == me && m.mode() & 0o077 == 0 && m.len() <= JWT_FILE_MOST;
        if !safe(&first) {
            return None;
        }
        // Never through a link, and never blocking on a FIFO put in its
        // place: a cache file squatted on in a shared folder only costs an
        // exchange per call.
        let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&self.path).ok()?;
        // The file opened is the one looked at, not one put in its place.
        let opened = file.metadata().ok()?;
        if !safe(&opened) || opened.ino() != first.ino() || opened.dev() != first.dev() {
            return None;
        }
        let mut text = String::new();
        file.take(JWT_FILE_MOST).read_to_string(&mut text).ok()?;
        let jwt = text.trim().to_owned();
        if !jwt_shaped(&jwt) {
            return None;
        }
        let now = SystemTime::now();
        let age = opened.modified().ok().and_then(|at| now.duration_since(at).ok()).unwrap_or(Duration::MAX);
        let now_s = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        if !jwt_usable(&jwt, now_s, age, need) {
            self.forget();
            return None;
        }
        Some(jwt)
    }

    #[cfg(not(unix))]
    pub fn load(&self, _need: Duration) -> Option<String> {
        None
    }

    /// Keeps `jwt`, best effort: a sibling file made for this user alone,
    /// then renamed over the cache file, so a reader never sees half of it.
    #[cfg(unix)]
    pub fn keep(&self, jwt: &str) {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let mut name = self.path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{}.{nanos}.new", std::process::id()));
        let temp = self.path.with_file_name(name);
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&temp)
            .and_then(|mut file| file.write_all(jwt.as_bytes()))
            .and_then(|()| std::fs::rename(&temp, &self.path));
        if written.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
    }

    #[cfg(not(unix))]
    pub fn keep(&self, _jwt: &str) {}

    /// The kept JWT dropped (boxd refused it, or it expired).
    pub fn forget(&self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The wait before asking a rate-limited exchange again when boxd says
/// none: 1, 2, then 4 seconds, and up to a quarter second more.
pub fn exchange_backoff(retry: u32) -> Duration {
    let jitter = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos() % 250).unwrap_or(0);
    Duration::from_secs(1 << retry.min(4)) + Duration::from_millis(u64::from(jitter))
}

/// A command's client of boxd: the address, the key, and the JWT it is
/// exchanged for (or finds kept from an earlier call) on the first call.
pub struct Boxd {
    net: Net,
    base: String,
    console: String,
    key: String,
    jwt: RefCell<Option<String>>,
    /// Whether the JWT held came from the cache, not this call's exchange.
    cached: Cell<bool>,
    cache: Option<JwtCache>,
    /// See [`Boxd::may_have_taken`].
    taken: Cell<bool>,
}

impl Boxd {
    /// A client of the boxd at `base` (`https://boxd.sh:9443`, or a
    /// self-hosted one) with its `bxd_` key. Plain `http://` is refused
    /// unless it is a loopback address.
    pub fn new(base: &str, key: &str) -> Result<Boxd, String> {
        // The console from the URL as given; the API on its port.
        let console = console_base(base);
        let base = with_api_port(base);
        check_base(&base)?;
        check_base(&console)?;
        let dir = std::env::var_os(JWT_DIR_VAR).filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let cache = Some(JwtCache::new(jwt_cache_path(&dir, &console, key)));
        Ok(Boxd { net: Net::new(CONNECT)?, base, console, key: key.to_owned(), jwt: RefCell::new(None), cached: Cell::new(false), cache, taken: Cell::new(false) })
    }

    /// The JWT kept and held dropped: boxd refused it.
    fn forget_jwt(&self) {
        *self.jwt.borrow_mut() = None;
        self.cached.set(false);
        if let Some(cache) = &self.cache {
            cache.forget();
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// Whether boxd may have taken the last call, so one that failed with no
    /// answer may have been done all the same. Not when it never left (the
    /// key's exchange failed, or no connection was made within [`CONNECT`]),
    /// nor when a web page refused it. A call whose own time ran out first,
    /// still connecting, may have been.
    pub fn may_have_taken(&self) -> bool {
        self.taken.get()
    }

    fn secrets(&self) -> Vec<String> {
        let mut held = vec![self.key.clone()];
        held.extend(self.jwt.borrow().iter().cloned());
        held
    }

    /// The JWT, held as a secret: the one kept from an earlier call while
    /// it is usable, else exchanged for the key before `until` and kept.
    /// The exchange is rate-limited per address: a 429 is asked again up to
    /// [`EXCHANGE_RETRIES`] times, after its `Retry-After` (else
    /// [`exchange_backoff`]), each when that still ends before `until`
    /// (upstream `auth.ts#exchange`).
    fn jwt(&self, until: Instant) -> Result<String, ApiError> {
        if let Some(jwt) = self.jwt.borrow().as_ref() {
            return Ok(jwt.clone());
        }
        let need = until.saturating_duration_since(Instant::now());
        if let Some(jwt) = self.cache.as_ref().and_then(|cache| cache.load(need)) {
            // Hidden from every answer before it is used, as an exchanged one.
            held::hold(&jwt);
            *self.jwt.borrow_mut() = Some(jwt.clone());
            self.cached.set(true);
            return Ok(jwt);
        }
        let mut retries = 0;
        let got = loop {
            let left = until.saturating_duration_since(Instant::now());
            if left < Duration::from_millis(200) {
                return Err(network(&BOXD, "no time was left to exchange the key".into()));
            }
            let req = Request::builder()
                .method("POST")
                .uri(format!("{}{EXCHANGE_PATH}", self.console))
                .header("Content-Type", "application/json")
                .header("Accept", "application/json")
                .header("User-Agent", USER_AGENT)
                .body(Full::new(Bytes::from(json!({ "api_key": self.key }).to_string())))
                .map_err(|err| network(&BOXD, format!("the key's exchange could not be asked: {err}")))?;
            let got = self.net.send(&BOXD, req, left.min(pill_sandbox_sdk::deadline::REQUEST), 64 * 1024)?;
            if got.status == 429 && retries < EXCHANGE_RETRIES {
                let wait = retry_after(&got.headers).unwrap_or_else(|| exchange_backoff(retries));
                if wait + Duration::from_millis(500) < until.saturating_duration_since(Instant::now()) {
                    retries += 1;
                    std::thread::sleep(wait);
                    continue;
                }
            }
            break got;
        };
        let answer = answer_hiding(&BOXD, got.status, &got.body, &[self.key.as_str()])?;
        let token = answer.get("token").and_then(Value::as_str).map(str::trim).unwrap_or("");
        if !jwt_shaped(token) {
            return Err(ApiError::Status { provider: &BOXD, status: 502, code: pill_sandbox_sdk::codes::BAD_ANSWER.into(), message: "boxd's key exchange gave no token".into(), body: Value::Null });
        }
        held::hold(token);
        *self.jwt.borrow_mut() = Some(token.to_owned());
        self.cached.set(false);
        if let Some(cache) = &self.cache {
            cache.keep(token);
        }
        Ok(token.to_owned())
    }

    fn request(&self, method: &str, frames: &[Vec<u8>], budget: Duration, jwt: &str) -> Result<Request<Full<Bytes>>, ApiError> {
        Request::builder()
            .method("POST")
            .uri(format!("{}/{SERVICE}/{method}", self.base))
            .header("Content-Type", "application/grpc-web+proto")
            .header("Accept", "application/grpc-web+proto")
            .header("X-Grpc-Web", "1")
            .header("Authorization", format!("Bearer {jwt}"))
            .header("Grpc-Timeout", format!("{}m", budget.as_millis().clamp(1, 99_999_999)))
            .header("User-Agent", USER_AGENT)
            .body(Full::new(Bytes::from(frames.concat())))
            .map_err(|err| network(&BOXD, format!("the request could not be made: {err}")))
    }

    /// One unary RPC: its answer message.
    pub fn unary(&self, method: &str, message: Vec<u8>, within: Duration) -> Result<Vec<u8>, ApiError> {
        let answer = self.call(method, vec![frame(&message)], within)?;
        if answer.timed_out {
            return Err(network(&BOXD, format!("`{method}` had no answer within {} s", within.as_secs())));
        }
        answer.messages.into_iter().next_back().ok_or_else(|| network(&BOXD, format!("boxd's `{method}` answered no message")))
    }

    /// An RPC's request frames sent whole, its answer read: all of it, the
    /// key's exchange included, within `budget`. A kept JWT boxd refuses
    /// (`unauthenticated`: revoked, or its signing key turned) is dropped,
    /// and the call asked once more with a fresh exchange, time allowing,
    /// only when no message of its answer had come: an RPC that streamed
    /// output before it was refused may have run, and is never sent again.
    pub fn call(&self, method: &str, frames: Vec<Vec<u8>>, budget: Duration) -> Result<Answer, ApiError> {
        let until = Instant::now() + budget;
        let mut again = true;
        loop {
            self.taken.set(false);
            let jwt = self.jwt(until)?;
            let left = until.saturating_duration_since(Instant::now());
            if left < Duration::from_millis(200) {
                return Ok(Answer { timed_out: true, ..Answer::default() });
            }
            let req = self.request(method, &frames, left, &jwt)?;
            let (client, secrets) = (self.net.client(), self.secrets());
            let read = self.net.block_on(read(client, req, left, secrets));
            self.taken.set(!matches!(&read, Err(failed) if failed.not_taken));
            match read {
                Ok(answer) => return Ok(answer),
                Err(ReadError { err, partial, .. }) if err.status().is_some() && err.code() == "unauthenticated" => {
                    let retry = again && self.cached.get() && !partial;
                    self.forget_jwt();
                    if !retry {
                        return Err(err);
                    }
                    again = false;
                }
                Err(ReadError { err, .. }) => return Err(err),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt_with(claims: &str) -> String {
        use base64::Engine;
        format!("eyJhbGciOiJIUzI1NiJ9.{}.s1gn4tur3", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims))
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("pill-boxd-unit-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_call_boxd_never_took_is_told_from_one_it_may_have() {
        use pill_sandbox_sdk::testing::{Fault, MockApi, Reply};
        let asked = |base: &str| {
            let mut boxd = Boxd::new(base, "bxd_test_key_0123456789").unwrap();
            boxd.cache = None;
            *boxd.jwt.borrow_mut() = Some("a.b.c".into());
            let err = boxd.unary("CreateVm", Vec::new(), Duration::from_secs(5)).unwrap_err();
            assert!(err.is_transient(), "{err}");
            boxd.may_have_taken()
        };
        // The port a held connection was made from: nothing ever listened
        // there, so a dial is refused at once, and no other test is given it
        // while both ends are kept. Not one only bound: macOS says nothing to
        // a dial there. Bound by hand: the system may give a port it picks by
        // itself to another connection too.
        let peer = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind(([127, 0, 0, 1], 0).into()).unwrap();
        // Connected on a runtime of its own, kept as long as it is.
        let net = Net::new(Duration::from_secs(5)).unwrap();
        let held = net.block_on(held.connect(peer.local_addr().unwrap())).unwrap();
        let nobody = held.local_addr().unwrap();
        assert!(!asked(&format!("http://{nobody}")), "no connection");
        for (reply, want) in [(Reply::raw(404, "<html>"), false), (Reply::raw(500, "<html>"), true), (Reply::raw(502, "<html>"), true), (Reply::fault(Fault::Close), true)] {
            let mock = MockApi::start(move |_| reply.clone());
            assert_eq!(asked(&mock.url), want, "{:?}", mock.seen());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_connection_that_hangs_is_none_made() {
        use std::net::{TcpListener, TcpStream};
        use std::os::fd::AsRawFd;
        // A port that drops what connects to it: its queue cut to the least
        // and filled, never accepted from.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        // SAFETY: a listening socket this test holds, asked to listen again.
        assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 0) }, 0);
        let addr = listener.local_addr().unwrap();
        let queued: Vec<TcpStream> = (0..16).map_while(|_| TcpStream::connect_timeout(&addr, Duration::from_millis(300)).ok()).collect();
        assert!(queued.len() < 16, "the port still takes connections");
        let asked = |connect: Duration, within: Duration| {
            let mut boxd = Boxd::new(&format!("http://{addr}"), "bxd_test_key_0123456789").unwrap();
            boxd.net = Net::new(connect).unwrap();
            boxd.cache = None;
            *boxd.jwt.borrow_mut() = Some("a.b.c".into());
            let began = Instant::now();
            let err = boxd.unary("CreateVm", Vec::new(), within).unwrap_err();
            assert!(err.is_transient(), "{err}");
            (boxd.may_have_taken(), began.elapsed())
        };
        let (taken, took) = asked(Duration::from_millis(300), Duration::from_secs(20));
        assert!(!taken && took < Duration::from_secs(10), "{taken} {took:?}");
        // The call's own time out first: not known, so it may have been.
        assert!(asked(Duration::from_secs(20), Duration::from_millis(500)).0);
    }

    #[test]
    fn a_jwt_is_used_until_a_minute_before_it_expires() {
        assert_eq!(jwt_exp(&jwt_with(r#"{"sub":"u","exp":2000000000}"#)), Some(2_000_000_000));
        assert_eq!(jwt_exp(&jwt_with(r#"{"exp":1.9e9}"#)), Some(1_900_000_000));
        assert_eq!(jwt_exp(&jwt_with(r#"{"sub":"u"}"#)), None);
        assert_eq!(jwt_exp("not-a-jwt"), None);
        let jwt = jwt_with(r#"{"exp":1000}"#);
        assert!(jwt_usable(&jwt, 939, Duration::ZERO, Duration::ZERO));
        assert!(!jwt_usable(&jwt, 940, Duration::ZERO, Duration::ZERO), "a minute before: not any more");
        // A call of 30 s: it must outlast the call by the minute too.
        assert!(jwt_usable(&jwt, 909, Duration::ZERO, Duration::from_secs(30)));
        assert!(!jwt_usable(&jwt, 910, Duration::ZERO, Duration::from_secs(30)), "it would expire mid-call");
        // No expiry said: five minutes from when it was kept.
        let undated = jwt_with(r#"{"sub":"u"}"#);
        assert!(jwt_usable(&undated, 0, Duration::from_secs(299), Duration::from_secs(30)));
        assert!(!jwt_usable(&undated, 0, Duration::from_secs(300), Duration::ZERO));
    }

    #[test]
    fn the_cache_file_is_named_by_a_hash_never_the_key() {
        let dir = Path::new("/tmp");
        let a = jwt_cache_path(dir, "https://app.boxd.sh", "bxd_key_one_123");
        assert_eq!(a, jwt_cache_path(dir, "https://app.boxd.sh", "bxd_key_one_123"));
        assert_ne!(a, jwt_cache_path(dir, "https://app.boxd.sh", "bxd_key_two_123"));
        assert_ne!(a, jwt_cache_path(dir, "https://app.other.sh", "bxd_key_one_123"));
        let name = a.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("pill-boxd-jwt-") && name.ends_with(".tok") && name.len() == "pill-boxd-jwt-.tok".len() + 32, "{name}");
        assert!(!name.contains("bxd_") && !name.contains("key"), "{name}");
    }

    #[test]
    fn rate_limited_exchanges_back_off_one_two_four_seconds() {
        for (retry, secs) in [(0, 1), (1, 2), (2, 4)] {
            let wait = exchange_backoff(retry);
            assert!(wait >= Duration::from_secs(secs) && wait < Duration::from_secs(secs) + Duration::from_millis(250), "{retry}: {wait:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_cache_is_this_user_s_alone_and_never_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch_dir("cache");
        let cache = JwtCache::new(dir.join("pill-boxd-jwt-x.tok"));
        assert_eq!(cache.load(Duration::from_secs(30)), None, "nothing kept yet");
        let jwt = jwt_with(r#"{"exp":4000000000}"#);
        cache.keep(&jwt);
        assert_eq!(std::fs::metadata(&cache.path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(cache.load(Duration::from_secs(30)).as_deref(), Some(jwt.as_str()));
        // Nothing left of the write beside it.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // Readable by the group or others: refused.
        std::fs::set_permissions(&cache.path, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert_eq!(cache.load(Duration::from_secs(30)), None);
        // Kept again: this user's alone once more.
        cache.keep(&jwt);
        assert_eq!(std::fs::metadata(&cache.path).unwrap().permissions().mode() & 0o777, 0o600);
        // A link in its place, even to a safe file: refused.
        let real = dir.join("real");
        std::fs::rename(&cache.path, &real).unwrap();
        std::os::unix::fs::symlink(&real, &cache.path).unwrap();
        assert_eq!(cache.load(Duration::from_secs(30)), None);
        std::fs::remove_file(&cache.path).unwrap();
        // Expired: dropped, and the file removed.
        cache.keep(&jwt_with(r#"{"exp":1000}"#));
        assert_eq!(cache.load(Duration::from_secs(30)), None);
        assert!(!cache.path.exists());
        // Not a JWT's shape: refused.
        cache.keep("two words");
        assert_eq!(cache.load(Duration::from_secs(30)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_kept_jwt_is_hidden_as_soon_as_it_is_loaded() {
        let dir = scratch_dir("held");
        let jwt = jwt_with(r#"{"sub":"held-unit","exp":4000000000}"#);
        let mut boxd = Boxd::new("http://127.0.0.1:1", "bxd_unit_key_123").unwrap();
        let cache = JwtCache::new(dir.join("pill-boxd-jwt-held.tok"));
        cache.keep(&jwt);
        boxd.cache = Some(cache);
        // Loaded from the cache: no exchange (the console at :1 answers nothing).
        assert_eq!(boxd.jwt(Instant::now() + Duration::from_secs(5)).unwrap(), jwt);
        assert!(boxd.cached.get());
        assert_eq!(held::hidden(&format!("Bearer {jwt}")), "Bearer [redacted]");
        assert!(boxd.secrets().contains(&jwt));
        // Dropped once refused: the file goes too.
        boxd.forget_jwt();
        assert!(boxd.jwt.borrow().is_none() && !boxd.cached.get());
        assert!(!boxd.cache.as_ref().unwrap().path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn frames_and_trailers() {
        assert_eq!(frame(b"ab"), [0, 0, 0, 0, 2, b'a', b'b']);
        let mut d = Deframer::default();
        let mut stream = frame(b"msg");
        let t = b"grpc-status: 5\r\ngrpc-message: no%20such%20machine\r\n";
        stream.push(TRAILER);
        stream.extend((t.len() as u32).to_be_bytes());
        stream.extend(t);
        for b in &stream {
            d.push(&[*b]);
        }
        assert_eq!(d.next_frame().unwrap(), Some((0, b"msg".to_vec())));
        let (flags, payload) = d.next_frame().unwrap().unwrap();
        assert_eq!(flags & TRAILER, TRAILER);
        let t = trailers(&payload);
        assert_eq!((t["grpc-status"].as_str(), percent_decode(&t["grpc-message"]).as_str()), ("5", "no such machine"));
        assert_eq!(d.next_frame().unwrap(), None);
        let mut huge = Deframer::default();
        huge.push(&[0, 0xFF, 0xFF, 0xFF, 0xFF]);
        assert!(huge.next_frame().is_err());
        let mut zipped = Deframer::default();
        zipped.push(&[COMPRESSED, 0, 0, 0, 0]);
        assert!(zipped.next_frame().is_err());
    }

    #[test]
    fn statuses_map_to_the_spec_s_codes() {
        let fail = |code: u32| -> pill_sandbox_sdk::Fail { status_error(code, "m", &[]).into() };
        assert_eq!(fail(16).code, "unauthorized");
        assert_eq!(fail(7).code, "unauthorized");
        assert_eq!(fail(5).code, "not_found");
        assert_eq!(fail(8).code, "rate_limited");
        assert_eq!(fail(9).code, "failed_precondition");
        assert_eq!(fail(6).code, "already_exists");
        assert_eq!(fail(14).code, "unavailable");
        assert!(status_error(14, "", &[]).is_transient());
        assert_eq!(code_name(99), "unknown");
        // A message hides the secrets given, and is cut.
        let err = status_error(16, "bad token jwt.s3cr3t.x", &["jwt.s3cr3t.x"]);
        assert!(!err.to_string().contains("s3cr3t"), "{err}");
    }

    #[test]
    fn percent_decoding_keeps_what_is_not_an_escape() {
        assert_eq!(percent_decode("a%20b%2"), "a b%2");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz%41"), "%zzA");
        assert_eq!(percent_decode("%E2%9C%93"), "\u{2713}");
    }

    #[test]
    fn the_console_is_the_api_s_host_without_its_port() {
        assert_eq!(console_base("https://boxd.sh:9443"), "https://app.boxd.sh");
        assert_eq!(console_base("https://nyc.boxd.sh:9443/"), "https://app.nyc.boxd.sh");
        assert_eq!(console_base("https://boxd.example.com"), "https://app.boxd.example.com");
        assert_eq!(console_base("https://app.boxd.example.com:9443"), "https://app.boxd.example.com:9443");
        assert_eq!(console_base("http://127.0.0.1:4100"), "http://127.0.0.1:4100");
        assert_eq!(console_base("http://localhost:4100"), "http://localhost:4100");
        assert_eq!(console_base("http://[::1]:4100"), "http://[::1]:4100");
        assert_eq!(console_base("https://10.0.0.5:9443"), "https://10.0.0.5:9443");
    }

    #[test]
    fn a_url_without_a_port_is_boxd_s_api_port() {
        assert_eq!(with_api_port("https://boxd.sh"), "https://boxd.sh:9443");
        assert_eq!(with_api_port("https://boxd.sh/"), "https://boxd.sh:9443");
        assert_eq!(with_api_port("https://boxd.example.com:443"), "https://boxd.example.com:443");
        assert_eq!(with_api_port("https://[::1]"), "https://[::1]:9443");
        assert_eq!(with_api_port("http://[::1]:4100"), "http://[::1]:4100");
        assert_eq!(with_api_port("http://127.0.0.1:4100"), "http://127.0.0.1:4100");
        assert_eq!(with_api_port("https://boxd.example.com/api"), "https://boxd.example.com/api");
        let b = Boxd::new("https://boxd.sh", "bxd_k").unwrap();
        assert_eq!((b.base(), b.console.as_str()), ("https://boxd.sh:9443", "https://app.boxd.sh"));
    }

    #[test]
    fn retry_after_is_seconds_and_bounded() {
        let mut h = HeaderMap::new();
        assert_eq!(retry_after(&h), None);
        h.insert("retry-after", "2".parse().unwrap());
        assert_eq!(retry_after(&h), Some(Duration::from_secs(2)));
        h.insert("retry-after", "3600".parse().unwrap());
        assert_eq!(retry_after(&h), Some(Duration::from_secs(30)));
        h.insert("retry-after", "Wed, 21 Oct 2026 07:28:00 GMT".parse().unwrap());
        assert_eq!(retry_after(&h), None);
    }

    #[test]
    fn a_plain_http_boxd_is_refused_unless_it_is_this_machine() {
        assert!(Boxd::new("http://boxd.example.com:9443", "bxd_k").is_err());
        assert!(Boxd::new("https://boxd.sh:9443", "bxd_k").is_ok());
        assert!(Boxd::new("http://127.0.0.1:9", "bxd_k").is_ok());
    }
}
