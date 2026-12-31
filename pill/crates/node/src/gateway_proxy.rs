//! A paired node's loopback gateway: a plain reverse proxy on
//! `127.0.0.1:<ephemeral>` to the hub's gateway, for a hub reached over
//! plain `http://` at a non-loopback address.
//!
//! Some harnesses refuse a gateway named by plain `http://` to anything but
//! loopback: `antigravity-cli` drops its admin settings ("gateway URL ...
//! uses plain http to a non-loopback host") and every turn then fails with
//! `failed to construct executor: plan model not specified`. A node that
//! talks to its hub over a private network (a tailnet address, a LAN) has
//! exactly such an address. So runs are given this proxy's loopback address
//! in place of the hub's ([`crate::node::Shared::settings`]), and the proxy
//! passes each request on, unchanged, to the hub.
//!
//! - It listens on `127.0.0.1` only, never another address.
//! - The upstream is swapped as the hub's settings change
//!   ([`GatewayLoopbackProxy::set_upstream`]), to the hub's origin whatever
//!   its scheme, so a run already given the proxy keeps reaching a hub that
//!   moved to `https://`; with none, a request fails at once with `502`
//!   (and `Retry-After: 1`), never hangs; a hub it cannot reach is a `502`
//!   with no `Retry-After`, left to the harness's own backoff. A refusal of the proxy's own is
//!   marked `x-pill-origin: gateway` and `"origin": "gateway"`, so a hub
//!   disconnect or restart never reads as the provider's `503`/`529`. A user name or password in the hub's address, or the
//!   proxy's own address, is never an upstream.
//! - Hop-by-hop headers and `Host` are dropped both ways; `CONNECT`,
//!   upgrades, absolute-form targets and `..` paths are refused before
//!   anything reaches the hub.
//! - An answer streams back piece by piece as the hub writes it: a
//!   server-sent event stream is never held back, and no total timeout ever
//!   cuts one mid-turn.
//! - At most [`MAX_CONNECTIONS`] harness connections are served at once.
//! - No header value (a token, a key) is ever logged.

use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::{Frame, Incoming};
use hyper::{Request, Response, StatusCode};
use pill_proto::sandbox_tunnel::{REQ_BODY_MAX, check_method, check_path, strip_hop_by_hop};

/// The most harness connections served at once.
pub const MAX_CONNECTIONS: usize = 256;
/// How long reaching the hub may take before a request fails.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

type Body = UnsyncBoxBody<Bytes, std::io::Error>;

/// Whether a run must be given a loopback proxy in place of `address`: a
/// plain `http://` address (any case) to a host that is not loopback
/// (`localhost`, `127.0.0.0/8`, `::1`). An `https://` address, a loopback
/// one, or one that cannot be read is passed as it is.
pub fn needs_loopback_proxy(address: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(address.trim()) else { return false };
    if url.scheme() != "http" {
        return false;
    }
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
        return false;
    }
    match host.parse::<IpAddr>() {
        Ok(ip) => !ip.is_loopback(),
        Err(_) => true,
    }
}

/// The origin the proxy forwards to for the hub's gateway at `address`: its
/// scheme, host and port, with no path and no trailing `/`. Any `http://`
/// or `https://` address, so a process already given the proxy keeps
/// reaching the hub when it moves to `https://` or loopback. `None` for any
/// other scheme, an address that cannot be read, or one that carries a user
/// name or password (never kept, logged or sent on).
pub fn upstream_origin(address: &str) -> Option<String> {
    let url = reqwest::Url::parse(address.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let mut origin = url;
    origin.set_path("");
    origin.set_query(None);
    origin.set_fragment(None);
    Some(origin.as_str().trim_end_matches('/').to_owned())
}

/// The path after `address`'s origin, which a run keeps on the proxy's own
/// address. `None` when `address` is not one a run is given the proxy for
/// ([`needs_loopback_proxy`]), or the proxy could not forward to it
/// ([`upstream_origin`]).
fn proxied_path(address: &str) -> Option<String> {
    if !needs_loopback_proxy(address) {
        return None;
    }
    upstream_origin(address)?;
    let url = reqwest::Url::parse(address.trim()).ok()?;
    Some(if url.path() == "/" && !address.trim().ends_with('/') { String::new() } else { url.path().to_owned() })
}

pub struct GatewayLoopbackProxy {
    base: String,
    addr: SocketAddr,
    upstream: Arc<RwLock<Option<String>>>,
    client: reqwest::Client,
    accept: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl std::fmt::Debug for GatewayLoopbackProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayLoopbackProxy").field("base", &self.base).field("upstream", &self.upstream()).finish()
    }
}

impl Drop for GatewayLoopbackProxy {
    fn drop(&mut self) {
        if let Some(accept) = self.accept.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            accept.abort();
        }
    }
}

impl GatewayLoopbackProxy {
    /// Listen on `127.0.0.1` on a port the system picks, with no upstream yet.
    pub async fn start() -> anyhow::Result<Arc<Self>> {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let addr = listener.local_addr()?;
        anyhow::ensure!(addr.ip().is_loopback(), "the gateway proxy must listen on loopback, not {addr}");
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            // No total timeout: a turn's event stream may run for many minutes.
            .build()?;
        let proxy = Arc::new(Self { base: format!("http://{addr}"), addr, upstream: Arc::new(RwLock::new(None)), client, accept: Mutex::new(None) });
        let accept = tokio::spawn(accept_loop(listener, Arc::downgrade(&proxy)));
        *proxy.accept.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(accept);
        tracing::info!(base = %proxy.base, "gateway loopback proxy listening");
        Ok(proxy)
    }

    /// `http://127.0.0.1:<port>`.
    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// The origin requests go to now, if any.
    pub fn upstream(&self) -> Option<String> {
        self.upstream.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The hub's gateway is now at `address`: requests go to its origin
    /// ([`upstream_origin`]), whatever its scheme, so a run already given the
    /// proxy keeps reaching it. Nowhere for no address, one the proxy cannot
    /// forward to, or the proxy's own (a loop).
    pub fn set_upstream(&self, address: Option<&str>) {
        let next = address.and_then(upstream_origin).filter(|origin| !self.is_self(origin));
        let mut upstream = self.upstream.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *upstream != next {
            tracing::info!(upstream = next.as_deref().unwrap_or(""), "gateway loopback proxy: upstream changed");
            *upstream = next;
        }
    }

    /// Whether `origin` is this proxy itself: its loopback port, by any
    /// loopback name.
    fn is_self(&self, origin: &str) -> bool {
        let Ok(url) = reqwest::Url::parse(origin) else { return false };
        let host = url.host_str().unwrap_or_default().trim_start_matches('[').trim_end_matches(']');
        let loopback = host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        loopback && url.port_or_known_default() == Some(self.addr.port())
    }

    /// What a run is given in place of `address`: this proxy's address with
    /// `address`'s path, when a run needs the proxy for it
    /// ([`needs_loopback_proxy`]); else `None`, and the run is given
    /// `address` itself. Reads only: the upstream follows the settings
    /// ([`Self::set_upstream`]).
    pub fn rewrite(&self, address: &str) -> Option<String> {
        proxied_path(address).map(|path| format!("{}{path}", self.base))
    }

    async fn handle(self: Arc<Self>, request: Request<Incoming>) -> Response<Body> {
        let Some(upstream) = self.upstream() else {
            return refuse_retry(StatusCode::BAD_GATEWAY, "no hub gateway is set for this node: try again shortly");
        };
        let method = request.method().as_str().to_owned();
        if let Err(why) = check_method(&method) {
            return refuse(StatusCode::METHOD_NOT_ALLOWED, &why);
        }
        // Absolute-form (`GET http://elsewhere/ HTTP/1.1`): this is no
        // forward proxy.
        if request.uri().scheme().is_some() || request.uri().authority().is_some() {
            return refuse(StatusCode::BAD_REQUEST, "an absolute-form target is not passed to the gateway");
        }
        let upgrade = request.headers().contains_key(hyper::header::UPGRADE)
            || request.headers().get_all(hyper::header::CONNECTION).iter().any(|value| value.to_str().is_ok_and(|v| v.split(',').any(|t| t.trim().eq_ignore_ascii_case("upgrade"))));
        if upgrade {
            return refuse(StatusCode::BAD_REQUEST, "a protocol upgrade is not passed to the gateway");
        }
        let path_and_query = request.uri().path_and_query().map(|p| p.as_str().to_owned()).unwrap_or_else(|| "/".to_owned());
        if let Err(why) = check_path(&path_and_query) {
            return refuse(StatusCode::BAD_REQUEST, &why);
        }
        let declared = request.headers().get(hyper::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        if declared.is_some_and(|length| length > REQ_BODY_MAX as u64) {
            return too_large();
        }
        let headers: Vec<(String, String)> =
            request.headers().iter().filter_map(|(name, value)| value.to_str().ok().map(|value| (name.as_str().to_owned(), value.to_owned()))).collect();
        let headers = strip_hop_by_hop(&headers);
        let body = match read_body(request.into_body()).await {
            Ok(body) => body,
            Err(response) => return *response,
        };
        let Ok(method) = reqwest::Method::from_bytes(method.as_bytes()) else {
            return refuse(StatusCode::METHOD_NOT_ALLOWED, "method not passed to the gateway");
        };
        let mut outbound = self.client.request(method, format!("{upstream}{path_and_query}"));
        for (name, value) in &headers {
            outbound = outbound.header(name.as_str(), value.as_str());
        }
        if !body.is_empty() {
            outbound = outbound.body(body);
        }
        let answer = match outbound.send().await {
            Ok(answer) => answer,
            Err(err) => {
                // The error's URL has no credentials (they travel in headers).
                let why = if err.is_connect() { "the hub's gateway could not be reached" } else { "the request to the hub's gateway failed" };
                tracing::debug!(error = %err.without_url(), "gateway loopback proxy: {why}");
                return refuse(StatusCode::BAD_GATEWAY, why);
            }
        };
        let status = StatusCode::from_u16(answer.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let headers: Vec<(String, String)> =
            answer.headers().iter().filter_map(|(name, value)| value.to_str().ok().map(|value| (name.as_str().to_owned(), value.to_owned()))).collect();
        let mut response = Response::builder().status(status);
        for (name, value) in strip_hop_by_hop(&headers) {
            response = response.header(name, value);
        }
        let stream = futures::stream::unfold(Some(answer), |state| async move {
            let mut answer = state?;
            match answer.chunk().await {
                Ok(Some(data)) => Some((Ok(Frame::data(data)), Some(answer))),
                Ok(None) => None,
                // Cut, not ended: the harness sees a broken answer, never a
                // short one that looks whole.
                Err(err) => Some((Err(std::io::Error::other(format!("the hub's gateway answer was cut: {}", err.without_url()))), None)),
            }
        });
        response.body(BodyExt::boxed_unsync(StreamBody::new(stream))).unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY, "the gateway's headers could not be passed on"))
    }
}

/// The request's whole body, up to [`REQ_BODY_MAX`].
async fn read_body(mut body: Incoming) -> Result<Bytes, Box<Response<Body>>> {
    let mut whole = Vec::new();
    while let Some(frame) = body.frame().await {
        match frame {
            Ok(frame) => {
                if let Ok(data) = frame.into_data() {
                    whole.extend_from_slice(&data);
                    if whole.len() > REQ_BODY_MAX {
                        return Err(Box::new(too_large()));
                    }
                }
            }
            Err(err) => return Err(Box::new(refuse(StatusCode::BAD_REQUEST, &format!("the request's body could not be read: {err}")))),
        }
    }
    Ok(Bytes::from(whole))
}

fn too_large() -> Response<Body> {
    refuse(StatusCode::PAYLOAD_TOO_LARGE, &format!("a request body over {} MiB is not passed to the gateway", REQ_BODY_MAX / (1024 * 1024)))
}

/// The proxy's own refusal: a JSON error typed `gateway_proxy` with
/// `"origin": "gateway"`, marked `x-pill-origin: gateway`, so it is never
/// read as the provider's `503`/`529`. No `Retry-After`: a hub that cannot
/// be reached, or a request to it that failed, is left to the harness's own
/// longer backoff; a refused request (`4xx`) is not retried.
fn refuse(status: StatusCode, why: &str) -> Response<Body> {
    let body = serde_json::json!({ "type": "error", "error": { "type": "gateway_proxy", "origin": "gateway", "message": why } }).to_string();
    let mut response = Response::new(Full::new(Bytes::from(body)).map_err(|never| match never {}).boxed_unsync());
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(hyper::header::CONTENT_TYPE, hyper::header::HeaderValue::from_static("application/json"));
    headers.insert(hyper::header::HeaderName::from_static("x-pill-origin"), hyper::header::HeaderValue::from_static("gateway"));
    response
}

/// [`refuse`], with `Retry-After: 1`: for no hub gateway set yet, or the
/// proxy stopping, which pass in a moment, so the harness tries again
/// after a second.
fn refuse_retry(status: StatusCode, why: &str) -> Response<Body> {
    let mut response = refuse(status, why);
    response.headers_mut().insert(hyper::header::RETRY_AFTER, hyper::header::HeaderValue::from_static("1"));
    response
}

async fn accept_loop(listener: tokio::net::TcpListener, proxy: Weak<GatewayLoopbackProxy>) {
    let permits = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
    loop {
        let Ok(permit) = permits.clone().acquire_owned().await else { return };
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(err) => {
                tracing::debug!(error = %err, "gateway loopback proxy: a connection could not be accepted");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let _ = stream.set_nodelay(true);
        let proxy = proxy.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let service = hyper::service::service_fn(move |request| {
                let proxy = proxy.clone();
                async move {
                    Ok::<_, Infallible>(match proxy.upgrade() {
                        Some(proxy) => proxy.handle(request).await,
                        None => refuse_retry(StatusCode::BAD_GATEWAY, "the gateway proxy is stopping"),
                    })
                }
            });
            if let Err(err) = hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service).await {
                tracing::debug!(error = %err, "gateway loopback proxy: a harness's connection ended with an error");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A refusal of the proxy's own while the hub is away: `502`, retried
    /// after a second, marked as the gateway's, with `why` in its JSON body.
    fn assert_away(answer: &str, why: &str) {
        assert_refused(answer, why, true);
    }

    /// A `502` of the proxy's own, marked as the gateway's, with `why` in
    /// its JSON body: with `Retry-After: 1` or with none (`retry`).
    fn assert_refused(answer: &str, why: &str, retry: bool) {
        assert!(answer.starts_with("HTTP/1.1 502"), "{answer}");
        let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((answer, ""));
        let head = head.to_ascii_lowercase();
        let retry_after = head.contains("\r\nretry-after: 1\r\n") || head.ends_with("\r\nretry-after: 1");
        assert_eq!(retry_after, retry, "Retry-After: {answer}");
        assert_eq!(head.contains("retry-after"), retry, "Retry-After: {answer}");
        assert!(head.contains("\r\nx-pill-origin: gateway"), "{answer}");
        assert!(head.contains("\r\ncontent-type: application/json"), "{answer}");
        let json: serde_json::Value = serde_json::from_str(body.trim()).unwrap_or_else(|e| panic!("{e}: {answer}"));
        assert_eq!(json["type"], "error", "{answer}");
        assert_eq!(json["error"]["type"], "gateway_proxy", "{answer}");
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
        let _ = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut out)).await;
        String::from_utf8_lossy(&out).into_owned()
    }

    /// A fake hub gateway: answers each connection with what `answer`
    /// writes, after handing the request's head and body to the test.
    async fn fake_upstream<F, Fut>(answer: F) -> (SocketAddr, tokio::sync::mpsc::UnboundedReceiver<String>)
    where
        F: Fn(tokio::net::TcpStream) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let answer = Arc::new(answer);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let tx = tx.clone();
                let answer = answer.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 64 * 1024];
                    let mut got = Vec::new();
                    // Read the head, then as much body as Content-Length says.
                    loop {
                        let n = stream.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        got.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&got).into_owned();
                        if let Some(end) = text.find("\r\n\r\n") {
                            let length = text[..end]
                                .lines()
                                .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                                .unwrap_or(0);
                            if got.len() >= end + 4 + length {
                                break;
                            }
                        }
                    }
                    let _ = tx.send(String::from_utf8_lossy(&got).into_owned());
                    answer(stream).await;
                });
            }
        });
        (addr, rx)
    }

    #[test]
    fn only_plain_http_to_a_non_loopback_host_is_proxied() {
        for yes in ["http://100.64.0.10:7422", "HTTP://hub.example:7422", "http://hub.example", "http://10.0.0.2:7422/gw", "http://[fd00::1]:7422"] {
            assert!(needs_loopback_proxy(yes), "{yes}");
        }
        for no in [
            "https://100.64.0.10:7422",
            "https://hub.example",
            "http://localhost:7422",
            "http://LOCALHOST:7422",
            "http://127.0.0.1:7422",
            "http://127.5.6.7",
            "http://[::1]:7422",
            "",
            "   ",
            "not a url",
            "ws://hub.example:7422",
        ] {
            assert!(!needs_loopback_proxy(no), "{no}");
        }
    }

    #[test]
    fn an_address_keeps_its_path_on_the_proxy() {
        assert_eq!(proxied_path("http://10.0.0.2:7422"), Some(String::new()));
        assert_eq!(proxied_path("http://10.0.0.2:7422/"), Some("/".into()));
        assert_eq!(proxied_path("http://10.0.0.2:7422/gw/v1"), Some("/gw/v1".into()));
        assert_eq!(proxied_path("https://10.0.0.2:7422"), None);
        assert_eq!(upstream_origin("http://10.0.0.2:7422/gw/v1?x=1"), Some("http://10.0.0.2:7422".into()));
        assert_eq!(upstream_origin("HTTPS://Hub.Example/gw"), Some("https://hub.example".into()));
        assert_eq!(upstream_origin("http://127.0.0.1:7422"), Some("http://127.0.0.1:7422".into()));
        for none in ["", "nonsense", "ws://hub.example", "file:///etc/passwd", "http://user:pw@10.0.0.2:7422", "http://user@10.0.0.2:7422", "https://:pw@hub.example"] {
            assert_eq!(upstream_origin(none), None, "{none}");
        }
    }

    /// The hub moved off plain `http://` (to `https://`, or loopback): new
    /// runs are given its address itself, and a run already given the proxy
    /// keeps reaching it through the proxy, never a `502`.
    #[tokio::test]
    async fn a_hub_that_moves_off_plain_http_is_still_reached_by_runs_given_the_proxy() {
        let reply = |mut stream: tokio::net::TcpStream| async move {
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await.unwrap();
        };
        let (loopback, _seen) = fake_upstream(reply).await;
        let proxy = GatewayLoopbackProxy::start().await.unwrap();
        proxy.set_upstream(Some("http://100.64.0.7:7422/gw"));
        assert_eq!(proxy.upstream().as_deref(), Some("http://100.64.0.7:7422"));
        assert_eq!(proxy.rewrite("http://100.64.0.7:7422/gw"), Some(format!("{}/gw", proxy.base_url())));

        // To https: kept as the upstream, never given to a new run as the proxy.
        proxy.set_upstream(Some("https://hub.example/gw"));
        assert_eq!(proxy.upstream().as_deref(), Some("https://hub.example"));
        assert_eq!(proxy.rewrite("https://hub.example/gw"), None);

        // To loopback http: the same, and a warm run's request still goes through.
        let address = format!("http://{loopback}/gw");
        proxy.set_upstream(Some(&address));
        assert_eq!(proxy.upstream(), Some(format!("http://{loopback}")));
        assert_eq!(proxy.rewrite(&address), None);
        let answer = raw(proxy.local_addr(), "GET /gw/v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    }

    /// A user name or password in the hub's address is never kept as the
    /// upstream (so never logged or sent on), and the proxy never forwards
    /// to itself.
    #[tokio::test]
    async fn userinfo_and_the_proxys_own_address_are_never_an_upstream() {
        let proxy = GatewayLoopbackProxy::start().await.unwrap();
        proxy.set_upstream(Some("http://10.0.0.2:7422"));
        proxy.set_upstream(Some("http://user:secret@10.0.0.2:7422"));
        assert_eq!(proxy.upstream(), None);
        assert_eq!(proxy.rewrite("http://user:secret@10.0.0.2:7422"), None, "a run is not given a proxy that cannot forward");
        assert!(!format!("{proxy:?}").contains("secret"));

        let port = proxy.local_addr().port();
        for own in [proxy.base_url().to_owned(), format!("{}/gw", proxy.base_url()), format!("http://localhost:{port}"), format!("http://[::1]:{port}")] {
            proxy.set_upstream(Some("http://10.0.0.2:7422"));
            proxy.set_upstream(Some(&own));
            assert_eq!(proxy.upstream(), None, "{own}");
        }
        // Another loopback port is fine.
        proxy.set_upstream(Some(&format!("http://127.0.0.1:{}", port.wrapping_add(1).max(1))));
        assert!(proxy.upstream().is_some());
    }

    #[tokio::test]
    async fn it_listens_on_loopback_and_fails_fast_with_no_upstream() {
        let proxy = GatewayLoopbackProxy::start().await.unwrap();
        assert!(proxy.local_addr().ip().is_loopback());
        assert!(proxy.base_url().starts_with("http://127.0.0.1:"));
        let answer = raw(proxy.local_addr(), "POST /v1/messages HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await;
        assert_away(&answer, "no hub gateway is set for this node: try again shortly");
        // An https or loopback address is never given to a run as the
        // proxy, and reading what a run is given changes nothing.
        assert_eq!(proxy.rewrite("https://hub.example"), None);
        assert_eq!(proxy.rewrite("http://127.0.0.1:7422"), None);
        assert_eq!(proxy.rewrite("http://10.0.0.2:7422").as_deref(), Some(proxy.base_url()));
        assert_eq!(proxy.upstream(), None);
    }

    #[tokio::test]
    async fn a_request_passes_through_and_an_event_stream_is_never_held_back() {
        let (release_tx, release_rx) = tokio::sync::watch::channel(false);
        let release_rx = Arc::new(tokio::sync::Mutex::new(release_rx));
        let (upstream, mut seen) = fake_upstream(move |mut stream| {
            let release_rx = release_rx.clone();
            async move {
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nKeep-Alive: timeout=5\r\nX-Kept: yes\r\n\r\n";
                stream.write_all(head.as_bytes()).await.unwrap();
                let one = "data: one\n\n";
                stream.write_all(format!("{:x}\r\n{one}\r\n", one.len()).as_bytes()).await.unwrap();
                stream.flush().await.unwrap();
                // The second event waits until the test saw the first.
                let mut rx = release_rx.lock().await;
                while !*rx.borrow() {
                    rx.changed().await.unwrap();
                }
                let two = "data: two\n\n";
                stream.write_all(format!("{:x}\r\n{two}\r\n0\r\n\r\n", two.len()).as_bytes()).await.unwrap();
                stream.flush().await.unwrap();
            }
        })
        .await;
        let proxy = GatewayLoopbackProxy::start().await.unwrap();
        // A hub on loopback needs no proxy; this one is on loopback only
        // because it is a test, so its upstream is set by hand.
        assert_eq!(proxy.rewrite(&format!("http://{upstream}/gw")), None);
        *proxy.upstream.write().unwrap() = Some(format!("http://{upstream}"));

        let mut client = tokio::net::TcpStream::connect(proxy.local_addr()).await.unwrap();
        let request = "POST /gw/v1/messages?beta=1 HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer secret-token\r\nProxy-Authorization: Basic x\r\nConnection: keep-alive, X-Drop\r\nX-Drop: 1\r\nTE: trailers\r\nContent-Length: 2\r\n\r\n{}";
        client.write_all(request.as_bytes()).await.unwrap();
        let got = seen.recv().await.unwrap();
        let lower = got.to_ascii_lowercase();
        assert!(got.starts_with("POST /gw/v1/messages?beta=1 HTTP/1.1\r\n"), "{got}");
        assert!(lower.contains("authorization: bearer secret-token"), "{got}");
        assert!(!lower.contains("proxy-authorization") && !lower.contains("x-drop") && !lower.contains("\r\nte:"), "{got}");
        assert!(lower.contains(&format!("host: {upstream}")), "the upstream's own host: {got}");
        assert!(got.ends_with("{}"), "{got}");

        // The first event arrives before the upstream writes the second.
        let mut buf = vec![0u8; 8192];
        let mut answer = String::new();
        while !answer.contains("data: one") {
            let n = tokio::time::timeout(Duration::from_secs(5), client.read(&mut buf)).await.expect("the first event was held back").unwrap();
            assert!(n > 0);
            answer.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        let lower = answer.to_ascii_lowercase();
        assert!(lower.contains("text/event-stream") && lower.contains("x-kept: yes") && !lower.contains("keep-alive: timeout"), "{answer}");
        assert!(!answer.contains("data: two"));
        release_tx.send(true).unwrap();
        while !answer.contains("data: two") {
            let n = tokio::time::timeout(Duration::from_secs(5), client.read(&mut buf)).await.unwrap().unwrap();
            assert!(n > 0);
            answer.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    }

    #[tokio::test]
    async fn the_upstream_can_be_swapped_between_requests() {
        let reply = |body: &'static str| {
            move |mut stream: tokio::net::TcpStream| async move {
                let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
        };
        let (first, _a) = fake_upstream(reply("first")).await;
        let (second, _b) = fake_upstream(reply("second")).await;
        let proxy = GatewayLoopbackProxy::start().await.unwrap();
        *proxy.upstream.write().unwrap() = Some(format!("http://{first}"));
        let answer = raw(proxy.local_addr(), "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 200") && answer.split_once("\r\n\r\n").is_some_and(|(_, body)| body.contains("first") && !body.contains("second")), "{answer}");
        *proxy.upstream.write().unwrap() = Some(format!("http://{second}"));
        let answer = raw(proxy.local_addr(), "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 200") && answer.split_once("\r\n\r\n").is_some_and(|(_, body)| body.contains("second") && !body.contains("first")), "{answer}");
        // No hub address: no upstream.
        proxy.set_upstream(None);
        let answer = raw(proxy.local_addr(), "GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert_away(&answer, "no hub gateway is set for this node: try again shortly");
        // ...and takes one that does.
        proxy.set_upstream(Some("http://10.9.8.7:7422/gw"));
        assert_eq!(proxy.upstream().as_deref(), Some("http://10.9.8.7:7422"));
        // `rewrite` only reads: the upstream follows the settings alone.
        assert_eq!(proxy.rewrite("http://10.9.8.6:7422/gw").unwrap(), format!("{}/gw", proxy.base_url()));
        assert_eq!(proxy.upstream().as_deref(), Some("http://10.9.8.7:7422"));
    }

    #[tokio::test]
    async fn connect_upgrades_absolute_form_and_traversal_never_reach_the_upstream() {
        let (upstream, mut seen) = fake_upstream(|_| async {}).await;
        let proxy = GatewayLoopbackProxy::start().await.unwrap();
        *proxy.upstream.write().unwrap() = Some(format!("http://{upstream}"));
        let addr = proxy.local_addr();
        let answer = raw(addr, "CONNECT evil.example:443 HTTP/1.1\r\nHost: evil.example:443\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 4"), "{answer}");
        let answer = raw(addr, "GET http://evil.example/v1 HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
        let answer = raw(addr, "GET /a/../b HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
        let answer = raw(addr, "GET /a/%2e%2e/b HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
        let answer = raw(addr, "GET /ws HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
        let answer = raw(addr, "TRACE / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 405"), "{answer}");
        // A refused request is the gateway's, but never retried.
        let lower = answer.to_ascii_lowercase();
        assert!(lower.contains("x-pill-origin: gateway") && !lower.contains("retry-after"), "{answer}");
        assert!(seen.try_recv().is_err(), "nothing reached the upstream");
    }

    #[tokio::test]
    async fn an_unreachable_upstream_is_a_quick_502() {
        // The port a held connection was made from: nothing ever listened
        // there, so one more is refused, and it is no one else's to take.
        // Not one only bound: macOS says nothing to a connection there. Nor
        // a listener's just closed: another test may take it, or a process
        // just started hold a copy of it a moment longer. Bound by hand: the
        // system may give a port it picks by itself to another connection
        // too, and on Linux one from the port to itself is answered.
        let peer = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind((Ipv4Addr::LOCALHOST, 0).into()).unwrap();
        let held = held.connect(peer.local_addr().unwrap()).await.unwrap();
        let dead = held.local_addr().unwrap();
        let proxy = GatewayLoopbackProxy::start().await.unwrap();
        *proxy.upstream.write().unwrap() = Some(format!("http://{dead}"));
        let answer = raw(proxy.local_addr(), "GET /v1/models HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer secret-token\r\nConnection: close\r\n\r\n").await;
        // No `Retry-After`: a hub that cannot be reached is left to the
        // harness's own longer backoff.
        assert_refused(&answer, "the hub's gateway could not be reached", false);
        assert!(!answer.contains("secret-token"), "{answer}");
    }

    /// A harness connection kept open past the proxy's end is answered
    /// `502` "stopping", marked as the gateway's, never the provider's `503`.
    #[tokio::test]
    async fn a_request_on_a_connection_kept_past_the_proxys_end_is_a_502() {
        let proxy = GatewayLoopbackProxy::start().await.unwrap();
        let mut client = tokio::net::TcpStream::connect(proxy.local_addr()).await.unwrap();
        // The first request (no upstream yet) keeps the connection open.
        client.write_all(b"GET /v1/models HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
        let mut buf = vec![0u8; 8192];
        let mut first = String::new();
        // Read the whole first answer, by its length: the connection stays open.
        while !answer_whole(&first) {
            let n = tokio::time::timeout(Duration::from_secs(5), client.read(&mut buf)).await.unwrap().unwrap();
            assert!(n > 0, "{first}");
            first.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        assert_away(&first, "no hub gateway is set for this node: try again shortly");
        drop(proxy);
        client.write_all(b"GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await.unwrap();
        let mut out = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(10), client.read_to_end(&mut out)).await;
        assert_away(&String::from_utf8_lossy(&out), "the gateway proxy is stopping");
    }

    #[tokio::test]
    async fn dropping_the_proxy_stops_it_listening() {
        let proxy = GatewayLoopbackProxy::start().await.unwrap();
        let addr = proxy.local_addr();
        drop(proxy);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(tokio::net::TcpStream::connect(addr).await.is_err());
    }
}
