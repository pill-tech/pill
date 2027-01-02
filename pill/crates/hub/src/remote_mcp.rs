//! Hosted MCP servers' sign-in and the hub's guard on their tools.
//!
//! A `remote_mcp` integration is called by the hub itself (`hub_direct`):
//! no program runs on a node. This module is that call's security floor,
//! kept self-contained and driven through [`Transport`] so every rule is
//! tested without the network.
//!
//! **Sign-in (OAuth 2.1, the MCP authorization spec of 2025-11-25).**
//!
//! 1. [`discover`]: an unauthenticated `initialize` is sent to the server's
//!    address. Its `401`'s `WWW-Authenticate: Bearer` challenge
//!    ([`parse_www_authenticate`]) may name `resource_metadata`, which is
//!    read there only where it is a public `https://` address on the
//!    **same origin** as the server. Where it names none, or a public
//!    `https://` one on another origin (Zoom's; that address is never
//!    fetched), the server's own RFC 9728 well-known addresses are read,
//!    path first (`/.well-known/oauth-protected-resource<path>`), then the
//!    root ([`discover_protected_resource`]). Any other address named (not
//!    `https://`, or private) stops the sign-in with nothing sent. The
//!    document's `resource` must be the server's own address exactly
//!    ([`canonical_resource`]), or the sign-in stops, with one bounded
//!    exception ([`read_protected_resource`]): the server's own two
//!    well-known documents alone, the origin's exact root one (Slack's) and
//!    its exact path-inserted one (Brex's), may name its exact origin. What
//!    it declared is
//!    [`Discovery::resource`], the RFC 8707 `resource` every later request
//!    names and a sign-in keeps, as the server wrote it (compared by its
//!    canonical form alone, never sent as one: no trailing slash is added).
//! 2. Each authorization server it names is read per RFC 8414 (path
//!    inserted, then OpenID's two forms). Its `issuer` must be the one
//!    asked for exactly ([`canonical_issuer`]), it must offer PKCE `S256`,
//!    and every endpoint must be a public `https://` address. The issuer
//!    (before it is asked anything) and the endpoints a sign-in uses are held
//!    to the server's own origin and the hosts the manifest names
//!    ([`SignInHosts`]), so a server can never send the member to sign in,
//!    or a code or a token, anywhere the integration was not read to reach.
//! 3. A client is had ([`plan_client`]): the member's own (`byo_client`)
//!    where given, else a Client ID Metadata Document where the server
//!    takes one and the manifest names it (preferred over registration, as
//!    the MCP spec asks; the document is read and checked before the
//!    browser is sent anywhere, [`fetch_cimd_redirects`], and the sign-in
//!    sends the browser only to an address it lists), else RFC 7591
//!    dynamic registration with one
//!    redirect (a loopback one on this machine, or a remote hub's public
//!    `https://` callback: [`check_remote_mcp_redirect_uri`]) and no secret
//!    ([`register_client`]), else an error that says what to do.
//! 4. The browser is sent to the authorization endpoint with PKCE `S256`,
//!    a `state`, the RFC 8707 `resource` and the manifest's own
//!    `extra_params` ([`start_authorization_with_params`]); the
//!    code is exchanged and refreshed with the same `resource`
//!    ([`exchange_code`], [`refresh_tokens`]), the client proving itself as
//!    the server agrees ([`negotiate_token_auth`]: none, `client_secret_basic`
//!    or `client_secret_post`; a manifest's declared `none` is a public PKCE
//!    client, taken with `S256` alone and never sending a secret). A JWT
//!    access token that names an audience must name this server, or one of
//!    the manifest's `token_audiences` on the issuer's own origin (a
//!    built-in's may be on a subdomain of the issuer's host, or be a name
//!    that is no address, in a token whose `iss` is that issuer), or one of
//!    a built-in's `sibling_audiences` for this very server
//!    ([`sibling_audiences`]) ([`verify_audience`]). What was granted is the answer's `scope`
//!    together with a JWT access token's `scope` and `scp` claims (`scp`:
//!    Entra ID and Okta), which are read whether or not the answer says
//!    `scope` ([`GrantedScope::of`]); any one that can't be read verifies
//!    nothing. A manifest's `require_granted_scope` also refuses a
//!    Read-only grant where none says anything ([`GrantedScope::within_required`]).
//!
//! No redirect is ever followed (a 3xx is an error: a token or code never
//! crosses to another origin), every answer is read to at most
//! [`RESPONSE_MOST`] bytes (an MCP message's to what its caller allows:
//! [`pill_proto::MCP_PROXY_REPLY_MOST`]), and no error repeats a secret, a code, a
//! verifier or a token.
//!
//! **Revisions.** A server is opened with `initialize` first, as every
//! revision to 2025-11-25 is. One that speaks 2026-07-28 alone refuses it
//! (`400`, JSON-RPC `-32022`, naming what it speaks:
//! [`failure::versions_named`]) and is then spoken to as that revision asks
//! ([`McpEra::Stateless2026`]): each request says its version, the client
//! and what it can do in its own `_meta` ([`stateless_message`]), its headers
//! repeat what its body says ([`mcp_post_request`]), and there is no
//! session to open, name or end. Of any refusal, only its JSON-RPC code is
//! ever said on, never the server's words.
//!
//! **Tools.** What a server lists is never trusted as is:
//!
//! - A tool whose `_meta.ui.visibility` is given and does not list
//!   `"model"` (an MCP App's own buttons, such as CourtListener's
//!   `wiki_confirm_edit`) is hidden from the model and refused if called
//!   ([`visible_to_model`]).
//! - `_meta` is stripped whole from every tool the model sees and from
//!   every call's result and its content items ([`tools_for_model`],
//!   [`sanitize_tool_call_result`]): a single-use confirmation token meant
//!   for an app's view never reaches a model.
//! - A Read-only grant is enforced, never advisory ([`ToolPolicy`]): by
//!   tool annotations (`readOnlyHint: true`, never `destructiveHint:
//!   true`), by a sign-in verified to hold only the `read_only` scopes, or
//!   both, as the manifest's `read_only_enforcement` says. A tool that is
//!   hidden, unknown, listed twice or not allowed is refused
//!   ([`authorize_tool_call`]).

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use pill_plugin::integration::{check_cimd_url, check_oauth_extra_params, check_remote_mcp_headers, check_remote_mcp_redirect_uri, check_runtime_public_https, check_token_audience, is_named_token_audience, remote_mcp_api_key_header, uuid_token_audience_prefix, ApiKeyAuthScheme, IntegrationPermissions, ReadOnlyEnforcement, RemoteMcpClientRegistration, RemoteMcpOauthClient, SiblingAudience, TokenEndpointAuthMethod, REMOTE_MCP_OAUTH_OWN_PARAMS};
use pill_proto::integrations_exec::ip_is_public;
use pill_proto::CapabilityTier;
use pill_vault_sync::extract_etld_plus_one;
use serde_json::{json, Map, Value};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::mcp_held::{Held, Unread};
use crate::oauth::{base64url, challenge, WITHIN};
use crate::signed_in::{form, jwt_claims, oauth_error_of};

/// The most of any answer read: metadata, a registration, tokens.
pub const RESPONSE_MOST: usize = 256 * 1024;
/// The name an MCP server's metadata travels under.
pub const META: &str = "_meta";
/// The name a client registers under, and a CIMD document says.
pub const CLIENT_NAME: &str = "Pill";
/// The `User-Agent` of a request that names none of its own: the release
/// alone. A server behind a web firewall may refuse a request with none
/// (Monarch's answers `403`).
pub const USER_AGENT: &str = concat!("Pill/", env!("CARGO_PKG_VERSION"));
/// The MCP protocol version the unauthenticated probe says.
pub const PROBE_PROTOCOL_VERSION: &str = "2025-11-25";
/// The revision that holds no session: no `initialize`, each request on its
/// own ([`McpEra::Stateless2026`]).
pub const STATELESS_PROTOCOL_VERSION: &str = "2026-07-28";

// ------------------------------------------------------------- transport

/// One request the engine sends. Its `Debug` shows the method and the
/// address only: a header or a body may carry a secret.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.method, shown(&self.url))
    }
}

impl HttpRequest {
    fn get(url: &str) -> HttpRequest {
        HttpRequest { method: "GET", url: url.to_owned(), headers: vec![("accept".into(), "application/json".into())], body: Vec::new() }
    }

    /// A header's value, by name in any case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

/// What came back: its status, headers and body (at most what its transport
/// reads: [`RESPONSE_MOST`], or [`HyperTransport::with_response_most`]'s).
/// Its `Debug` shows the status, the headers but
/// `authorization` and `set-cookie`, and the body's length only: a token or
/// registration answer carries secrets.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl std::fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, value)| (name.as_str(), if name.eq_ignore_ascii_case("authorization") || name.eq_ignore_ascii_case("set-cookie") { "<redacted>" } else { value.as_str() }))
            .collect();
        f.debug_struct("HttpResponse").field("status", &self.status).field("headers", &headers).field("body_len", &self.body.len()).finish()
    }
}

impl HttpResponse {
    /// Every value of a header, by name in any case.
    pub fn headers_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers.iter().filter(move |(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

/// How the engine reaches a server. The hub's is [`HyperTransport`]; the
/// tests' answers from a table.
pub trait Transport {
    fn send(&self, request: HttpRequest) -> impl Future<Output = Result<HttpResponse, String>> + Send;

    /// The answer's status and headers as soon as they come, its body as it
    /// comes ([`BodyChunks`], an empty body in the [`HttpResponse`]): an
    /// event stream a server holds open while it waits on its client (an
    /// elicitation, [`mcp_post_answering`]) is read as it is said. Every
    /// bound of [`Self::send`] holds. Left to itself: [`Self::send`]'s
    /// whole answer, as one piece.
    fn open(&self, request: HttpRequest) -> impl Future<Output = Result<(HttpResponse, BodyChunks), String>> + Send
    where
        Self: Sync,
    {
        async move {
            let mut response = self.send(request).await?;
            let body = std::mem::take(&mut response.body);
            Ok((response, whole_as_chunks(body)))
        }
    }

    /// The most bytes of an answer it reads, where it holds one to any.
    #[cfg(test)]
    fn response_most(&self) -> Option<usize> {
        None
    }
}

/// An answer's body as it comes, piece by piece; an error ends it (broken
/// off, too long, too slow).
pub type BodyChunks = tokio::sync::mpsc::Receiver<Result<Vec<u8>, String>>;

/// A body had whole, as [`BodyChunks`] of one piece.
pub fn whole_as_chunks(body: Vec<u8>) -> BodyChunks {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let _ = tx.try_send(Ok(body));
    rx
}

/// How [`HyperTransport`] turns a host name into addresses: once per
/// request, and only ever through [`public_addresses`].
pub trait Resolver: Send + Sync {
    fn resolve<'a>(&'a self, host: &'a str, port: u16) -> Pin<Box<dyn Future<Output = Result<Vec<SocketAddr>, String>> + Send + 'a>>;
}

/// The system's resolver, through Tokio, within [`WITHIN`].
pub struct SystemResolver;

impl Resolver for SystemResolver {
    fn resolve<'a>(&'a self, host: &'a str, port: u16) -> Pin<Box<dyn Future<Output = Result<Vec<SocketAddr>, String>> + Send + 'a>> {
        Box::pin(async move {
            let found = tokio::time::timeout(WITHIN, tokio::net::lookup_host((host, port)))
                .await
                .map_err(|_| failure::not_resolved_within(host, WITHIN))?
                .map_err(|_| failure::unresolved(host))?;
            Ok(found.collect())
        })
    }
}

/// The addresses a request to `host` may connect to: `host` resolved once
/// (an address written as one is taken as it is), and every address it
/// gives public ([`ip_is_public`]). One private, loopback, link-local,
/// shared (CGNAT, tailnet), metadata or reserved address among them and
/// none is used, so a name that answers differently the second time
/// (DNS rebinding) never reaches inside: the connection is made to these
/// addresses alone, never to the name again.
pub async fn public_addresses(resolver: &dyn Resolver, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let found = match bare.parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, port)],
        Err(_) => resolver.resolve(bare, port).await?,
    };
    if found.is_empty() {
        return Err(failure::unresolved(bare));
    }
    if found.iter().any(|address| !ip_is_public(address.ip())) {
        return Err(format!("{bare} resolves to a private, loopback, link-local or shared address: pill only calls a public server"));
    }
    Ok(found)
}

/// The hub's HTTPS client for hosted MCP servers: every host resolved once
/// and held to public addresses ([`public_addresses`]), the connection
/// made to those very addresses (pinned), rustls with the gateway's
/// settings ([`pill_gateway::tls::client_config`]) checking the name, one
/// HTTP/1.1 request per connection. `https://` only, never a redirect
/// followed, each answer read to at most [`RESPONSE_MOST`] bytes (unless
/// [`HyperTransport::with_response_most`] says otherwise), all within
/// [`WITHIN`] (or [`HyperTransport::with_within`]'s).
pub struct HyperTransport {
    tls: Arc<tokio_rustls::rustls::ClientConfig>,
    resolver: Arc<dyn Resolver>,
    within: Duration,
    most: usize,
}

impl HyperTransport {
    /// The hub's own: the system's resolver, the system's certificates and
    /// `trusted` besides.
    pub fn public(trusted: &[PathBuf]) -> Result<HyperTransport, String> {
        Ok(HyperTransport::with_resolver(pill_gateway::tls::client_config(trusted)?, Arc::new(SystemResolver)))
    }

    /// The same with another resolver: every address it gives is still held
    /// to [`public_addresses`].
    pub fn with_resolver(tls: Arc<tokio_rustls::rustls::ClientConfig>, resolver: Arc<dyn Resolver>) -> HyperTransport {
        HyperTransport { tls, resolver, within: WITHIN, most: RESPONSE_MOST }
    }

    /// The same, reading answers of up to `most` bytes (a document's
    /// export, `crate::deliverable_providers::google_workspace`; an MCP
    /// server's tools) rather than [`RESPONSE_MOST`].
    pub fn with_response_most(mut self, most: usize) -> HyperTransport {
        self.most = most;
        self
    }

    /// The same, waiting up to `within` for a whole answer rather than
    /// [`WITHIN`]: a hosted MCP server's tool call
    /// ([`pill_proto::MCP_PROXY_CALL_TIMEOUT_MS`]).
    pub fn with_within(mut self, within: Duration) -> HyperTransport {
        self.within = within;
        self
    }

    async fn call(&self, request: HttpRequest, at: &str) -> Result<HttpResponse, String> {
        let (tls, authority, path) = self.connect(&request, at).await?;
        exchange(tls, request, &authority, &path, self.most, at).await
    }

    /// The connection a request goes over, made and checked as [`Self::call`]
    /// makes it, with the host and path it names.
    async fn connect(&self, request: &HttpRequest, at: &str) -> Result<(tokio_rustls::client::TlsStream<tokio::net::TcpStream>, String, String), String> {
        let uri: hyper::Uri = request.url.parse().map_err(|_| format!("{at} is not an address"))?;
        if uri.scheme_str() != Some("https") {
            return Err(format!("{at} is not an https:// address: pill calls a hosted server over HTTPS only"));
        }
        let authority = uri.authority().ok_or_else(|| format!("{at} names no host"))?.clone();
        if authority.as_str().contains('@') {
            return Err(format!("{at} names a user"));
        }
        let host = authority.host().trim_start_matches('[').trim_end_matches(']').to_owned();
        let port = authority.port_u16().unwrap_or(443);
        // Resolved once and checked whole: only these pinned addresses are
        // ever dialled, never the name again.
        let addresses = public_addresses(self.resolver.as_ref(), &host, port).await?;
        let candidates: Vec<SocketAddr> = interleave_families(&addresses).into_iter().take(CONNECT_CANDIDATES_MOST).collect();
        let attempt = CONNECT_ATTEMPT_TIMEOUT.min(self.within);
        let tcp = happy_eyeballs(&candidates, HAPPY_EYEBALLS_STAGGER, attempt, tokio::net::TcpStream::connect).await.map_err(|()| failure::unreached(at))?;
        let _ = tcp.set_nodelay(true);
        let name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.clone()).map_err(|_| format!("{host} is not a name TLS can check"))?;
        let handshake = TLS_HANDSHAKE_TIMEOUT.min(self.within);
        let tls = tokio::time::timeout(handshake, tokio_rustls::TlsConnector::from(self.tls.clone()).connect(name, tcp))
            .await
            .map_err(|_| failure::tls_too_slow(at, handshake))?
            .map_err(|_| failure::tls_failed(at))?;
        let path = uri.path_and_query().map_or("/", |path| path.as_str()).to_owned();
        Ok((tls, authority.as_str().to_owned(), path))
    }
}

/// Plain `http://` to this machine alone, on a port the address names: a
/// developer's own sign-in broker (`crate::integrations::oauth_broker`),
/// never a hosted server.
pub struct LoopbackTransport;

impl LoopbackTransport {
    /// Whether `url` is one it calls: `http://127.0.0.1`, `localhost` or
    /// `[::1]` with a port, and no user.
    pub fn takes(url: &str) -> bool {
        LoopbackTransport::address(url).is_some()
    }

    fn address(url: &str) -> Option<(SocketAddr, String, String)> {
        let uri: hyper::Uri = url.parse().ok()?;
        let authority = uri.authority().filter(|authority| uri.scheme_str() == Some("http") && !authority.as_str().contains('@'))?;
        let ip: IpAddr = match authority.host() {
            "127.0.0.1" | "localhost" => std::net::Ipv4Addr::LOCALHOST.into(),
            "[::1]" => std::net::Ipv6Addr::LOCALHOST.into(),
            _ => return None,
        };
        Some((SocketAddr::new(ip, authority.port_u16()?), authority.as_str().to_owned(), uri.path_and_query().map_or("/", |path| path.as_str()).to_owned()))
    }

    /// Sends `request`, its whole answer waited for `within`.
    pub(crate) async fn send_within(&self, request: HttpRequest, within: Duration) -> Result<HttpResponse, String> {
        let at = shown(&request.url);
        let (address, host, path) = LoopbackTransport::address(&request.url).ok_or_else(|| format!("{at} is not on this machine"))?;
        let call = async {
            let tcp = tokio::net::TcpStream::connect(address).await.map_err(|_| failure::unreached(&at))?;
            exchange(tcp, request, &host, &path, RESPONSE_MOST, &at).await
        };
        tokio::time::timeout(within, call).await.map_err(|_| failure::not_answered_within(&at, within))?
    }
}

impl Transport for LoopbackTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        self.send_within(request, WITHIN).await
    }
}

/// How long a connection waits on one address before it also starts on the
/// next (RFC 8305's Connection Attempt Delay): a blackholed IPv6 route
/// never holds a server whose IPv4 answers.
pub const HAPPY_EYEBALLS_STAGGER: Duration = Duration::from_millis(250);
/// The most one address is waited on to connect (and never past the
/// transport's own `within`).
pub const CONNECT_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(5);
/// The most a TLS handshake is waited on (and never past the transport's
/// own `within`).
pub const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// The most addresses one connection tries.
pub const CONNECT_CANDIDATES_MOST: usize = 8;
/// The most of one connection's addresses dialled at once: a server whose
/// every address drops everything (a blackhole) holds this many sockets
/// open, never all [`CONNECT_CANDIDATES_MOST`] each stagger starts.
///
/// The price is latency when the first few addresses of one family are
/// all blackholed: with every slot held, the 4th starts only when the 1st
/// times out ([`CONNECT_ATTEMPT_TIMEOUT`], ~5 s) rather than on its stagger
/// (~0.75 s), and 8 blackholed addresses give up in ~15.25 s rather than
/// ~6.75 s. That is past a list attempt's own time
/// (`mcp_proxy::REMOTE_LIST_ATTEMPT_TIMEOUT`, 10 s), so such a list is
/// hedged instead of failing fast and being retried, and one whose every
/// address is blackholed ends at the list's 25 s window
/// (`mcp_proxy::REMOTE_AWAY` at ~25 s, against ~14.5 s for a fail-fast
/// attempt plus its retry). A dual-stack server is unaffected when the
/// other family's *first* address answers: [`interleave_families`] puts it
/// 2nd, dialled at ~0.25 s; that family's 2nd address is candidate #4, and
/// waits for a slot like any other.
pub const CONNECT_IN_FLIGHT_MOST: usize = 3;

/// Addresses in the order a connection tries them (RFC 8305 §4): the
/// families alternated, starting with the first one resolved, each
/// family's own order kept.
pub fn interleave_families(addresses: &[SocketAddr]) -> Vec<SocketAddr> {
    let Some(first) = addresses.first() else { return Vec::new() };
    let leading_v6 = first.is_ipv6();
    let (lead, other): (Vec<SocketAddr>, Vec<SocketAddr>) = addresses.iter().partition(|address| address.is_ipv6() == leading_v6);
    let (mut lead, mut other) = (lead.into_iter(), other.into_iter());
    let mut out = Vec::with_capacity(addresses.len());
    loop {
        match (lead.next(), other.next()) {
            (None, None) => return out,
            (one, two) => out.extend(one.into_iter().chain(two)),
        }
    }
}

/// The first of `candidates` to connect (RFC 8305 §5): each started
/// `stagger` after the one before while none has connected, or at once as
/// one fails; each held to `attempt`, and never more than
/// [`CONNECT_IN_FLIGHT_MOST`] dialling at once (the next waits for one to
/// fail). The losers are dropped (cancelled) the moment one connects.
/// Every one failing, or none given: an error.
async fn happy_eyeballs<S, F, Fut>(candidates: &[SocketAddr], stagger: Duration, attempt: Duration, connect: F) -> Result<S, ()>
where
    F: Fn(SocketAddr) -> Fut,
    Fut: Future<Output = std::io::Result<S>>,
{
    use futures_util::stream::{FuturesUnordered, StreamExt};
    let mut next = 0usize;
    let mut pending = FuturesUnordered::new();
    let start = |address: SocketAddr| {
        let dialling = connect(address);
        async move { tokio::time::timeout(attempt, dialling).await.ok().and_then(Result::ok) }
    };
    loop {
        if pending.is_empty() {
            let Some(address) = candidates.get(next) else { return Err(()) };
            next += 1;
            pending.push(start(*address));
        }
        // Another started on its stagger only while there is room for it.
        let more = next < candidates.len() && pending.len() < CONNECT_IN_FLIGHT_MOST;
        tokio::select! {
            Some(done) = pending.next() => match done {
                Some(stream) => return Ok(stream),
                // Failed: the next starts at once, without its stagger.
                None => {
                    if let Some(address) = candidates.get(next) {
                        next += 1;
                        pending.push(start(*address));
                    }
                }
            },
            () = tokio::time::sleep(stagger), if more => {
                if let Some(address) = candidates.get(next) {
                    next += 1;
                    pending.push(start(*address));
                }
            }
        }
    }
}

/// One HTTP/1.1 request over a connection already made (and checked), and
/// its answer read to at most `most` bytes.
async fn exchange<Io>(io: Io, request: HttpRequest, host: &str, path: &str, most: usize, at: &str) -> Result<HttpResponse, String>
where
    Io: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let response = send_on(io, request, host, path, at).await?;
    let status = response.status().as_u16();
    let headers = response.headers().iter().filter_map(|(name, value)| value.to_str().ok().map(|value| (name.as_str().to_owned(), value.to_owned()))).collect();
    // Too long is the server's answer, the same if asked again; broken off is
    // the connection's, and may be asked once more ([`PostFailure`]).
    let body = Limited::new(response.into_body(), most)
        .collect()
        .await
        .map_err(|err| failure::unread(at, most, err.as_ref()))?
        .to_bytes()
        .to_vec();
    Ok(HttpResponse { status, headers, body })
}

/// [`exchange`], its body passed on as it comes ([`BodyChunks`]) until it
/// ends, passes `most` bytes or `deadline`, or its reader lets it go: the
/// connection is then dropped at once, even while the server says nothing
/// (an event stream held open).
async fn exchange_open<Io>(io: Io, request: HttpRequest, host: &str, path: &str, most: usize, at: &str, deadline: tokio::time::Instant) -> Result<(HttpResponse, BodyChunks), String>
where
    Io: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let response = send_on(io, request, host, path, at).await?;
    let status = response.status().as_u16();
    let headers = response.headers().iter().filter_map(|(name, value)| value.to_str().ok().map(|value| (name.as_str().to_owned(), value.to_owned()))).collect();
    let (tx, rx) = tokio::sync::mpsc::channel(16);
    let mut body = response.into_body();
    let at = at.to_owned();
    tokio::spawn(async move {
        let mut read = 0usize;
        loop {
            let read_frame = tokio::select! {
                // Let go by its reader: the body, and with it the
                // connection, dropped now.
                () = tx.closed() => return,
                read_frame = tokio::time::timeout_at(deadline, body.frame()) => read_frame,
            };
            let frame = match read_frame {
                Err(_) => {
                    let _ = tx.send(Err(failure::unfinished(&at))).await;
                    return;
                }
                Ok(None) => return,
                Ok(Some(Err(_))) => {
                    let _ = tx.send(Err(failure::broke_off(&at))).await;
                    return;
                }
                Ok(Some(Ok(frame))) => frame,
            };
            let Ok(data) = frame.into_data() else { continue };
            read = read.saturating_add(data.len());
            if read > most {
                let _ = tx.send(Err(failure::too_long(&at, most))).await;
                return;
            }
            if tx.send(Ok(data.to_vec())).await.is_err() {
                return;
            }
        }
    });
    Ok((HttpResponse { status, headers, body: Vec::new() }, rx))
}

/// One HTTP/1.1 request sent over a connection already made, and its
/// answer's head. It says [`USER_AGENT`] where the request names none.
async fn send_on<Io>(io: Io, request: HttpRequest, host: &str, path: &str, at: &str) -> Result<hyper::Response<hyper::body::Incoming>, String>
where
    Io: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, connection) = hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(io)).await.map_err(|_| failure::unreached(at))?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let mut builder = hyper::Request::builder().method(request.method).uri(path).header("host", host);
    if request.header("user-agent").is_none() {
        builder = builder.header("user-agent", USER_AGENT);
    }
    for (name, value) in &request.headers {
        // Never a name or value HTTP cannot carry (a line break in either
        // would add a header): not sent at all. Neither is said back.
        let name = hyper::header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| format!("{at} cannot be called: a header's name is not one"))?;
        let value = hyper::header::HeaderValue::from_str(value).map_err(|_| format!("{at} cannot be called: a header's value is not one"))?;
        builder = builder.header(name, value);
    }
    let built = builder.body(Full::new(Bytes::from(request.body))).map_err(|_| format!("{at} cannot be called"))?;
    sender.send_request(built).await.map_err(|_| failure::unreached(at))
}

impl Transport for HyperTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let at = shown(&request.url);
        tokio::time::timeout(self.within, self.call(request, &at)).await.map_err(|_| failure::not_answered_within(&at, self.within))?
    }

    async fn open(&self, request: HttpRequest) -> Result<(HttpResponse, BodyChunks), String>
    where
        Self: Sync,
    {
        let at = shown(&request.url);
        let deadline = tokio::time::Instant::now() + self.within;
        let opened = async {
            let (tls, authority, path) = self.connect(&request, &at).await?;
            exchange_open(tls, request, &authority, &path, self.most, &at, deadline).await
        };
        tokio::time::timeout_at(deadline, opened).await.map_err(|_| failure::not_answered_within(&at, self.within))?
    }

    #[cfg(test)]
    fn response_most(&self) -> Option<usize> {
        Some(self.most)
    }
}

/// An address as it may be shown: scheme, host and path; never a query,
/// a fragment or a user.
pub(crate) fn shown(url: &str) -> String {
    let cut = url.find(['?', '#']).unwrap_or(url.len());
    let url = &url[..cut];
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let authority_end = rest.find('/').unwrap_or(rest.len());
            let (authority, path) = rest.split_at(authority_end);
            let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
            format!("{scheme}://{host}{path}")
        }
        None => url.to_owned(),
    }
}

/// An answer that is not a redirect, or why not: the engine never follows
/// one, so a token or code never crosses to another origin.
fn no_redirect(response: &HttpResponse, at: &str) -> Result<(), String> {
    if (300..400).contains(&response.status) {
        return Err(format!("{at} answered with a redirect ({}): pill never follows one", response.status));
    }
    Ok(())
}

async fn send<T: Transport>(transport: &T, request: HttpRequest) -> Result<HttpResponse, String> {
    let at = shown(&request.url);
    let response = transport.send(request).await?;
    if response.body.len() > RESPONSE_MOST {
        return Err(failure::too_long(&at, RESPONSE_MOST));
    }
    no_redirect(&response, &at)?;
    Ok(response)
}

// ------------------------------------------------------------- addresses

/// An `https://` address, in parts.
#[derive(Clone, Debug, PartialEq, Eq)]
struct HttpsUrl {
    /// Lower case; an IPv6 address keeps its brackets.
    host: String,
    port: Option<u16>,
    /// As written: empty, or from `/`.
    path: String,
    query: Option<String>,
    fragment: Option<String>,
    user: bool,
}

impl HttpsUrl {
    fn origin(&self) -> String {
        match self.port {
            Some(port) if port != 443 => format!("https://{}:{port}", self.host),
            _ => format!("https://{}", self.host),
        }
    }
}

fn parse_https(url: &str) -> Result<HttpsUrl, String> {
    let bad = || format!("`{}` is not an https:// address", shown(url));
    if !url.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://")) || url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err(bad());
    }
    let rest = &url[8..];
    let (rest, fragment) = match rest.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment.to_owned())),
        None => (rest, None),
    };
    let (rest, query) = match rest.split_once('?') {
        Some((rest, query)) => (rest, Some(query.to_owned())),
        None => (rest, None),
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let (authority, path) = rest.split_at(authority_end);
    let user = authority.contains('@');
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let (host, port) = if authority.starts_with('[') {
        match authority.split_once(']') {
            Some((host, "")) => (format!("{host}]"), None),
            // Nothing but a port follows the `]`: `[::1]junk` is no address.
            Some((host, after)) => (format!("{host}]"), Some(after.strip_prefix(':').ok_or_else(bad)?)),
            None => return Err(bad()),
        }
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_owned(), Some(port)),
            None => (authority.to_owned(), None),
        }
    };
    // Only a bracketed host holds a `:`: `host:443:443` is no address.
    if host.is_empty() || (!host.starts_with('[') && host.contains(':')) {
        return Err(bad());
    }
    let port = match port {
        Some(port) => Some(port.parse::<u16>().ok().filter(|port| *port >= 1).ok_or_else(bad)?),
        None => None,
    };
    Ok(HttpsUrl { host: host.to_ascii_lowercase(), port, path: path.to_owned(), query, fragment, user })
}

/// A protected resource's address as RFC 8707 and RFC 9728 compare it: the
/// scheme and host in lower case, `:443` dropped, no user, query or
/// fragment (refused), an empty path read as `/`, any other path kept as
/// written.
pub fn canonical_resource(url: &str) -> Result<String, String> {
    let parsed = parse_https(url)?;
    if parsed.user || parsed.query.is_some() || parsed.fragment.is_some() {
        return Err(format!("`{}` names a user, a query or a fragment: a resource's address takes none", shown(url)));
    }
    let path = if parsed.path.is_empty() { "/" } else { parsed.path.as_str() };
    Ok(format!("{}{path}", parsed.origin()))
}

/// Whether two addresses are one server's ([`canonical_resource`]), path and
/// all: never where either does not read as a resource.
pub fn same_resource(a: &str, b: &str) -> bool {
    matches!((canonical_resource(a), canonical_resource(b)), (Ok(a), Ok(b)) if a == b)
}

/// An authorization server's issuer as RFC 8414 compares it: as
/// [`canonical_resource`] reads an address.
pub fn canonical_issuer(url: &str) -> Result<String, String> {
    canonical_resource(url).map_err(|_| format!("`{}` is not an issuer: an https:// address with no user, query or fragment", shown(url)))
}

/// Whether two issuers are one ([`canonical_issuer`]): never where either
/// does not read as an issuer.
pub fn same_issuer(a: &str, b: &str) -> bool {
    matches!((canonical_issuer(a), canonical_issuer(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether a token's `iss` is `issuer` ([`same_issuer`]), or the root of its
/// origin: the same scheme, host and port, and no path but `/`. Never
/// another path, a subdomain or a parent.
///
/// Atlassian's issuer, as discovered, is a path on `https://auth.atlassian.com`,
/// and its token endpoint is that host's `/oauth/token`, outside the path.
/// Only [`uuid_audience_prefixes`] count in a token of the root's.
fn same_issuer_or_origin_root(iss: &str, issuer: &str) -> bool {
    let (Ok(iss), Ok(issuer)) = (canonical_issuer(iss), canonical_issuer(issuer)) else { return false };
    iss == issuer || (same_origin(&iss, &issuer) && parse_https(&iss).is_ok_and(|iss| iss.path == "/"))
}

/// Whether two `https://` addresses share an origin (host and port).
pub fn same_origin(a: &str, b: &str) -> bool {
    match (parse_https(a), parse_https(b)) {
        (Ok(a), Ok(b)) => !a.user && !b.user && a.origin() == b.origin(),
        _ => false,
    }
}

/// `%XX` decoded, `+` read as a space: a query's value.
pub(crate) fn percent_decode(value: &str) -> String {
    pill_proto::wire::oauth_percent_decode(value)
}

/// Standard base64 with padding: HTTP Basic's.
pub(crate) fn base64_standard(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |acc, b| (acc << 8) | *b as u32) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn random(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|err| format!("no random bytes: {err}"))?;
    Ok(base64url(&buf))
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}

// ------------------------------------------------ WWW-Authenticate: Bearer

/// What a `WWW-Authenticate: Bearer` challenge says (RFC 6750 3, RFC 9728
/// 5.1). Values holding a control character are dropped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BearerChallenge {
    pub resource_metadata: Option<String>,
    pub scope: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

/// The first `Bearer` challenge among a `WWW-Authenticate` header's
/// challenges (`Basic realm="x", Bearer resource_metadata="..."`), its
/// parameters read by name in any case, quoted strings unescaped, the
/// first of a repeated parameter kept.
pub fn parse_www_authenticate(header: &str) -> Option<BearerChallenge> {
    let bytes = header.as_bytes();
    let tchar = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    let mut i = 0;
    let mut scheme: Option<String> = None;
    let mut found: Option<BearerChallenge> = None;
    let mut bearer = BearerChallenge::default();
    let finish = |scheme: &Option<String>, bearer: &mut BearerChallenge, found: &mut Option<BearerChallenge>| {
        if found.is_none() && scheme.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("bearer")) {
            *found = Some(std::mem::take(bearer));
        }
        *bearer = BearerChallenge::default();
    };
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t' || bytes[i] == b',') {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && tchar(bytes[i]) {
            i += 1;
        }
        if start == i {
            // Not a token: skip a stray byte.
            i += 1;
            continue;
        }
        let word = &header[start..i];
        let mut j = i;
        while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
            j += 1;
        }
        let is_param = j < bytes.len() && bytes[j] == b'=' && !(j + 1 < bytes.len() && bytes[j + 1] == b'=');
        if !is_param {
            if j < bytes.len() && bytes[j] == b'=' {
                // token68 (`abc==`): skip it.
                while j < bytes.len() && bytes[j] != b',' {
                    j += 1;
                }
                i = j;
                continue;
            }
            finish(&scheme, &mut bearer, &mut found);
            scheme = Some(word.to_owned());
            i = j;
            continue;
        }
        // A parameter of the current scheme.
        j += 1;
        while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
            j += 1;
        }
        let mut value = String::new();
        if j < bytes.len() && bytes[j] == b'"' {
            j += 1;
            let mut raw = Vec::new();
            while j < bytes.len() && bytes[j] != b'"' {
                if bytes[j] == b'\\' && j + 1 < bytes.len() {
                    j += 1;
                }
                raw.push(bytes[j]);
                j += 1;
            }
            j += 1;
            value = String::from_utf8_lossy(&raw).into_owned();
        } else {
            let value_start = j;
            while j < bytes.len() && tchar(bytes[j]) || (j < bytes.len() && matches!(bytes[j], b'/' | b':' | b'=' | b'?')) {
                j += 1;
            }
            value.push_str(&header[value_start..j.min(header.len())]);
        }
        i = j;
        if value.chars().any(char::is_control) {
            continue;
        }
        let slot = match word.to_ascii_lowercase().as_str() {
            "resource_metadata" => &mut bearer.resource_metadata,
            "scope" => &mut bearer.scope,
            "error" => &mut bearer.error,
            "error_description" => &mut bearer.error_description,
            _ => continue,
        };
        if slot.is_none() {
            *slot = Some(value);
        }
    }
    finish(&scheme, &mut bearer, &mut found);
    found
}

// ---------------------------------------- RFC 9728 protected resource

/// A protected resource's metadata (RFC 9728), checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectedResource {
    /// Where it was read.
    pub metadata_url: String,
    /// Its `resource` as written, which is the server's
    /// ([`canonical_resource`]).
    pub resource: String,
    /// Each a public `https://` address.
    pub authorization_servers: Vec<String>,
    pub scopes_supported: Vec<String>,
}

/// Where a server's RFC 9728 metadata is read, in order: the challenge's
/// `resource_metadata` alone where it names one (a public `https://`
/// address on the server's own origin, or the sign-in stops), else
/// `/.well-known/oauth-protected-resource<path>` for a server not at its
/// root, then `/.well-known/oauth-protected-resource`.
pub fn protected_resource_candidates(mcp_url: &str, challenge: Option<&BearerChallenge>) -> Result<Vec<String>, String> {
    let server = parse_https(mcp_url)?;
    if let Some(named) = challenge.and_then(|challenge| challenge.resource_metadata.as_deref()) {
        check_runtime_public_https("resource_metadata", named)?;
        if !same_origin(named, mcp_url) {
            return Err(format!("the server named its metadata at `{}`, on another origin than {}: refused", shown(named), server.origin()));
        }
        return Ok(vec![named.to_owned()]);
    }
    let origin = server.origin();
    let mut candidates = Vec::new();
    if !server.path.is_empty() && server.path != "/" {
        candidates.push(format!("{origin}/.well-known/oauth-protected-resource{}", server.path));
    }
    candidates.push(format!("{origin}/.well-known/oauth-protected-resource"));
    Ok(candidates)
}

/// A protected resource's metadata document, checked against the server
/// it was read for: its `resource` the server's address exactly, or (read
/// at one of the server's own two well-known addresses alone,
/// [`is_own_well_known_protected_resource_metadata`]) the server's origin,
/// an authorization server named, each a public `https://` address, and a
/// header bearer token taken where it lists how tokens are sent.
///
/// The origin is a deliberate, bounded interop exception to RFC 9728 3.3,
/// whose second paragraph has a document read from a `WWW-Authenticate`
/// `resource_metadata` address name exactly the address the client asked
/// for (here the server's). Slack's `https://mcp.slack.com/mcp` names its
/// origin from the origin's root document, and Brex's
/// `https://api.brex.com/mcp` from its exact path-inserted one
/// (`https://api.brex.com/.well-known/oauth-protected-resource/mcp`), so
/// the exception holds at those two addresses alone, compared canonically,
/// and for the exact origin alone (never a parent, sibling or other path).
/// A document anywhere else (a sibling or deeper path, a trailing slash, a
/// query, a user, another port or origin) must name the server's address
/// exactly, as the RFC says. What is kept is what the server declared, as it
/// wrote it: the RFC 8707 `resource` every request then names
/// ([`Discovery::resource`]). A server at its root that declares
/// `https://mcp.stripe.com` is never sent `https://mcp.stripe.com/`, which a
/// strict one refuses (`invalid_target`).
pub fn read_protected_resource(body: &[u8], metadata_url: &str, mcp_url: &str) -> Result<ProtectedResource, String> {
    let at = shown(metadata_url);
    let value: Value = serde_json::from_slice(body).map_err(|_| format!("{at} is not JSON"))?;
    let resource = value.get("resource").and_then(Value::as_str).ok_or_else(|| format!("{at} names no resource"))?;
    let expected = canonical_resource(mcp_url)?;
    let declared = canonical_resource(resource)?;
    if declared != expected && !(is_own_well_known_protected_resource_metadata(metadata_url, mcp_url) && declared == canonical_resource(&parse_https(mcp_url)?.origin())?) {
        return Err(format!("{at} is the metadata of `{}`, not of {expected}: refused", shown(resource)));
    }
    let authorization_servers = strings(value.get("authorization_servers"));
    if authorization_servers.is_empty() {
        return Err(format!("{at} names no authorization server"));
    }
    for server in &authorization_servers {
        check_runtime_public_https("authorization_servers", server)?;
    }
    if let Some(methods) = value.get("bearer_methods_supported").and_then(Value::as_array) {
        if !methods.is_empty() && !methods.iter().any(|method| method.as_str() == Some("header")) {
            return Err(format!("{at} takes a token only outside the Authorization header, which pill never does"));
        }
    }
    Ok(ProtectedResource { metadata_url: metadata_url.to_owned(), resource: resource.to_owned(), authorization_servers, scopes_supported: strings(value.get("scopes_supported")) })
}

/// Whether `metadata_url` is exactly one of `mcp_url`'s own RFC 9728
/// documents: its origin's root one
/// (`https://<host>[:port]/.well-known/oauth-protected-resource`), or, for
/// a server below its root, the one with its path inserted exactly
/// (`https://<host>[:port]/.well-known/oauth-protected-resource<path>`).
/// The same scheme, host and port, that path alone, no user, query or
/// fragment, no trailing slash the server's own path lacks, no sibling or
/// deeper path.
fn is_own_well_known_protected_resource_metadata(metadata_url: &str, mcp_url: &str) -> bool {
    let (Ok(metadata), Ok(server)) = (canonical_resource(metadata_url), parse_https(mcp_url)) else { return false };
    if server.user || server.query.is_some() || server.fragment.is_some() {
        return false;
    }
    let root = format!("{}/.well-known/oauth-protected-resource", server.origin());
    metadata == root || (!server.path.is_empty() && server.path != "/" && metadata == format!("{root}{}", server.path))
}

/// The server's RFC 9728 metadata, read at the first candidate that has
/// it ([`protected_resource_candidates`]). One found that does not match
/// stops the sign-in: it is never passed over for another.
///
/// A challenge may name a `resource_metadata` on another origin (Zoom's
/// `https://mcp.zoom.us/mcp/meeting/streamable` names one on
/// `https://zoom.us`). That address is never fetched. Where it is itself a
/// public `https://` one, the server's own two well-known addresses are
/// read instead, as for a challenge that names none: whoever answers there
/// is the server the member chose, and the document is held to every rule
/// of [`read_protected_resource`]. Where neither has one, the refusal of
/// the address named is said, and what the server's own two answered with
/// it: an outage there is never told as the refusal alone. An address that
/// is not a public `https://` one stops the sign-in with nothing sent.
pub async fn discover_protected_resource<T: Transport>(transport: &T, mcp_url: &str, challenge: Option<&BearerChallenge>) -> Result<ProtectedResource, String> {
    let (candidates, refused) = match protected_resource_candidates(mcp_url, challenge) {
        Ok(candidates) => (candidates, None),
        Err(why) => match challenge.and_then(|challenge| challenge.resource_metadata.as_deref()) {
            Some(named) if check_runtime_public_https("resource_metadata", named).is_ok() && !same_origin(named, mcp_url) => (protected_resource_candidates(mcp_url, None)?, Some(why)),
            _ => return Err(why),
        },
    };
    let mut why = Vec::new();
    for candidate in candidates {
        let at = shown(&candidate);
        match send(transport, HttpRequest::get(&candidate)).await {
            Ok(response) if response.status == 200 => return read_protected_resource(&response.body, &candidate, mcp_url),
            Ok(response) => why.push(format!("{at} answered {}", response.status)),
            Err(err) => why.push(err),
        }
    }
    let why = why.join("; ");
    Err(match refused {
        Some(refused) => format!("{refused}, and it has none of its own: {why}"),
        None => format!("no protected resource metadata was found for {}: {why}", shown(mcp_url)),
    })
}

// --------------------------------------- RFC 8414 authorization server

/// An authorization server's metadata (RFC 8414), checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorizationServer {
    /// Where it was read.
    pub metadata_url: String,
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub registration_endpoint: Option<String>,
    pub revocation_endpoint: Option<String>,
    pub scopes_supported: Vec<String>,
    pub code_challenge_methods_supported: Vec<String>,
    /// `None` where it says nothing (RFC 8414: `client_secret_basic`).
    pub token_endpoint_auth_methods_supported: Option<Vec<String>>,
    pub client_id_metadata_document_supported: bool,
    /// It names itself (`iss`) on every return it sends the browser back
    /// with (RFC 9207): one without is then refused
    /// ([`code_from_redirect`]).
    pub authorization_response_iss_parameter_supported: bool,
}

impl AuthorizationServer {
    /// Whether it offers PKCE with `S256` (`code_challenge_methods_supported`).
    pub fn offers_s256(&self) -> bool {
        self.code_challenge_methods_supported.iter().any(|method| method == "S256")
    }
}

/// Where an issuer's metadata is read, in order (RFC 8414 3.1, then
/// OpenID Connect Discovery's two forms): `/.well-known/oauth-authorization-server<path>`,
/// `/.well-known/openid-configuration<path>` and
/// `<issuer>/.well-known/openid-configuration` for an issuer with a path;
/// the first two at the root for one without.
pub fn authorization_server_candidates(issuer: &str) -> Result<Vec<String>, String> {
    canonical_issuer(issuer)?;
    let parsed = parse_https(issuer)?;
    let origin = parsed.origin();
    let path = parsed.path.trim_end_matches('/');
    Ok(if path.is_empty() {
        vec![format!("{origin}/.well-known/oauth-authorization-server"), format!("{origin}/.well-known/openid-configuration")]
    } else {
        vec![
            format!("{origin}/.well-known/oauth-authorization-server{path}"),
            format!("{origin}/.well-known/openid-configuration{path}"),
            format!("{origin}{path}/.well-known/openid-configuration"),
        ]
    })
}

/// An authorization server's metadata document, checked against the
/// issuer asked for: that issuer exactly, PKCE `S256`, the `code` response
/// type where it lists them, and every endpoint a public `https://`
/// address.
pub fn read_authorization_server(body: &[u8], metadata_url: &str, issuer: &str) -> Result<AuthorizationServer, String> {
    let at = shown(metadata_url);
    let value: Value = serde_json::from_slice(body).map_err(|_| format!("{at} is not JSON"))?;
    let named = value.get("issuer").and_then(Value::as_str).ok_or_else(|| format!("{at} names no issuer"))?;
    if canonical_issuer(named)? != canonical_issuer(issuer)? {
        return Err(format!("{at} names the issuer `{}`, not `{}`: refused", shown(named), shown(issuer)));
    }
    let endpoint = |key: &str, required: bool| -> Result<Option<String>, String> {
        match value.get(key).and_then(Value::as_str) {
            Some(url) => {
                check_runtime_public_https(key, url)?;
                // RFC 6749 3.1 and 3.2: an endpoint has no fragment.
                if url.contains('#') {
                    return Err(format!("{at} names a {key} with a fragment: refused"));
                }
                Ok(Some(url.to_owned()))
            }
            None if required => Err(format!("{at} names no {key}")),
            None => Ok(None),
        }
    };
    let authorization_endpoint = endpoint("authorization_endpoint", true)?.unwrap_or_default();
    let token_endpoint = endpoint("token_endpoint", true)?.unwrap_or_default();
    let registration_endpoint = endpoint("registration_endpoint", false)?;
    let revocation_endpoint = endpoint("revocation_endpoint", false)?;
    let code_challenge_methods_supported = strings(value.get("code_challenge_methods_supported"));
    if !code_challenge_methods_supported.iter().any(|method| method == "S256") {
        return Err(format!("{at} does not offer PKCE with S256, which every sign-in uses"));
    }
    if let Some(types) = value.get("response_types_supported").and_then(Value::as_array) {
        if !types.iter().any(|kind| kind.as_str() == Some("code")) {
            return Err(format!("{at} does not offer the authorization code flow"));
        }
    }
    Ok(AuthorizationServer {
        metadata_url: metadata_url.to_owned(),
        issuer: named.to_owned(),
        authorization_endpoint,
        token_endpoint,
        registration_endpoint,
        revocation_endpoint,
        scopes_supported: strings(value.get("scopes_supported")),
        code_challenge_methods_supported,
        token_endpoint_auth_methods_supported: value.get("token_endpoint_auth_methods_supported").and_then(Value::as_array).map(|_| strings(value.get("token_endpoint_auth_methods_supported"))),
        client_id_metadata_document_supported: value.get("client_id_metadata_document_supported").and_then(Value::as_bool) == Some(true),
        authorization_response_iss_parameter_supported: value.get("authorization_response_iss_parameter_supported").and_then(Value::as_bool) == Some(true),
    })
}

/// An issuer's metadata, read at the first candidate that has it
/// ([`authorization_server_candidates`]). One found that does not match
/// stops the sign-in.
pub async fn discover_authorization_server<T: Transport>(transport: &T, issuer: &str) -> Result<AuthorizationServer, String> {
    let mut why = Vec::new();
    for candidate in authorization_server_candidates(issuer)? {
        let at = shown(&candidate);
        match send(transport, HttpRequest::get(&candidate)).await {
            Ok(response) if response.status == 200 => return read_authorization_server(&response.body, &candidate, issuer),
            Ok(response) => why.push(format!("{at} answered {}", response.status)),
            Err(err) => why.push(err),
        }
    }
    Err(format!("no authorization server metadata was found for {}: {}", shown(issuer), why.join("; ")))
}

// ------------------------------------------------------------ discovery

/// What a server's sign-in needs, found and checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    pub mcp_url: String,
    /// The RFC 8707 `resource` every request names: the protected
    /// resource's own (`protected.resource`), as the server declared it.
    pub resource: String,
    pub challenge: Option<BearerChallenge>,
    pub protected: ProtectedResource,
    pub server: AuthorizationServer,
}

/// The unauthenticated `initialize` the server is first sent.
pub fn probe_request(mcp_url: &str) -> HttpRequest {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": PROBE_PROTOCOL_VERSION, "capabilities": {}, "clientInfo": { "name": CLIENT_NAME, "version": env!("CARGO_PKG_VERSION") } }
    });
    HttpRequest {
        method: "POST",
        url: mcp_url.to_owned(),
        headers: vec![("content-type".into(), "application/json".into()), ("accept".into(), "application/json, text/event-stream".into())],
        body: body.to_string().into_bytes(),
    }
}

/// The hosts a server's sign-in may use beside the server's own origin,
/// always at the standard port: whatever the server's metadata names, its
/// issuer and endpoints are held to these ([`discover`]).
#[derive(Clone, Copy, Debug)]
pub enum SignInHosts<'a> {
    /// Those the manifest's `permissions.network` names
    /// ([`IntegrationPermissions::allows`]).
    Network(&'a IntegrationPermissions),
    /// Where the server is one company's own subdomain of a vendor's domain
    /// ([`pill_plugin::integration::IntegrationManifest::tenant_sign_in_hosts`]):
    /// those written out in full alone. Another company's subdomain is never
    /// one, though `permissions.network` covers it with a `*.`.
    Tenant(&'a [String]),
}

impl SignInHosts<'_> {
    /// Whether a sign-in at `mcp_url` may use `url`, its `what`. Where a host
    /// `permissions.network` leaves out is all that stops it, the refusal
    /// names that host and where its author adds it.
    fn hold(&self, what: &str, url: &str, mcp_url: &str) -> Result<(), String> {
        let named = |host: &str| match self {
            SignInHosts::Network(permissions) => permissions.allows(host),
            SignInHosts::Tenant(named) => named.iter().any(|named| named == host),
        };
        // Its host, where it is one a manifest could name.
        let host = parse_https(url).ok().filter(|parsed| !parsed.user && parsed.port.is_none_or(|port| port == 443)).map(|parsed| parsed.host);
        if same_origin(url, mcp_url) || host.as_deref().is_some_and(named) {
            return Ok(());
        }
        let add = match (self, host) {
            (SignInHosts::Network(_), Some(host)) => format!(". If the server does sign in there, add `{host}` to permissions.network in the plugin's manifest"),
            _ => String::new(),
        };
        Err(format!("the server names its {what} at `{}`, on another host than its own: refused{add}", shown(url)))
    }

    /// Whether a sign-in at `mcp_url` may use every endpoint of `server` it
    /// is sent to. The revocation endpoint stops a sign-in only where the
    /// server is a company's own subdomain: anywhere else, one on a host not
    /// named is left uncalled ([`Self::revocation_endpoint`]).
    fn hold_endpoints(&self, server: &AuthorizationServer, mcp_url: &str) -> Result<(), String> {
        let endpoints = [
            ("authorization_endpoint", Some(&server.authorization_endpoint)),
            ("token_endpoint", Some(&server.token_endpoint)),
            ("registration_endpoint", server.registration_endpoint.as_ref()),
            ("revocation_endpoint", server.revocation_endpoint.as_ref().filter(|_| matches!(self, SignInHosts::Tenant(_)))),
        ];
        endpoints.into_iter().filter_map(|(what, url)| Some((what, url?))).try_for_each(|(what, url)| self.hold(what, url, mcp_url))
    }

    /// Where a sign-in at `mcp_url` is revoked once let go
    /// ([`RemoteMcpTokens::revocation_endpoint`]): the one `server` names,
    /// where it is a public `https://` address on a host the sign-in may use.
    /// None otherwise: a token or a client secret is never sent to a host the
    /// integration does not name, and the sign-in goes on without. None
    /// either where revoking ends more than the sign-in
    /// ([`revokes_whole_project`]).
    pub fn revocation_endpoint(&self, server: &AuthorizationServer, mcp_url: &str) -> Option<String> {
        const WHAT: &str = "revocation_endpoint";
        server.revocation_endpoint.clone().filter(|url| check_runtime_public_https(WHAT, url).is_ok() && !revokes_whole_project(url) && self.hold(WHAT, url, mcp_url).is_ok())
    }
}

/// Finds a hosted MCP server's sign-in ([`self`] steps 1 and 2): its
/// address a public `https://` one, its challenge read, its protected
/// resource metadata and then the first of its authorization servers
/// whose metadata is found and checked.
///
/// Every address the sign-in would use is held to the server's own origin or
/// a host `hosts` names ([`SignInHosts`]): the issuer before anything is asked
/// of it, then each endpoint its metadata names, so a code, a client secret
/// or a token is never sent to a host the integration does not name, nor to
/// another company's subdomain. A renewal goes to the token endpoint kept
/// from here.
pub async fn discover<T: Transport + Sync>(transport: &T, mcp_url: &str, hosts: SignInHosts<'_>) -> Result<Discovery, String> {
    check_runtime_public_https("remote_mcp_url", mcp_url)?;
    canonical_resource(mcp_url)?;
    // Its status and headers alone: a server that answers the `initialize`
    // on an event stream it holds open is never waited on for its end.
    let (probe, _) = transport.open(probe_request(mcp_url)).await?;
    no_redirect(&probe, &shown(mcp_url))?;
    let challenge = if probe.status == 401 { probe.headers_named("www-authenticate").find_map(parse_www_authenticate) } else { None };
    let protected = discover_protected_resource(transport, mcp_url, challenge.as_ref()).await?;
    // What the server declared ([`read_protected_resource`]): its address,
    // or its exact origin where its own root or exact path-inserted
    // well-known document names it.
    let resource = protected.resource.clone();
    let mut first_error = None;
    for issuer in &protected.authorization_servers {
        if let Err(why) = hosts.hold("sign-in server", issuer, mcp_url) {
            first_error.get_or_insert(why);
            continue;
        }
        let found = discover_authorization_server(transport, issuer).await.and_then(|server| hosts.hold_endpoints(&server, mcp_url).map(|()| server));
        match found {
            Ok(server) => return Ok(Discovery { mcp_url: mcp_url.to_owned(), resource, challenge, protected, server }),
            Err(why) => {
                first_error.get_or_insert(why);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| "the server names no authorization server".into()))
}

/// A bundle's other servers (`runtime.remote_mcp_servers` past its first,
/// `others`), each held to the sign-in found at its first (`first`): its
/// RFC 9728 metadata read as [`discover_protected_resource`] reads it (its
/// `resource` its own address), and naming the very authorization server
/// the first's sign-in is made at ([`canonical_issuer`]). The `resource`
/// each declared, in order ([`RemoteMcpTokens::bundle_resources`]). One
/// that names another authorization server, or none to be found, stops the
/// sign-in: one sign-in is never sent to a server that does not take it
/// from that issuer.
pub async fn discover_bundle<T: Transport>(transport: &T, first: &Discovery, others: &[String]) -> Result<Vec<String>, String> {
    let issuer = canonical_issuer(&first.server.issuer)?;
    let mut resources = Vec::with_capacity(others.len());
    for url in others {
        check_runtime_public_https("remote_mcp_servers", url)?;
        canonical_resource(url)?;
        let protected = discover_protected_resource(transport, url, None).await?;
        if !protected.authorization_servers.iter().any(|named| canonical_issuer(named).is_ok_and(|named| named == issuer)) {
            return Err(format!("{} signs in elsewhere than {}: one sign-in is never sent to it", shown(url), shown(&first.mcp_url)));
        }
        resources.push(protected.resource);
    }
    Ok(resources)
}

/// The scopes a sign-in asks for: the manifest's for the level where it
/// names some, else the server's challenge's, else what its metadata says
/// it supports (the MCP spec's order).
pub fn scopes_to_request(manifest: &[String], challenge: Option<&BearerChallenge>, protected: &ProtectedResource) -> Vec<String> {
    if !manifest.is_empty() {
        return manifest.to_vec();
    }
    if let Some(scope) = challenge.and_then(|challenge| challenge.scope.as_deref()).filter(|scope| !scope.trim().is_empty()) {
        return scope.split_whitespace().map(str::to_owned).collect();
    }
    protected.scopes_supported.clone()
}

// ---------------------------------------------------------------- client

/// How a sign-in's client proves itself at the token endpoint: as written
/// where the manifest says, else agreed with the server. A public client
/// (no secret) is `none`; a secret goes in HTTP Basic where the server
/// takes it, else in the form. A method the server lists no support for
/// is refused, never tried.
///
/// Where the server lists no methods (`token_endpoint_auth_methods_supported`
/// left out), RFC 8414 2 reads it as taking `client_secret_basic`. A public
/// client with PKCE `S256` (which every server here is held to) is still
/// taken as `none`, since it sends no secret to be refused; a secret goes
/// in HTTP Basic; `client_secret_post`, never advertised, is refused.
///
/// A manifest that declares `none` (a public PKCE app) is held to it even
/// where the server lists only secret methods: Xero lists
/// `client_secret_basic` and `client_secret_post`, yet its PKCE apps send
/// no secret. `none` is only ever taken with PKCE `S256` (`pkce_s256`: the
/// server's `code_challenge_methods_supported` names it), and sends no
/// secret whatever the client holds ([`plan_client`], [`token_request`]).
/// Left undeclared, the server's list is held to as before.
pub fn negotiate_token_auth(declared: Option<TokenEndpointAuthMethod>, has_secret: bool, supported: Option<&[String]>, pkce_s256: bool) -> Result<TokenEndpointAuthMethod, String> {
    let takes = |method: TokenEndpointAuthMethod| match supported {
        Some(list) => list.iter().any(|named| named == method.as_str()),
        // Listed nowhere: `none` (PKCE) and the RFC 8414 default,
        // `client_secret_basic`; never `client_secret_post`.
        None => method != TokenEndpointAuthMethod::ClientSecretPost,
    };
    let no_pkce = || "the authorization server does not offer PKCE with S256, which a public client (token_endpoint_auth_method none) needs".to_owned();
    match declared {
        Some(TokenEndpointAuthMethod::None) => {
            if !pkce_s256 {
                return Err(no_pkce());
            }
            Ok(TokenEndpointAuthMethod::None)
        }
        Some(method) => {
            if method.uses_secret() && !has_secret {
                return Err(format!("token_endpoint_auth_method {} sends a client secret, and none is set", method.as_str()));
            }
            if !takes(method) {
                return Err(format!("the authorization server does not take token_endpoint_auth_method {}", method.as_str()));
            }
            Ok(method)
        }
        None if !has_secret => {
            if !takes(TokenEndpointAuthMethod::None) {
                Err("the authorization server takes no public clients (token_endpoint_auth_method none): give this integration your own OAuth client with its secret".into())
            } else if !pkce_s256 {
                Err(no_pkce())
            } else {
                Ok(TokenEndpointAuthMethod::None)
            }
        }
        None => [TokenEndpointAuthMethod::ClientSecretBasic, TokenEndpointAuthMethod::ClientSecretPost]
            .into_iter()
            .find(|method| takes(*method))
            .ok_or_else(|| "the authorization server takes neither client_secret_basic nor client_secret_post for a client secret".into()),
    }
}

/// How a sign-in gets its client, chosen by [`plan_client`]. Its `Debug`
/// never shows a secret.
#[derive(Clone, PartialEq, Eq)]
pub enum ClientPlan {
    /// The member's own client.
    Byo { client_id: String, client_secret: Option<String>, method: TokenEndpointAuthMethod },
    /// A Client ID Metadata Document: its address is the client id.
    Cimd { client_id: String },
    /// RFC 7591 dynamic registration at this endpoint.
    Dcr { registration_endpoint: String },
}

impl std::fmt::Debug for ClientPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Byo { client_id, client_secret, method } => f.debug_struct("Byo").field("client_id", client_id).field("client_secret", &client_secret.as_ref().map(|_| "<sealed>")).field("method", method).finish(),
            Self::Cimd { client_id } => f.debug_struct("Cimd").field("client_id", client_id).finish(),
            Self::Dcr { registration_endpoint } => f.debug_struct("Dcr").field("registration_endpoint", registration_endpoint).finish(),
        }
    }
}

/// The client a sign-in uses: the member's own where given (always, under
/// `auto`), else a Client ID Metadata Document where the server takes one
/// and the manifest names it, else dynamic registration where the server
/// offers it, else an error that says what to do. An explicit
/// `registration` is held to: never quietly another.
pub fn plan_client(client: &RemoteMcpOauthClient, server: &AuthorizationServer) -> Result<ClientPlan, String> {
    let supported = server.token_endpoint_auth_methods_supported.as_deref();
    let pkce_s256 = server.offers_s256();
    let byo = |client_id: &String| -> Result<ClientPlan, String> {
        let method = negotiate_token_auth(client.token_endpoint_auth_method, client.client_secret.is_some(), supported, pkce_s256)?;
        let client_secret = if method.uses_secret() { client.client_secret.clone() } else { None };
        Ok(ClientPlan::Byo { client_id: client_id.clone(), client_secret, method })
    };
    let cimd = |url: &String| -> Result<ClientPlan, String> {
        check_cimd_url("cimd_url", url)?;
        // A document's client is public, and the server's own list is held
        // to: only the byo path's declared `none` reaches past it.
        negotiate_token_auth(None, false, supported, pkce_s256)?;
        Ok(ClientPlan::Cimd { client_id: url.clone() })
    };
    let dcr = |endpoint: &String| -> Result<ClientPlan, String> { Ok(ClientPlan::Dcr { registration_endpoint: endpoint.clone() }) };
    match client.registration {
        RemoteMcpClientRegistration::ByoClient => client.client_id.as_ref().map(byo).unwrap_or_else(|| Err("registration byo_client needs a client id".into())),
        RemoteMcpClientRegistration::Cimd => match (&client.cimd_url, server.client_id_metadata_document_supported) {
            (Some(url), true) => cimd(url),
            (None, _) => Err("registration cimd needs cimd_url".into()),
            (Some(_), false) => Err("the authorization server does not take client id metadata documents (client_id_metadata_document_supported)".into()),
        },
        RemoteMcpClientRegistration::Dcr => server.registration_endpoint.as_ref().map(dcr).unwrap_or_else(|| Err("the authorization server offers no dynamic client registration (registration_endpoint)".into())),
        RemoteMcpClientRegistration::Auto => {
            if let Some(client_id) = &client.client_id {
                return byo(client_id);
            }
            if let (Some(url), true) = (&client.cimd_url, server.client_id_metadata_document_supported) {
                return cimd(url);
            }
            if let Some(endpoint) = &server.registration_endpoint {
                return dcr(endpoint);
            }
            Err(format!(
                "{} offers neither client id metadata documents nor dynamic client registration: register an OAuth client with it, and give its client id (and secret, where it has one) in this integration's sign-in",
                shown(&server.issuer)
            ))
        }
    }
}

/// Whether a redirect address is a loopback one on this machine.
pub fn is_loopback_redirect(uri: &str) -> bool {
    check_remote_mcp_redirect_uri("redirect_uri", uri).is_ok() && uri.starts_with("http://")
}

/// A client registered by RFC 7591. Its `Debug` never shows the secret.
#[derive(Clone, PartialEq, Eq)]
pub struct RegisteredClient {
    pub client_id: String,
    pub client_secret: Option<String>,
    pub method: TokenEndpointAuthMethod,
}

impl std::fmt::Debug for RegisteredClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegisteredClient").field("client_id", &self.client_id).field("client_secret", &self.client_secret.as_ref().map(|_| "<sealed>")).field("method", &self.method).finish()
    }
}

/// The RFC 7591 registration a sign-in sends: a public client
/// (`token_endpoint_auth_method: none`) with one redirect, the code and
/// refresh grants, and the scopes it asks for. The redirect is a loopback
/// one on this machine, or a public `https://` one (a remote hub's own
/// callback), as [`check_remote_mcp_redirect_uri`] holds it: never another
/// `http://` host, a private address, a user or a fragment.
pub fn registration_request(redirect_uri: &str, scopes: &[String]) -> Result<Value, String> {
    check_remote_mcp_redirect_uri("redirect_uri", redirect_uri)?;
    let mut body = json!({
        "client_name": CLIENT_NAME,
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    if !scopes.is_empty() {
        body["scope"] = Value::String(scopes.join(" "));
    }
    Ok(body)
}

/// Why [`register_client`] made no client. Told apart by the answer's
/// status alone, never by its words, which are the server's to choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegisterError {
    /// The server refused this registration: a 4xx answer, but for the two
    /// that say nothing of it (408, a timeout; 429, too many requests).
    /// Another redirect may be taken.
    Refused(String),
    /// Anything else: a server down, slow, busy or not reached, an answer
    /// that could not be read, or a registration never sent. Another
    /// redirect would fare no better.
    Other(String),
}

impl std::fmt::Display for RegisterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) | Self::Other(why) => f.write_str(why),
        }
    }
}

impl From<String> for RegisterError {
    fn from(why: String) -> Self {
        Self::Other(why)
    }
}

/// Registers a public client at the server's registration endpoint
/// (RFC 7591), and reads back its id (and a secret, where the server
/// issued one anyway, with how it is sent).
pub async fn register_client<T: Transport>(transport: &T, server: &AuthorizationServer, redirect_uri: &str, scopes: &[String]) -> Result<RegisteredClient, RegisterError> {
    let endpoint = server.registration_endpoint.as_deref().ok_or_else(|| "the authorization server offers no dynamic client registration".to_owned())?;
    check_runtime_public_https("registration_endpoint", endpoint)?;
    let at = shown(endpoint);
    let body = registration_request(redirect_uri, scopes)?;
    let request = HttpRequest {
        method: "POST",
        url: endpoint.to_owned(),
        headers: vec![("content-type".into(), "application/json".into()), ("accept".into(), "application/json".into())],
        body: body.to_string().into_bytes(),
    };
    let response = send(transport, request).await?;
    if !(200..300).contains(&response.status) {
        // Only a 4xx is the server refusing this registration; a 5xx is the server at fault, whatever its body says
        // (`{"error":"Internal Server Error"}`), and a 408 or a 429 is it being slow or busy: each is worded as an
        // answer, never as a refusal.
        let status = response.status;
        let refused = (400..500).contains(&status) && status != 408 && status != 429;
        let said = match (oauth_error_of(&response.body), refused) {
            (Some((code, why)), true) => format!("{at} refused the registration: {code}{why}"),
            (None, true) => format!("{at} refused the registration ({status})"),
            (Some((code, why)), false) => format!("{at} answered {status}: {code}{why}"),
            (None, false) => format!("{at} answered {status}"),
        };
        return Err(if refused { RegisterError::Refused(said) } else { RegisterError::Other(said) });
    }
    let value: Value = serde_json::from_slice(&response.body).map_err(|_| format!("{at} answered with no JSON"))?;
    // The id is used as given or not at all: never trimmed or changed.
    let client_id = value
        .get("client_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.trim() == *id && !id.chars().any(char::is_control))
        .ok_or_else(|| format!("{at} gave no client id it can be used as"))?;
    let client_secret = value.get("client_secret").and_then(Value::as_str).filter(|secret| !secret.is_empty()).map(str::to_owned);
    let method = match value.get("token_endpoint_auth_method").and_then(Value::as_str) {
        Some(named) => serde_json::from_value::<TokenEndpointAuthMethod>(Value::String(named.to_owned())).map_err(|_| format!("{at} registered the client with a token endpoint method pill does not use"))?,
        None if client_secret.is_some() => negotiate_token_auth(None, true, server.token_endpoint_auth_methods_supported.as_deref(), server.offers_s256())?,
        None => TokenEndpointAuthMethod::None,
    };
    if method.uses_secret() && client_secret.is_none() {
        return Err(RegisterError::Other(format!("{at} registered a client that sends a secret, and gave none")));
    }
    Ok(RegisteredClient { client_id: client_id.to_owned(), client_secret, method })
}

// ------------------------------------------------------------------ CIMD

/// A Client ID Metadata Document's address: [`check_cimd_url`].
pub fn validate_cimd_url(url: &str) -> Result<(), String> {
    check_cimd_url("cimd_url", url)
}

/// A Client ID Metadata Document, checked: an object whose `client_id` is
/// its own address exactly, a public client (`token_endpoint_auth_method:
/// none`, no secret), the code and refresh grants alone, the `code`
/// response type alone, and one or more redirect addresses, each a
/// loopback or public `https://` one.
pub fn validate_cimd_document(document: &Value, cimd_url: &str) -> Result<(), String> {
    validate_cimd_url(cimd_url)?;
    let object = document.as_object().ok_or("a client id metadata document is a JSON object")?;
    if object.get("client_id").and_then(Value::as_str) != Some(cimd_url) {
        return Err("the document's client_id is not its own address".into());
    }
    if object.get("token_endpoint_auth_method").and_then(Value::as_str) != Some("none") {
        return Err("the document's token_endpoint_auth_method is not none: a metadata document's client is public".into());
    }
    if object.contains_key("client_secret") || object.contains_key("client_secret_expires_at") {
        return Err("the document carries a client secret: a metadata document's client is public".into());
    }
    let mut grants = strings(object.get("grant_types"));
    grants.sort();
    if grants != ["authorization_code", "refresh_token"] {
        return Err("the document's grant_types are not authorization_code and refresh_token".into());
    }
    if strings(object.get("response_types")) != ["code"] {
        return Err("the document's response_types are not [\"code\"]".into());
    }
    let redirects = object.get("redirect_uris").and_then(Value::as_array).ok_or("the document names no redirect_uris")?;
    if redirects.is_empty() {
        return Err("the document names no redirect_uris".into());
    }
    for redirect in redirects {
        let redirect = redirect.as_str().ok_or("a redirect_uris entry is not a string")?;
        check_remote_mcp_redirect_uri("redirect_uris", redirect)?;
    }
    Ok(())
}

/// The Client ID Metadata Document for `cimd_url`, as pill publishes it:
/// [`validate_cimd_document`] holds.
pub fn build_cimd_document(cimd_url: &str, redirect_uris: &[String], client_name: &str) -> Result<Value, String> {
    let document = json!({
        "client_id": cimd_url,
        "client_name": client_name,
        "redirect_uris": redirect_uris,
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    validate_cimd_document(&document, cimd_url)?;
    Ok(document)
}

/// Reads the document at `cimd_url` as a server would: its address
/// checked first ([`validate_cimd_url`]), then the document
/// ([`validate_cimd_document`]); never a redirect followed.
async fn read_cimd_document<T: Transport>(transport: &T, cimd_url: &str) -> Result<Value, String> {
    validate_cimd_url(cimd_url)?;
    let at = shown(cimd_url);
    let response = send(transport, HttpRequest::get(cimd_url)).await?;
    if response.status != 200 {
        return Err(failure::answered(&at, response.status));
    }
    let document: Value = serde_json::from_slice(&response.body).map_err(|_| format!("{at} is not JSON"))?;
    validate_cimd_document(&document, cimd_url).map_err(|why| format!("{at}: {why}"))?;
    Ok(document)
}

/// The redirect addresses the document at `cimd_url` lists, read and
/// checked as [`read_cimd_document`] does: one or more, each a loopback or
/// public `https://` address. A sign-in through it sends the browser to
/// one of these alone.
pub async fn fetch_cimd_redirects<T: Transport>(transport: &T, cimd_url: &str) -> Result<Vec<String>, String> {
    let document = read_cimd_document(transport, cimd_url).await?;
    Ok(strings(document.get("redirect_uris")))
}

/// Reads the document at `cimd_url` as a server would, and checks it
/// lists `redirect_uri`: a sign-in through it would be refused otherwise.
pub async fn fetch_cimd_document<T: Transport>(transport: &T, cimd_url: &str, redirect_uri: &str) -> Result<Value, String> {
    let at = shown(cimd_url);
    let document = read_cimd_document(transport, cimd_url).await?;
    if !strings(document.get("redirect_uris")).iter().any(|listed| listed == redirect_uri) {
        return Err(format!("{at} does not list this sign-in's redirect address"));
    }
    Ok(document)
}

// ------------------------------------------------------- authorization

/// A sign-in started. Its `Debug` never shows the verifier.
#[derive(Clone, PartialEq, Eq)]
pub struct AuthorizationStart {
    /// The address the member opens.
    pub url: String,
    pub state: String,
    pub verifier: String,
    pub redirect_uri: String,
    /// The RFC 8707 `resource` it asks for, as the server declared it.
    pub resource: String,
    /// The server names itself (`iss`) on every return
    /// ([`AuthorizationServer::authorization_response_iss_parameter_supported`]).
    pub iss_required: bool,
}

impl std::fmt::Debug for AuthorizationStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthorizationStart").field("url", &shown(&self.url)).field("redirect_uri", &self.redirect_uri).field("resource", &self.resource).finish_non_exhaustive()
    }
}

/// The authorization endpoint's address for one sign-in: the `code`
/// response type, the client, the redirect, PKCE `S256`, the `state`, the
/// RFC 8707 `resource`, the scopes (where any), then `extra_params` in the
/// order of their names, checked by the caller
/// ([`start_authorization_with_params`]).
#[allow(clippy::too_many_arguments)]
fn authorize_url(server: &AuthorizationServer, client_id: &str, redirect_uri: &str, scopes: &[String], resource: &str, state: &str, code_challenge: &str, extra_params: &BTreeMap<String, String>) -> String {
    let mut pairs = vec![
        ("response_type", "code".to_owned()),
        ("client_id", client_id.to_owned()),
        ("redirect_uri", redirect_uri.to_owned()),
        ("code_challenge", code_challenge.to_owned()),
        ("code_challenge_method", "S256".to_owned()),
        ("state", state.to_owned()),
        ("resource", resource.to_owned()),
    ];
    if !scopes.is_empty() {
        pairs.push(("scope", scopes.join(" ")));
    }
    pairs.extend(extra_params.iter().map(|(key, value)| (key.as_str(), value.clone())));
    let query = pairs.iter().map(|(key, value)| format!("{key}={}", form(value))).collect::<Vec<_>>().join("&");
    let joiner = if server.authorization_endpoint.contains('?') { '&' } else { '?' };
    format!("{}{joiner}{query}", server.authorization_endpoint)
}

/// Starts a sign-in with no `extra_params`
/// ([`start_authorization_with_params`]).
pub fn start_authorization(server: &AuthorizationServer, client_id: &str, redirect_uri: &str, scopes: &[String], resource: &str) -> Result<AuthorizationStart, String> {
    start_authorization_with_params(server, client_id, redirect_uri, scopes, resource, &BTreeMap::new())
}

/// Starts a sign-in: a fresh `state` and PKCE verifier, and the address
/// the member opens, with the manifest's `extra_params` last.
///
/// They were checked when the manifest was read, and are held to the same
/// rule again here ([`check_oauth_extra_params`]): one that is not plain, or
/// that names one reserved for the sign-in itself, stops it, never dropped
/// and never sent twice. So does one the server's own authorization address
/// already carries, which no manifest check can see: compared as the most
/// lenient server might read it (decoded, trimmed, whatever its case, `;`
/// between pairs as well as `&`). An address with a fragment is refused too:
/// everything added after its `#` would never reach the server.
pub fn start_authorization_with_params(server: &AuthorizationServer, client_id: &str, redirect_uri: &str, scopes: &[String], resource: &str, extra_params: &BTreeMap<String, String>) -> Result<AuthorizationStart, String> {
    check_remote_mcp_redirect_uri("redirect_uri", redirect_uri)?;
    if let Some(why) = check_oauth_extra_params("extra_params", extra_params, REMOTE_MCP_OAUTH_OWN_PARAMS).into_iter().next() {
        return Err(why);
    }
    if server.authorization_endpoint.contains('#') {
        return Err("the server's authorization address has a fragment".into());
    }
    let served = server.authorization_endpoint.split_once('?').map(|(_, query)| query).unwrap_or_default();
    let served: Vec<String> = served.split(['&', ';']).map(|pair| percent_decode(pair.split('=').next().unwrap_or_default()).trim().to_ascii_lowercase()).collect();
    if let Some(key) = extra_params.keys().find(|key| served.contains(key)) {
        return Err(format!("extra_params {key} is already in the server's own authorization address"));
    }
    canonical_resource(resource)?;
    let state = random(32)?;
    let verifier = random(32)?;
    let url = authorize_url(server, client_id, redirect_uri, scopes, resource, &state, &challenge(&verifier), extra_params);
    Ok(AuthorizationStart { url, state, verifier, redirect_uri: redirect_uri.to_owned(), resource: resource.to_owned(), iss_required: server.authorization_response_iss_parameter_supported })
}

/// The parts of an `http(s)` address that say where it goes, past its
/// scheme: its host (a bracketed IPv6 one keeps its brackets), its port where
/// it names one, and its path.
struct ReturnBase<'a> {
    host: &'a str,
    port: Option<u16>,
    path: &'a str,
}

impl<'a> ReturnBase<'a> {
    /// Reads what follows the scheme (`host[:port][/path]`). None for an
    /// empty host, a user (`@`), a backslash, or a port that is not a number
    /// from 1 to 65535 (so `javascript:…` and `http:host` are no host either).
    fn of(rest: &'a str) -> Option<ReturnBase<'a>> {
        let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if authority.contains(['@', '\\']) {
            return None;
        }
        let (host, port) = if authority.starts_with('[') {
            let (host, after) = authority.split_at(authority.find(']')? + 1);
            let port = if after.is_empty() { None } else { Some(after.strip_prefix(':')?) };
            (host, port)
        } else {
            match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            }
        };
        if host.is_empty() {
            return None;
        }
        let port = match port {
            Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => Some(port.parse::<u16>().ok().filter(|port| *port != 0)?),
            Some(_) => return None,
            None => None,
        };
        Some(ReturnBase { host, port, path })
    }

    fn is_loopback(&self) -> bool {
        ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| self.host.eq_ignore_ascii_case(host))
    }
}

/// Two paths alike, one trailing slash aside (never more: `//` is another
/// path).
fn same_return_path(a: &str, b: &str) -> bool {
    let bare = |path: &str| path.strip_suffix('/').unwrap_or(path).to_ascii_lowercase();
    bare(a) == bare(b)
}

/// Whether `base`, what a pasted return holds before its `?`, names the
/// redirect address `expected`. Left out, it may be: the scheme, a default
/// port, one trailing slash, the host, or all of it. Never taken: another
/// host, port, path or scheme, but for a loopback `http://` address a browser
/// moved to `https://`.
fn is_return_base(base: &str, expected: &str) -> bool {
    let Some((expected_scheme, expected_rest)) = expected.split_once("://") else { return false };
    let Some(want) = ReturnBase::of(expected_rest) else { return false };
    if base.is_empty() || base == "/" {
        return true;
    }
    if base.starts_with('/') && !base.starts_with("//") {
        return same_return_path(base, want.path);
    }
    let (scheme, rest) = base.split_once("://").unwrap_or_else(|| (expected_scheme, base.strip_prefix("//").unwrap_or(base)));
    let Some(got) = ReturnBase::of(rest) else { return false };
    let (scheme, expected_scheme) = (scheme.to_ascii_lowercase(), expected_scheme.to_ascii_lowercase());
    let ports_agree = if scheme == expected_scheme {
        let default = if scheme == "https" { 443 } else { 80 };
        got.port.unwrap_or(default) == want.port.unwrap_or(default)
    } else if scheme == "https" && expected_scheme == "http" && want.is_loopback() {
        got.port == want.port || (matches!(want.port, None | Some(80)) && matches!(got.port, None | Some(443)))
    } else {
        return false;
    };
    ports_agree && got.host.eq_ignore_ascii_case(want.host) && same_return_path(got.path, want.path)
}

/// A paste with no `?`, read as a query alone, its fragment dropped. None for
/// an address: what comes before the first `=` must be a parameter's name.
/// The values may hold a `/` or a `:` as they are (Google's `code=4/0…`, an
/// `iss`).
fn bare_query(pasted: &str) -> Option<&str> {
    let query = pasted.split('#').next().unwrap_or_default();
    let (first, _) = query.split_once('=')?;
    let named = ["code=", "error=", "state="].iter().any(|key| query.contains(key));
    (named && !first.contains(['/', ':', '\\', '@'])).then_some(query)
}

/// A pasted sign-in return as the address the sign-in was sent back to:
/// `expected_redirect_uri` and the paste's own query, untouched. The one
/// reader of a pasted return, for every integration's sign-in.
///
/// It takes what an address bar or a chat gives for that address
/// ([`is_return_base`]), wrapped in `<…>`, `"…"` or `'…'` or not, and the
/// query alone. It says only that the address is the right one: its `state`,
/// `iss` and code are the caller's to check. Refused with `wrong_base_err`
/// for another address, `missing_code_err` for one with no query or broken by
/// whitespace.
pub(crate) fn canonicalize_pasted_return(returned: &str, expected_redirect_uri: &str, wrong_base_err: &str, missing_code_err: &str) -> Result<String, String> {
    let mut pasted = returned.trim();
    while let Some(inner) = [('<', '>'), ('"', '"'), ('\'', '\'')].iter().find_map(|(open, close)| pasted.strip_prefix(*open)?.strip_suffix(*close)) {
        pasted = inner.trim();
    }
    if pasted.is_empty() || pasted.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(missing_code_err.into());
    }
    let (base, query) = match pasted.split_once('?') {
        Some((base, query)) => (base, query.split('#').next().unwrap_or_default()),
        None => ("", bare_query(pasted).ok_or(missing_code_err)?),
    };
    let expected = expected_redirect_uri.split(['?', '#']).next().unwrap_or_default();
    if !is_return_base(base, expected) {
        return Err(wrong_base_err.into());
    }
    Ok(format!("{expected}?{query}"))
}

/// The code a returned address carries, checked: the sign-in's own
/// redirect address, its `state`, no `error`, and the issuer it names (RFC
/// 9207 `iss`), the server's. One that names none is refused where the server
/// says it always does ([`AuthorizationStart::iss_required`]): a return from
/// another authorization server, passed off as this one's, would leave it
/// out. Read before the `error`, which is another server's to say too.
pub fn code_from_redirect(returned: &str, start: &AuthorizationStart, issuer: &str) -> Result<String, String> {
    let returned = canonicalize_pasted_return(returned, &start.redirect_uri, "that address is not this sign-in's redirect address", "that address carries no sign-in code")?;
    let query = returned.split_once('?').map(|(_, query)| query).unwrap_or_default();
    let mut params = BTreeMap::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if params.insert(percent_decode(key), percent_decode(value)).is_some() {
            return Err("that address names a parameter twice".into());
        }
    }
    if !params.get("state").is_some_and(|state| crate::remote_mcp_oauth::same(state.as_bytes(), start.state.as_bytes())) {
        return Err("that address is not from this sign-in (its state differs)".into());
    }
    match params.get("iss") {
        Some(iss) if !same_issuer(iss, issuer) => return Err("that address is from another authorization server (its iss differs)".into()),
        None if start.iss_required => return Err("that address does not name the authorization server it is from (it has no iss, which this server always gives)".into()),
        _ => {}
    }
    if let Some(error) = params.get("error") {
        let code: String = error.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(64).collect();
        return Err(format!("the authorization server refused the sign-in: {code}"));
    }
    params.remove("code").filter(|code| !code.is_empty()).ok_or_else(|| "that address carries no sign-in code".into())
}

// --------------------------------------------------------------- tokens

/// A client at a token endpoint. Its `Debug` never shows the secret.
#[derive(Clone, PartialEq, Eq)]
pub struct TokenClient {
    pub token_endpoint: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub method: TokenEndpointAuthMethod,
    /// The authorization server's `issuer` (RFC 8414), as discovered: a
    /// `token_audiences` entry counts only on its origin, or (below) on a
    /// subdomain of its host.
    pub issuer: String,
    /// The manifest's `token_audiences` ([`verify_token_audience`]).
    pub token_audiences: Vec<String>,
    /// Whether one also counts on a subdomain of the issuer's host
    /// ([`issuer_audiences`]): a built-in's alone.
    pub allow_issuer_subdomain_audiences: bool,
    /// Whether one may be a name that is no address ([`named_audiences`]):
    /// a built-in's alone.
    pub allow_named_audiences: bool,
    /// Whether one may be the root of the MCP server's own origin
    /// ([`resource_origin_audiences`]): a built-in's alone.
    pub allow_resource_origin_audiences: bool,
    /// Whether one may stand for any UUID ([`uuid_audience_prefixes`]): a
    /// built-in's alone.
    pub allow_uuid_audiences: bool,
    /// The manifest's `sibling_audiences` ([`sibling_audiences`]): a
    /// built-in's alone. Empty as made here; a sign-in and a refresh set it.
    pub sibling_audiences: Vec<SiblingAudience>,
}

impl TokenClient {
    /// A client at `server`'s token endpoint: its `token_endpoint` and its
    /// `issuer` are both taken from the one discovered document, so a
    /// token's audience is never checked against another server's issuer.
    #[allow(clippy::too_many_arguments)]
    pub fn from_authorization_server(server: &AuthorizationServer, client_id: impl Into<String>, client_secret: Option<String>, method: TokenEndpointAuthMethod, token_audiences: Vec<String>, allow_issuer_subdomain_audiences: bool, allow_named_audiences: bool, allow_resource_origin_audiences: bool, allow_uuid_audiences: bool) -> TokenClient {
        TokenClient { token_endpoint: server.token_endpoint.clone(), client_id: client_id.into(), client_secret, method, issuer: server.issuer.clone(), token_audiences, allow_issuer_subdomain_audiences, allow_named_audiences, allow_resource_origin_audiences, allow_uuid_audiences, sibling_audiences: Vec::new() }
    }

    /// The token client a [`ClientPlan`] makes at `server`: the member's
    /// own client as planned (its negotiated method, and a secret only
    /// where that method sends one), or a Client ID Metadata Document's
    /// public client (`none`, its address the id). A dynamic registration
    /// has no client yet: register it first ([`register_client`]) and make
    /// one from what it gave ([`TokenClient::from_authorization_server`]).
    pub fn from_plan(server: &AuthorizationServer, plan: &ClientPlan, token_audiences: Vec<String>, allow_issuer_subdomain_audiences: bool, allow_named_audiences: bool, allow_resource_origin_audiences: bool, allow_uuid_audiences: bool) -> Result<TokenClient, String> {
        match plan {
            ClientPlan::Byo { client_id, client_secret, method } => {
                let client_secret = if method.uses_secret() { client_secret.clone() } else { None };
                Ok(TokenClient::from_authorization_server(server, client_id.clone(), client_secret, *method, token_audiences, allow_issuer_subdomain_audiences, allow_named_audiences, allow_resource_origin_audiences, allow_uuid_audiences))
            }
            ClientPlan::Cimd { client_id } => Ok(TokenClient::from_authorization_server(server, client_id.clone(), None, TokenEndpointAuthMethod::None, token_audiences, allow_issuer_subdomain_audiences, allow_named_audiences, allow_resource_origin_audiences, allow_uuid_audiences)),
            ClientPlan::Dcr { .. } => Err("dynamic client registration has no client yet: register one first (register_client), then make its token client from what it gave".into()),
        }
    }
}

impl std::fmt::Debug for TokenClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenClient")
            .field("token_endpoint", &shown(&self.token_endpoint))
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "<sealed>"))
            .field("method", &self.method)
            .field("issuer", &shown(&self.issuer))
            .field("token_audiences", &self.token_audiences)
            .field("allow_issuer_subdomain_audiences", &self.allow_issuer_subdomain_audiences)
            .field("allow_named_audiences", &self.allow_named_audiences)
            .field("allow_resource_origin_audiences", &self.allow_resource_origin_audiences)
            .field("allow_uuid_audiences", &self.allow_uuid_audiences)
            .field("sibling_audiences", &self.sibling_audiences)
            .finish()
    }
}

/// What a token endpoint gave. Its `Debug` never shows a token.
#[derive(Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<i64>,
    /// What was granted: the answer's `scope` and the JWT access token's
    /// `scope` and `scp` claims together ([`GrantedScope::of`]).
    pub scope: GrantedScope,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens").field("refresh_token", &self.refresh_token.is_some()).field("expires_in", &self.expires_in).field("scope", &self.scope).finish_non_exhaustive()
    }
}

/// A token request: `fields`, the RFC 8707 `resource` as given, and the client as
/// its method says ([`client_request`]).
pub fn token_request(client: &TokenClient, mut fields: Vec<(&'static str, String)>, resource: &str) -> Result<HttpRequest, String> {
    check_runtime_public_https("token_endpoint", &client.token_endpoint)?;
    canonical_resource(resource)?;
    fields.push(("resource", resource.to_owned()));
    client_request(client, &client.token_endpoint, fields)
}

/// `fields` posted as a form to `url`, one of the authorization server's own
/// endpoints, with the client as its method says (`none`: its id in the form;
/// `client_secret_post`: id and secret in the form; `client_secret_basic`:
/// both, form-encoded, in HTTP Basic, and neither in the form).
fn client_request(client: &TokenClient, url: &str, mut fields: Vec<(&'static str, String)>) -> Result<HttpRequest, String> {
    let mut headers = vec![("content-type".to_owned(), "application/x-www-form-urlencoded".to_owned()), ("accept".to_owned(), "application/json".to_owned())];
    let secret = || client.client_secret.clone().filter(|secret| !secret.is_empty()).ok_or_else(|| format!("token_endpoint_auth_method {} sends a client secret, and none is set", client.method.as_str()));
    match client.method {
        TokenEndpointAuthMethod::None => fields.push(("client_id", client.client_id.clone())),
        TokenEndpointAuthMethod::ClientSecretPost => {
            fields.push(("client_id", client.client_id.clone()));
            fields.push(("client_secret", secret()?));
        }
        TokenEndpointAuthMethod::ClientSecretBasic => {
            let pair = format!("{}:{}", form(&client.client_id), form(&secret()?));
            headers.push(("authorization".to_owned(), format!("Basic {}", base64_standard(pair.as_bytes()))));
        }
    }
    let body = fields.iter().map(|(key, value)| format!("{key}={}", form(value))).collect::<Vec<_>>().join("&");
    Ok(HttpRequest { method: "POST", url: url.to_owned(), headers, body: body.into_bytes() })
}

/// Why a token endpoint's answer gave no token to use. Its `Debug` never
/// shows a token.
#[derive(Clone, PartialEq, Eq)]
pub struct TokenRefused {
    pub why: String,
    /// The refresh token that came with an access token refused here (one for
    /// another audience). A server that rotates has already spent the one
    /// before it, so a renewal keeps this one all the same, and never the
    /// access token.
    pub refresh_token: Option<String>,
    /// How long a `429` or `503` said to wait (`Retry-After`, in seconds).
    pub retry_after: Option<Duration>,
}

impl std::fmt::Debug for TokenRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenRefused").field("why", &self.why).field("refresh_token", &self.refresh_token.is_some()).field("retry_after", &self.retry_after).finish()
    }
}

impl From<String> for TokenRefused {
    fn from(why: String) -> Self {
        Self { why, refresh_token: None, retry_after: None }
    }
}

async fn post_token<T: Transport>(transport: &T, client: &TokenClient, fields: Vec<(&'static str, String)>, resource: &str, what: &str) -> Result<Tokens, TokenRefused> {
    let at = shown(&client.token_endpoint);
    let response = send(transport, token_request(client, fields, resource)?).await?;
    if !(200..300).contains(&response.status) {
        let why = match oauth_error_of(&response.body) {
            Some((code, why)) => format!("{at} refused the {what}: {code}{why}"),
            None => failure::answered(&at, response.status),
        };
        let asked = response.headers_named("retry-after").next().and_then(|secs| secs.trim().parse().ok()).map(Duration::from_secs);
        return Err(TokenRefused { why, refresh_token: None, retry_after: asked.filter(|_| matches!(response.status, 429 | 503)) });
    }
    let value: Value = serde_json::from_slice(&response.body).map_err(|_| format!("{at} answered with no JSON"))?;
    // Slack's Web API (`oauth.v2.user.access`) answers a refusal with HTTP
    // 200 and `{"ok": false, "error": "invalid_code"}`: a refusal all the same.
    if value.get("ok").and_then(Value::as_bool) == Some(false) {
        return Err(match oauth_error_of(&response.body) {
            Some((code, why)) => format!("{at} refused the {what}: {code}{why}"),
            None => format!("{at} refused the {what}"),
        }
        .into());
    }
    let access_token = value.get("access_token").and_then(Value::as_str).filter(|token| !token.is_empty()).ok_or_else(|| format!("{at} answered with no access token"))?;
    if let Some(kind) = value.get("token_type").and_then(Value::as_str) {
        if !kind.eq_ignore_ascii_case("bearer") {
            return Err(format!("{at} gave a token that is not a bearer token").into());
        }
    }
    let tokens = Tokens {
        access_token: access_token.to_owned(),
        refresh_token: value.get("refresh_token").and_then(Value::as_str).filter(|token| !token.is_empty()).map(str::to_owned),
        expires_in: value.get("expires_in").and_then(Value::as_i64),
        scope: GrantedScope::of(value.get("scope"), access_token),
    };
    match verify_audience(access_token, resource, client) {
        Ok(()) => Ok(tokens),
        Err(why) => Err(TokenRefused { why, refresh_token: tokens.refresh_token, retry_after: None }),
    }
}

/// Trades a code for tokens, with its verifier, its redirect address and
/// the `resource`.
pub async fn exchange_code<T: Transport>(transport: &T, client: &TokenClient, code: &str, verifier: &str, redirect_uri: &str, resource: &str) -> Result<Tokens, String> {
    let fields = vec![("grant_type", "authorization_code".to_owned()), ("code", code.to_owned()), ("redirect_uri", redirect_uri.to_owned()), ("code_verifier", verifier.to_owned())];
    post_token(transport, client, fields, resource, "code").await.map_err(|refused| refused.why)
}

/// Renews a sign-in, with the same `resource`, for the scopes it was granted
/// (RFC 6749 6: what a refresh that names none is given). `narrowed` asks for
/// fewer, and is otherwise empty: never the scopes the sign-in asked for,
/// since a member may have granted only some of them, and a refresh naming one
/// that was not granted is refused.
///
/// The token it gives is for this server ([`verify_audience`]); one for
/// another is refused, with the refresh token that came with it
/// ([`TokenRefused::refresh_token`]) for the caller to keep.
///
/// A refresh can grant more than the sign-in did (a server that adds
/// scopes up per user and app, as Xero does), and its [`Tokens::scope`] is
/// what the new access token holds. The hub's wiring **must** make the
/// profile's [`ToolPolicy`] again from the renewed sign-in
/// ([`RemoteMcpTokens::renewed`]) on every refresh, never keep the one the
/// sign-in made: a Read-only grant verified by scopes holds only while what
/// was last said of it does.
pub async fn refresh_tokens<T: Transport>(transport: &T, client: &TokenClient, refresh_token: &str, resource: &str, narrowed: &[String]) -> Result<Tokens, TokenRefused> {
    let mut fields = vec![("grant_type", "refresh_token".to_owned()), ("refresh_token", refresh_token.to_owned())];
    if !narrowed.is_empty() {
        fields.push(("scope", narrowed.join(" ")));
    }
    post_token(transport, client, fields, resource, "refresh token").await
}

/// How one try to revoke a token ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Revoked {
    Done,
    /// The server is away or busy: worth another try.
    Again(String),
    /// The server read the request and refused it (`4xx`).
    Declined(String),
    /// Never sent, or answered with something else (a redirect).
    Refused(String),
}

impl Revoked {
    /// What an answer of `status` says: `what` answered it.
    pub(crate) fn of(status: u16, what: &str) -> Revoked {
        match status {
            200..=299 => Revoked::Done,
            429 | 500..=599 => Revoked::Again(format!("{what} answered {status}")),
            400..=499 => Revoked::Declined(format!("{what} answered {status}")),
            _ => Revoked::Refused(format!("{what} answered {status}")),
        }
    }
}

/// Whether `url` is on a host of Google's sign-in, whose revocation Pill
/// never calls. Google's ends every token of every client in the member's
/// Google Cloud project, not the one it is sent: one profile let go would
/// sign out the others on that account, and the member's own apps there.
fn revokes_whole_project(url: &str) -> bool {
    parse_https(url).is_ok_and(|url| matches!(url.host.as_str(), "oauth2.googleapis.com" | "accounts.google.com"))
}

/// The `token_type_hint`s (RFC 7009 2.1).
const REFRESH_HINT: &str = "refresh_token";
const ACCESS_HINT: &str = "access_token";
/// Why a sign-in is left as it is at its server.
pub(crate) const SHARED_GRANT: &str = "another sign-in kept here is by the same client at the same server, or that could not be told: revoking this one could end it";

/// The request that revokes `token` (RFC 7009 2.1), `hint` its
/// `token_type_hint`, where the sign-in is revoked
/// ([`RemoteMcpTokens::revocation_endpoint`]), as the client that signed in.
fn revocation_request(tokens: &RemoteMcpTokens, hint: &str, token: &str) -> Result<HttpRequest, String> {
    let url = tokens.revocation_endpoint.as_deref().ok_or("the sign-in server names nowhere to revoke it")?;
    // Its own words may repeat the address whole, its query with it.
    check_runtime_public_https("revocation_endpoint", url).map_err(|_| format!("{} is not a public https:// address: never called", shown(url)))?;
    if revokes_whole_project(url) {
        return Err(format!("{} ends more than this sign-in: never called", shown(url)));
    }
    client_request(&tokens.client(), url, vec![("token", token.to_owned()), ("token_type_hint", hint.to_owned())])
}

/// One try to revoke one token. A redirect is a refusal, never followed; what
/// the server says beside its status is never read or said.
async fn revoke_token<T: Transport>(transport: &T, tokens: &RemoteMcpTokens, hint: &str, token: &str) -> Revoked {
    let request = match revocation_request(tokens, hint, token) {
        Ok(request) => request,
        Err(why) => return Revoked::Refused(why),
    };
    let what = format!("{} ({hint})", shown(&request.url));
    match transport.send(request).await {
        Ok(response) => Revoked::of(response.status, &what),
        Err(_) => Revoked::Again(format!("{what} was not reached")),
    }
}

/// Revokes a hosted MCP server's sign-in (RFC 7009): its refresh token, then
/// its access token as well, which not every server ends with the refresh
/// token it came with. Each on its own: one refused never keeps the other
/// from being revoked, and only one the server was away or busy for is sent
/// again, once `tries` says how long to wait first. No try is made, the first
/// or a later one, unless `alone` says no other sign-in kept is by its client
/// at its server: a server may end every sign-in of one client and account
/// with any of its tokens (Xero's does).
///
/// Why not, where any was not revoked: never a token or a secret. An access
/// token its server declines once the refresh token is revoked is no failure:
/// a server need not take one (RFC 7009 2.2.1's `unsupported_token_type`).
pub(crate) async fn revoke_sign_in<T: Transport>(transport: &T, tokens: &RemoteMcpTokens, tries: &[Duration], alone: impl Fn() -> bool) -> Result<(), String> {
    let mut refresh_ended = false;
    let mut access_declined = None;
    let mut left = tokens.revocable();
    let mut refused = Vec::new();
    let mut away = Vec::new();
    for wait in tries {
        tokio::time::sleep(*wait).await;
        if !alone() {
            away.push(SHARED_GRANT.to_owned());
            break;
        }
        away.clear();
        let mut again = Vec::new();
        for (hint, token) in left {
            match revoke_token(transport, tokens, hint, token).await {
                Revoked::Done => refresh_ended |= hint == REFRESH_HINT,
                Revoked::Declined(why) if hint == ACCESS_HINT => access_declined = Some(why),
                Revoked::Declined(why) | Revoked::Refused(why) => refused.push(why),
                Revoked::Again(why) => {
                    away.push(why);
                    again.push((hint, token));
                }
            }
        }
        left = again;
        if left.is_empty() {
            break;
        }
    }
    refused.extend(access_declined.filter(|_| !refresh_ended));
    refused.append(&mut away);
    if refused.is_empty() {
        Ok(())
    } else {
        Err(refused.join("; "))
    }
}

/// An access token's audience, where it says one: a JWT (three parts, a
/// JSON object of claims) with an `aud` (a string, or a list of strings)
/// must name `expected_resource` ([`canonical_resource`]) or one of
/// [`issuer_audiences`]: a manifest's `token_audiences` entry on the
/// `issuer`'s own origin (or, with `allow_issuer_subdomains`, on a
/// subdomain of its host), exactly. An opaque token, or a JWT that names no
/// audience (no `aud`, or one that is `null`, `""` or `[]`), is the server's
/// to check.
///
/// With `allow_named_audiences`, an `aud` may also be one of
/// [`named_audiences`], byte for byte. A name says nothing of whose it is,
/// so it counts only in a token whose `iss` is `issuer` itself
/// ([`canonical_issuer`]): one with no `iss`, or another's, is refused.
///
/// With `allow_resource_origin`, an `aud` may also be one of
/// [`resource_origin_audiences`]: a `token_audiences` entry that is the root
/// of `expected_resource`'s own origin. The issuer need not hold that host,
/// so it too counts only in a token whose `iss` is `issuer` itself. The root
/// is never taken unlisted.
///
/// With `allow_uuid_audiences`, an `aud` may also be one of
/// [`uuid_audience_prefixes`] and then a UUID in lower case, nothing after
/// it. Which UUID is the server's to check: it names the member's own site,
/// which the hub never knew. So it too counts only in a token of the
/// issuer's own, whose `iss` is `issuer` or, for these alone, the root of
/// its origin ([`same_issuer_or_origin_root`]). One refused for its `iss`
/// says which it named, so that is told apart from an unlisted `aud`.
///
/// No sibling host's audience counts here: [`verify_audience`] adds those.
#[allow(clippy::too_many_arguments)]
pub fn verify_token_audience(access_token: &str, expected_resource: &str, issuer: &str, token_audiences: &[String], allow_issuer_subdomains: bool, allow_named_audiences: bool, allow_resource_origin: bool, allow_uuid_audiences: bool) -> Result<(), String> {
    verify_audience_or(access_token, expected_resource, issuer, token_audiences, allow_issuer_subdomains, allow_named_audiences, allow_resource_origin, allow_uuid_audiences, |_| Vec::new())
}

/// An access token's audience as `client` takes it: what
/// [`verify_token_audience`] takes, or one of `client`'s
/// [`sibling_audiences`] for `expected_resource`. The check a sign-in and
/// every refresh hold a token to.
pub fn verify_audience(access_token: &str, expected_resource: &str, client: &TokenClient) -> Result<(), String> {
    verify_audience_or(
        access_token,
        expected_resource,
        &client.issuer,
        &client.token_audiences,
        client.allow_issuer_subdomain_audiences,
        client.allow_named_audiences,
        client.allow_resource_origin_audiences,
        client.allow_uuid_audiences,
        |iss| sibling_audiences(expected_resource, &client.issuer, iss, &client.token_endpoint, &client.sibling_audiences),
    )
}

/// [`verify_token_audience`], and the canonical addresses `siblings` gives
/// for the token's `iss`.
#[allow(clippy::too_many_arguments)]
fn verify_audience_or(access_token: &str, expected_resource: &str, issuer: &str, token_audiences: &[String], allow_issuer_subdomains: bool, allow_named_audiences: bool, allow_resource_origin: bool, allow_uuid_audiences: bool, siblings: impl FnOnce(Option<&str>) -> Vec<String>) -> Result<(), String> {
    let Some(claims) = jwt_claims(access_token) else { return Ok(()) };
    let named_none = |audience: &&Value| match audience {
        Value::Null => true,
        Value::String(aud) => aud.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    };
    let Some(audience) = claims.get("aud").filter(|audience| !named_none(audience)) else { return Ok(()) };
    let expected = canonical_resource(expected_resource)?;
    let mut accepted = issuer_audiences(issuer, token_audiences, allow_issuer_subdomains);
    accepted.push(expected.clone());
    let iss = claims.get("iss").and_then(Value::as_str);
    accepted.extend(siblings(iss));
    // Never a pinned issuer: a pin is its own pair's alone.
    let issued_here = iss.is_some_and(|iss| same_issuer(iss, issuer));
    let named = if issued_here { named_audiences(token_audiences, allow_named_audiences) } else { Vec::new() };
    if issued_here {
        accepted.extend(resource_origin_audiences(expected_resource, token_audiences, allow_resource_origin));
    }
    let uuid_prefixes = uuid_audience_prefixes(token_audiences, allow_uuid_audiences);
    let names_uuid = |aud: &str| uuid_prefixes.iter().any(|prefix| aud.strip_prefix(prefix).is_some_and(is_lowercase_uuid));
    let uuid_issued_here = iss.is_some_and(|iss| same_issuer_or_origin_root(iss, issuer));
    let names = |value: &Value| value.as_str().is_some_and(|aud| named.contains(&aud) || (uuid_issued_here && names_uuid(aud)) || canonical_resource(aud).is_ok_and(|aud| accepted.contains(&aud)));
    let ok = match audience {
        Value::String(_) => names(audience),
        Value::Array(items) => items.iter().all(Value::is_string) && items.iter().any(names),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        // Ends `: refused`, whatever it names: a renewal's failure is told
        // apart by these words (`mcp_proxy`'s `Renewal::of_refresh`).
        let one = std::slice::from_ref(audience);
        let lists_uuid = audience.as_array().map_or(one, Vec::as_slice).iter().filter_map(Value::as_str).any(names_uuid);
        let issued_by = if lists_uuid && !uuid_issued_here { format!(", and {}", issuer_for_error(claims.get("iss"))) } else { String::new() };
        let named = named_for_error(audience).map(|named| format!(" (it names {named}{issued_by})")).unwrap_or_default();
        Err(format!("the access token is for another audience than {expected}{named}: refused"))
    }
}

/// How many characters of a refused `aud` or `iss` an error repeats, and how
/// many of a list's entries.
const AUDIENCE_SHOWN: usize = 128;
const AUDIENCES_SHOWN: usize = 3;
/// What an `aud`, an entry of one, or an `iss` that is no string is said as.
const NOT_TEXT: &str = "a value that is not text";

/// A claim's text as an error may repeat it: in backticks, an address without
/// its user, query and fragment ([`shown`]), printable ASCII alone (anything
/// else, and a backtick, as `?`), cut at [`AUDIENCE_SHOWN`].
fn claim_for_error(text: &str) -> String {
    let text = shown(text);
    let mut said: String = text.chars().take(AUDIENCE_SHOWN).map(|c| if (c.is_ascii_graphic() && c != '`') || c == ' ' { c } else { '?' }).collect();
    if text.chars().nth(AUDIENCE_SHOWN).is_some() {
        said.push_str("...");
    }
    format!("`{said}`")
}

/// A refused token's `iss` as its error may repeat it ([`claim_for_error`]):
/// never the value of one that is no string.
fn issuer_for_error(iss: Option<&Value>) -> String {
    match iss {
        None | Some(Value::Null) => "no issuer".to_owned(),
        Some(Value::String(iss)) => format!("its issuer as {}", claim_for_error(iss)),
        Some(_) => format!("its issuer as {NOT_TEXT}"),
    }
}

/// A refused token's `aud` as its error may repeat it: each string as
/// [`claim_for_error`] says it, the first [`AUDIENCES_SHOWN`] of a list. An
/// entry that is no string refuses the whole list, whatever else it names, so
/// it is said too, never its value.
fn named_for_error(audience: &Value) -> Option<String> {
    let entries = match audience {
        Value::Array(items) => items.as_slice(),
        one => std::slice::from_ref(one),
    };
    let mut strings = entries.iter().filter_map(Value::as_str);
    let said: Vec<String> = strings.by_ref().take(AUDIENCES_SHOWN).map(claim_for_error).collect();
    let more = if strings.next().is_some() { " and more" } else { "" };
    let named = format!("{}{more}", said.join(", "));
    match (named.is_empty(), entries.iter().all(Value::is_string)) {
        (true, true) => None,
        (false, true) => Some(named),
        (true, false) => Some(NOT_TEXT.to_owned()),
        (false, false) => Some(format!("{named}, and {NOT_TEXT}")),
    }
}

/// The `token_audiences` a token may name for `issuer`, each canonical
/// ([`canonical_resource`]): only an entry written out whole
/// ([`check_token_audience`]: never a wildcard) on the issuer's own origin
/// (scheme, host and port), or, with `allow_issuer_subdomains`, on a
/// subdomain of the issuer's host ([`on_issuer_subdomain`]). Any other is
/// dropped, so an `aud` naming it is refused. An issuer that does not read
/// as one takes none.
///
/// Zoom's issuer is `https://zoom.us`, and its access tokens name
/// `https://oauth.zoom.us`. Whoever holds a host names its subdomains, so
/// one is still the issuer's own; only an integration Pill ships, whose
/// list was read at audit, is let name one.
pub fn issuer_audiences(issuer: &str, token_audiences: &[String], allow_issuer_subdomains: bool) -> Vec<String> {
    let Ok(issuer) = canonical_issuer(issuer) else { return Vec::new() };
    token_audiences
        .iter()
        .filter(|audience| check_token_audience("token_audiences", audience).is_ok())
        .filter_map(|audience| canonical_resource(audience).ok())
        .filter(|audience| same_origin(audience, &issuer) || (allow_issuer_subdomains && on_issuer_subdomain(audience, &issuer)))
        .collect()
}

/// The `token_audiences` that are names rather than addresses
/// ([`is_named_token_audience`]), as written: none without
/// `allow_named_audiences`, which only an integration Pill ships has. Each
/// counts only in a token of the issuer's own ([`verify_token_audience`]).
pub fn named_audiences(token_audiences: &[String], allow_named_audiences: bool) -> Vec<&str> {
    token_audiences.iter().map(String::as_str).filter(|audience| allow_named_audiences && is_named_token_audience(audience)).collect()
}

/// What comes before the UUID in each of the `token_audiences` that stands
/// for any one ([`uuid_token_audience_prefix`]): none without
/// `allow_uuid_audiences`, which only an integration Pill ships has. Each
/// counts only in a token of the issuer's own ([`verify_token_audience`]).
///
/// Atlassian's access tokens name each site the member shared,
/// `ari:cloud:jira::site/<its cloudId>`, and never the MCP server.
pub fn uuid_audience_prefixes(token_audiences: &[String], allow_uuid_audiences: bool) -> Vec<&str> {
    token_audiences.iter().filter(|_| allow_uuid_audiences).filter_map(|audience| uuid_token_audience_prefix(audience)).collect()
}

/// Whether `value` is one UUID as RFC 9562 writes it, in lower case, and
/// nothing else: 8, 4, 4, 4 and 12 hex digits with a hyphen between.
fn is_lowercase_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(at, b)| match at {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}

/// The `token_audiences` that are the root of `expected_resource`'s own
/// origin, each canonical ([`canonical_resource`]): the same scheme, host and
/// port, and no path but `/`. None without `allow_resource_origin`, which
/// only an integration Pill ships has: on a host many tenants share, a token
/// for the root may not be one for `/tenant/mcp`. Any other entry (a sibling
/// path, another host or port, one not written out whole) is dropped. Each
/// counts only in a token of the issuer's own ([`verify_token_audience`]).
///
/// Attio's server is `https://mcp.attio.com/mcp` and its issuer
/// `https://app.attio.com`, and its access tokens name
/// `https://mcp.attio.com`.
pub fn resource_origin_audiences(expected_resource: &str, token_audiences: &[String], allow_resource_origin: bool) -> Vec<String> {
    let Ok(expected) = canonical_resource(expected_resource) else { return Vec::new() };
    token_audiences
        .iter()
        .filter(|audience| allow_resource_origin && check_token_audience("token_audiences", audience).is_ok())
        .filter_map(|audience| canonical_resource(audience).ok())
        .filter(|audience| same_origin(audience, &expected) && parse_https(audience).is_ok_and(|audience| audience.path == "/"))
        .collect()
}

/// The `pairs`' audiences a token may name at `expected_resource`, each
/// canonical ([`canonical_resource`]): only an integration Pill ships has
/// any. A pair counts only where
///
/// - its `resource` is `expected_resource` itself ([`same_resource`]), so
///   one region's never counts at another's server;
/// - the token's `iss` is the discovered `issuer` ([`same_issuer`]) or the
///   pair's pinned one ([`is_pinned_issuer`]): a token with no `iss`, or
///   another's, takes none;
/// - its `audience` is written out whole ([`check_token_audience`]), on a
///   sibling host of both the server and the discovered issuer
///   ([`on_sibling_host`]).
///
/// Drata's servers are one a region (`https://mcp.drata.com`,
/// `https://mcp-euc1.drata.com`), and their access tokens name another host
/// of the region's (`https://mcp-us.drata.com`, `https://mcp-eu.drata.com`).
pub fn sibling_audiences(expected_resource: &str, issuer: &str, iss: Option<&str>, token_endpoint: &str, pairs: &[SiblingAudience]) -> Vec<String> {
    let Some(iss) = iss else { return Vec::new() };
    pairs
        .iter()
        .filter(|pair| same_resource(&pair.resource, expected_resource))
        .filter(|pair| same_issuer(iss, issuer) || pair.issuer.as_deref().is_some_and(|pinned| is_pinned_issuer(iss, pinned, token_endpoint)))
        .filter(|pair| check_token_audience("sibling_audiences", &pair.audience).is_ok())
        .filter(|pair| on_sibling_host(&pair.audience, expected_resource) && on_sibling_host(&pair.audience, issuer))
        .filter_map(|pair| canonical_resource(&pair.audience).ok())
        .collect()
}

/// Whether a token's `iss` is the issuer a pair pins: byte for byte, written
/// out whole ([`check_token_audience`]), and on the very origin of the
/// discovered `token_endpoint`, the one server the token came from.
fn is_pinned_issuer(iss: &str, pinned: &str, token_endpoint: &str) -> bool {
    iss == pinned && check_token_audience("sibling_audiences", pinned).is_ok() && same_origin(pinned, token_endpoint)
}

/// Whether `audience`'s host is beside `other`'s: another host under one
/// registrable domain (`mcp-us.drata.com`, `mcp.drata.com`: `drata.com`), by
/// the Public Suffix List, both `https://` on the same port. Each host is
/// normalized first ([`pill_vault_sync::domain::ascii_host`]) and is a DNS
/// name ([`is_dns_name`]), never an IP address, which has no registrable
/// domain. Never the same host, nor two customers of a shared suffix
/// (`a.github.io`, `b.github.io`), nor a suffix the list does not know.
fn on_sibling_host(audience: &str, other: &str) -> bool {
    let (Ok(audience), Ok(other)) = (parse_https(audience), parse_https(other)) else { return false };
    if audience.user || other.user || audience.port.unwrap_or(443) != other.port.unwrap_or(443) {
        return false;
    }
    let host = |host: &str| pill_vault_sync::domain::ascii_host(host).filter(|host| is_dns_name(host));
    let (Some(audience), Some(other)) = (host(&audience.host), host(&other.host)) else { return false };
    audience != other && matches!((extract_etld_plus_one(&audience), extract_etld_plus_one(&other)), (Some(a), Some(b)) if a == b)
}

/// Whether `host` is a DNS name of two labels or more, its last with a
/// letter in it: never an IP address, nor one with a dot at its end.
fn is_dns_name(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let label = |label: &&str| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-') && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    labels.len() >= 2 && labels.iter().all(label) && labels.last().is_some_and(|top| top.bytes().any(|b| b.is_ascii_alphabetic()))
}

/// Whether `audience`'s host is a subdomain of `issuer`'s: both `https://`
/// on the same port, both DNS names of two labels or more (never an IP
/// address), and the issuer's whole host after a dot at the end of the
/// audience's. Never its parent, a sibling, or a name that only ends alike
/// (`notzoom.us`).
fn on_issuer_subdomain(audience: &str, issuer: &str) -> bool {
    let (Ok(audience), Ok(issuer)) = (parse_https(audience), parse_https(issuer)) else { return false };
    !audience.user
        && !issuer.user
        && audience.port.unwrap_or(443) == issuer.port.unwrap_or(443)
        && is_dns_name(&audience.host)
        && is_dns_name(&issuer.host)
        && audience.host.strip_suffix(issuer.host.as_str()).is_some_and(|below| below.ends_with('.'))
}

/// Whether a sign-in was granted no more than `requested`: the answer's
/// `scope`, else (RFC 6749 5.1) what was asked for. Linear in both lists.
pub fn granted_within(granted: Option<&str>, requested: &[String]) -> bool {
    match granted {
        None => true,
        Some(granted) => {
            let requested: HashSet<&str> = requested.iter().map(String::as_str).collect();
            granted.split_whitespace().all(|scope| requested.contains(scope))
        }
    }
}

/// What a sign-in was granted, as its token answer or its access token
/// says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrantedScope {
    /// Said nowhere: no `scope` in the answer, and no JWT `scope` or `scp`
    /// claim (an opaque token, or a JWT without either). RFC 6749 5.1: what
    /// was asked for, unless the manifest's `require_granted_scope` says
    /// otherwise ([`GrantedScope::within_required`]).
    Unsaid,
    /// The scopes granted, space-separated and deduplicated: the answer's
    /// `scope` and the JWT access token's `scope` and `scp` claims together.
    Said(String),
    /// An answer `scope` that is not a string, or a JWT `scope` or `scp`
    /// claim that is neither a space-separated string nor a list of scope
    /// strings: it verifies nothing, whatever the others say. So does a claim
    /// that names nothing (`null`, blank, `[]`) where the answer does not say
    /// what was granted.
    Unreadable,
}

impl GrantedScope {
    /// What was granted, from the token answer's `scope` and, where the
    /// access token is a JWT with them, its `scope` and `scp` claims (each
    /// a space-separated string, `"a b"`, or a list of strings, `["a", "b"]`;
    /// the answer's `scope` may also be comma-separated, `"a,b"`, as Slack's
    /// is, a claim never:
    /// Xero gives a `scope` list, Entra ID an `scp` string, Okta an `scp`
    /// list). The claims are read even where the answer says `scope`, since
    /// the token is what the server holds the grant to: an answer can never
    /// hide a wider claim, and a `scope` claim never hides a wider `scp`.
    ///
    /// - Any one that can't be read (an answer `scope` that is not a
    ///   string; a claim of another type, or an element that is not one scope
    ///   token) makes it [`GrantedScope::Unreadable`], whatever the others
    ///   say.
    /// - A claim naming nothing (`null`, blank, `[]`) hides no wider grant, so
    ///   it is passed over where the answer's own `scope` says what was
    ///   granted; where the answer does not, it is
    ///   [`GrantedScope::Unreadable`], never taken for what was asked for.
    /// - Else, where any says something, [`GrantedScope::Said`] holds them
    ///   all, deduplicated in one pass: the answer's scopes in order, then
    ///   the `scope` claim's not yet named, then the `scp` claim's.
    /// - [`GrantedScope::Unsaid`] only where none says anything: no `scope`
    ///   in the answer (left out, `null`, or blank) and neither claim (an
    ///   opaque token, or a JWT without them).
    pub fn of(answered: Option<&Value>, access_token: &str) -> GrantedScope {
        let one = |scope: &str| !scope.is_empty() && !scope.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\');
        // `None`: nothing said. `Some(None)`: said, unreadable. The answer
        // says nothing with `null` or a blank string; a claim that is there
        // says something or is unreadable, but for one naming nothing beside
        // an answer that does say (`claim`, below).
        let read = |value: &Value, list_ok: bool| -> Option<Option<Vec<String>>> {
            let scopes: Option<Vec<String>> = match value {
                Value::Null if !list_ok => return None,
                Value::String(text) if text.trim().is_empty() && !list_ok => return None,
                // A token answer alone may say `"a,b,c"` (Slack's
                // `oauth.v2.user.access`): every piece one scope, none empty
                // (`",a"`, `"a,"`, `"a,,b"` and `"a, b"` are unreadable). A
                // JWT `scope` or `scp` claim is space-delimited (RFC 9068,
                // RFC 8693): `"a,b"` there is one scope, never two.
                Value::String(text) if text.contains(',') && !list_ok => text.split(',').map(|scope| one(scope).then(|| scope.to_owned())).collect(),
                Value::String(text) => Some(text.split_whitespace().map(str::to_owned).collect()),
                Value::Array(items) if list_ok => items.iter().map(|item| item.as_str().filter(|scope| one(scope)).map(str::to_owned)).collect(),
                _ => None,
            };
            Some(scopes.filter(|scopes| !scopes.is_empty() && scopes.iter().all(|scope| one(scope))))
        };
        let answer = answered.and_then(|value| read(value, false));
        let claims = jwt_claims(access_token);
        let answers = matches!(answer, Some(Some(_)));
        let names_nothing = |value: &Value| match value {
            Value::Null => true,
            Value::String(text) => text.trim().is_empty(),
            Value::Array(items) => items.is_empty(),
            _ => false,
        };
        let claim = |name: &str| claims.as_ref().and_then(|claims| claims.get(name)).filter(|value| !(answers && names_nothing(value))).and_then(|value| read(value, true));
        let mut said: Vec<Vec<String>> = Vec::with_capacity(3);
        for source in [answer, claim("scope"), claim("scp")].into_iter().flatten() {
            let Some(scopes) = source else { return GrantedScope::Unreadable };
            said.push(scopes);
        }
        let mut seen: HashSet<&str> = HashSet::new();
        let granted: Vec<&str> = said.iter().flatten().map(String::as_str).filter(|scope| seen.insert(scope)).collect();
        if granted.is_empty() {
            GrantedScope::Unsaid
        } else {
            GrantedScope::Said(granted.join(" "))
        }
    }

    /// Whether no more than `requested` was granted ([`granted_within`]);
    /// never, where the answer's `scope` or the token's `scope` or `scp`
    /// claim could not be read ([`GrantedScope::Unreadable`]).
    pub fn within(&self, requested: &[String]) -> bool {
        match self {
            GrantedScope::Unsaid => granted_within(None, requested),
            GrantedScope::Said(granted) => granted_within(Some(granted), requested),
            GrantedScope::Unreadable => false,
        }
    }

    /// As [`GrantedScope::within`], but where the server must have said
    /// what it granted (the manifest's `require_granted_scope`): never,
    /// where nothing said it ([`GrantedScope::Unsaid`]: an opaque token
    /// with no answer `scope`, or a JWT with no claim).
    pub fn within_required(&self, requested: &[String]) -> bool {
        match self {
            GrantedScope::Unsaid => false,
            GrantedScope::Said(_) | GrantedScope::Unreadable => self.within(requested),
        }
    }
}

// ----------------------------------------------------------------- tools

/// Whether a tool is the model's to see and call, by both keys an MCP App
/// server may say it with:
/// - `_meta.ui.visibility` left out or null, or a list naming `"model"`;
///   anything else (`["app"]`, `[]`, a string) is an app's own control;
/// - `_meta["openai/visibility"]` (the OpenAI Apps SDK's key) left out or
///   null, or exactly `"public"`; `"private"`, anything else, or a value
///   that is not a string hides it.
///
/// Both must say visible: where they disagree, the tool is hidden.
pub fn visible_to_model(tool: &Value) -> bool {
    let meta = tool.get(META);
    let ui = match meta.and_then(|meta| meta.get("ui")).and_then(|ui| ui.get("visibility")) {
        None | Some(Value::Null) => true,
        Some(Value::Array(items)) => items.iter().any(|item| item.as_str() == Some("model")),
        Some(_) => false,
    };
    let openai = match meta.and_then(|meta| meta.get("openai/visibility")) {
        None | Some(Value::Null) => true,
        Some(value) => value.as_str() == Some("public"),
    };
    ui && openai
}

/// Whether a tool says it only reads: `annotations.readOnlyHint` is
/// `true`, and `annotations.destructiveHint` is not `true`.
pub fn is_read_only_tool(tool: &Value) -> bool {
    let annotations = tool.get("annotations");
    annotations.and_then(|a| a.get("readOnlyHint")).and_then(Value::as_bool) == Some(true) && annotations.and_then(|a| a.get("destructiveHint")).and_then(Value::as_bool) != Some(true)
}

/// What one grant may call on a hosted MCP server. Made only by
/// [`ToolPolicy::new`] or [`ToolPolicy::new_with_scope_requirement`] (or
/// [`ToolPolicy::standard`]), which work out whether the sign-in's scopes
/// hold a Read-only grant: a caller never says so itself.
///
/// It is good for one access token only: the hub's wiring **must** make it
/// again from the renewed sign-in ([`RemoteMcpTokens::renewed`]) on every
/// [`refresh_tokens`], since a refresh can grant more than the sign-in did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolPolicy {
    tier: CapabilityTier,
    enforcement: ReadOnlyEnforcement,
    read_only_scopes_verified: bool,
    /// The Read-only allowlist (an API key's `tool_allowlist`, or the
    /// manifest's `runtime.tier_tools.read_only`): at Read-only, these
    /// tools alone ([`ToolPolicy::for_api_key`], [`ToolPolicy::with_tier_tools`]).
    read_only_tools: Option<Arc<[String]>>,
    /// Spoken to in 2026-07-28: a tool whose schema marks its headers wrong
    /// ([`marks_hold`]) is none of its server's.
    held_to_marks: bool,
    /// The most this grant's level may list and call, at every level
    /// (`runtime.tier_tools`, [`pill_plugin::integration::TierTools::ceiling`]).
    tier_tools: Option<Arc<[String]>>,
}

/// `held` narrowed by `given`: never wider than either. Where nothing is
/// held yet, `given` is kept as it is: shared, never copied.
fn narrowed(held: Option<Arc<[String]>>, given: Option<&Arc<[String]>>) -> Option<Arc<[String]>> {
    match (held, given) {
        (held, None) => held,
        (None, Some(given)) => Some(given.clone()),
        (Some(held), Some(given)) if Arc::ptr_eq(&held, given) => Some(held),
        (Some(held), Some(given)) => Some(held.iter().filter(|name| given.contains(name)).cloned().collect()),
    }
}

impl ToolPolicy {
    /// The policy of a grant at `tier` on a profile whose token was asked
    /// for `signed_in_with` and was `granted` ([`Tokens::scope`]: the
    /// answer's `scope` and the JWT access token's `scope` and `scp`
    /// claims). Its scopes hold a Read-only grant only when the token was
    /// asked for something, all of it among the manifest's
    /// `read_only_scopes` (which name something), and was granted no more
    /// ([`GrantedScope::within`]): a token signed in at Standard never
    /// counts as Read-only, even where its answer left `scope` out; nor does
    /// one whose JWT `scope` or `scp` claim names a scope beyond them (Xero
    /// adds scopes up per user and app), even where the answer's own `scope`
    /// names only reads, or one whose answer `scope` or claim can't be read.
    ///
    /// A server that says nothing of what it granted ([`GrantedScope::Unsaid`])
    /// is taken to have granted what was asked for (RFC 6749 5.1): as
    /// [`ToolPolicy::new_with_scope_requirement`] with `false`.
    pub fn new(tier: CapabilityTier, enforcement: ReadOnlyEnforcement, signed_in_with: &[String], granted: &GrantedScope, read_only_scopes: &[String]) -> ToolPolicy {
        ToolPolicy::new_with_scope_requirement(tier, enforcement, signed_in_with, granted, read_only_scopes, false)
    }

    /// As [`ToolPolicy::new`], with the manifest's `require_granted_scope`
    /// ([`RemoteMcpOauthClient::require_granted_scope`]): where it is
    /// `true`, a Read-only grant is verified only where the server said
    /// what it granted ([`GrantedScope::within_required`]), so a claimless
    /// JWT or an opaque token whose answer left `scope` out verifies
    /// nothing.
    pub fn new_with_scope_requirement(tier: CapabilityTier, enforcement: ReadOnlyEnforcement, signed_in_with: &[String], granted: &GrantedScope, read_only_scopes: &[String], require_granted_scope: bool) -> ToolPolicy {
        let read_only: HashSet<&str> = read_only_scopes.iter().map(String::as_str).collect();
        let granted_within = if require_granted_scope { granted.within_required(signed_in_with) } else { granted.within(signed_in_with) };
        let read_only_scopes_verified = !signed_in_with.is_empty() && !read_only.is_empty() && signed_in_with.iter().all(|scope| read_only.contains(scope.as_str())) && granted_within;
        ToolPolicy { tier, enforcement, read_only_scopes_verified, read_only_tools: None, tier_tools: None, held_to_marks: false }
    }

    /// The policy of a grant at `tier` on a profile signed in with an API
    /// key (`api_key_guided`): a key carries no scopes the hub can read, so
    /// a Read-only grant is held by the tools alone. With `read_only_tools`
    /// (`tool_allowlist`), only the tools it names, never one annotated
    /// `destructiveHint: true`; else by annotations, as
    /// [`ReadOnlyEnforcement::ToolAnnotations`].
    pub fn for_api_key(tier: CapabilityTier, read_only_tools: Option<&[String]>) -> ToolPolicy {
        ToolPolicy { tier, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes_verified: false, read_only_tools: read_only_tools.map(Arc::from), tier_tools: None, held_to_marks: false }
    }

    /// A Standard grant: every tool the model may see.
    pub fn standard() -> ToolPolicy {
        ToolPolicy { tier: CapabilityTier::Standard, enforcement: ReadOnlyEnforcement::ToolAnnotations, read_only_scopes_verified: false, read_only_tools: None, tier_tools: None, held_to_marks: false }
    }

    /// It for a server spoken to as `era`: a 2026-07-28 one's tools are held
    /// to how they mark their headers too ([`marks_hold`]). An older one's
    /// marks mean nothing.
    pub fn speaking(self, era: McpEra) -> ToolPolicy {
        ToolPolicy { held_to_marks: era.stateless(), ..self }
    }

    /// The manifest's tool lists held too (`runtime.tier_tools`,
    /// [`crate::integrations::Entry::mcp_tier_tools`]): `read_only_tools`,
    /// the Read-only allowlist (where the grant is Read-only), and
    /// `tier_tools`, the most the grant's level may list and call at any
    /// level. A list already held is kept to the tools both name.
    ///
    /// The ceiling (`tier_tools`) only ever narrows. A Read-only list given
    /// where none was held does more than narrow under
    /// [`ReadOnlyEnforcement::ToolAnnotations`]: it becomes the list of
    /// reads in place of the annotations, so a tool it names that the
    /// server leaves unannotated is admitted at Read-only (never one
    /// annotated `destructiveHint: true`), as the manifest says. Under
    /// `oauth_scopes` and `both` it only narrows.
    pub fn with_tier_tools(self, read_only_tools: Option<&[String]>, tier_tools: Option<&[String]>) -> ToolPolicy {
        self.with_tier_tools_arc(read_only_tools.map(Arc::from).as_ref(), tier_tools.map(Arc::from).as_ref())
    }

    /// [`ToolPolicy::with_tier_tools`] of lists already shared (a plan's,
    /// [`crate::mcp_proxy::RemotePlan`]): kept as they are where nothing
    /// is held, so a policy made per message copies no names.
    pub fn with_tier_tools_arc(mut self, read_only_tools: Option<&Arc<[String]>>, tier_tools: Option<&Arc<[String]>>) -> ToolPolicy {
        self.read_only_tools = narrowed(self.read_only_tools.take(), read_only_tools);
        self.tier_tools = narrowed(self.tier_tools.take(), tier_tools);
        self
    }

    pub fn tier(&self) -> CapabilityTier {
        self.tier
    }

    pub fn enforcement(&self) -> ReadOnlyEnforcement {
        self.enforcement
    }

    /// Whether the sign-in's scopes hold a Read-only grant, as
    /// [`ToolPolicy::new`] worked it out.
    pub fn read_only_scopes_verified(&self) -> bool {
        self.read_only_scopes_verified
    }

    /// Whether `tool` marks its headers as its server's revision asks.
    fn marked_right(&self, tool: &Value) -> bool {
        !self.held_to_marks || marks_hold(tool)
    }

    /// Whether this grant may see and call `tool`: never one hidden from
    /// the model, nor one a 2026-07-28 server marks wrong, nor one off its
    /// level's `tier_tools` at any level; at Read-only, only as `enforcement`
    /// holds it besides.
    pub fn allows(&self, tool: &Value) -> bool {
        let named = tool.get("name").and_then(Value::as_str).unwrap_or_default();
        if named.is_empty() || !visible_to_model(tool) || !self.marked_right(tool) {
            return false;
        }
        // The level's ceiling, where the manifest lists one, at every
        // level: an empty one refuses everything.
        if self.tier_tools.as_deref().is_some_and(|ceiling| !ceiling.iter().any(|allowed| allowed == named)) {
            return false;
        }
        if self.tier != CapabilityTier::ReadOnly {
            return true;
        }
        // An allowlist, where one is held, is the only list of reads: a
        // tool off it is refused whatever the server annotates. A ceiling
        // alone is no list of reads: a write it names is still held by
        // annotations or scopes here.
        let listed = || {
            let destructive = tool.get("annotations").and_then(|a| a.get("destructiveHint")).and_then(Value::as_bool) == Some(true);
            self.read_only_tools.as_deref().is_some_and(|tools| tools.iter().any(|allowed| allowed == named)) && !destructive
        };
        match (self.enforcement, self.read_only_tools.is_some()) {
            (ReadOnlyEnforcement::ToolAnnotations, true) => listed(),
            (ReadOnlyEnforcement::ToolAnnotations, false) => is_read_only_tool(tool),
            (ReadOnlyEnforcement::OauthScopes, held) => self.read_only_scopes_verified && (!held || listed()),
            (ReadOnlyEnforcement::Both, held) => self.read_only_scopes_verified && is_read_only_tool(tool) && (!held || listed()),
        }
    }
}

/// Takes `_meta` out of an object.
pub fn strip_meta(value: &mut Value) {
    if let Some(object) = value.as_object_mut() {
        object.remove(META);
    }
}

fn names_seen_twice(tools: &[Value]) -> std::collections::BTreeSet<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut twice = std::collections::BTreeSet::new();
    for name in tools.iter().filter_map(|tool| tool.get("name").and_then(Value::as_str)) {
        if !seen.insert(name.to_owned()) {
            twice.insert(name.to_owned());
        }
    }
    twice
}

/// Where a list's next page is (`nextCursor`): none where it is left out,
/// `null` or empty, which some servers end a list with.
pub fn next_cursor(result: &Value) -> Option<Value> {
    result.get("nextCursor").filter(|cursor| !cursor.is_null() && cursor.as_str() != Some("")).cloned()
}

/// A `tools/list` result as the model sees it: only the tools `policy`
/// allows, never a name the server lists twice, each with its `_meta`
/// taken out, and the result's own `_meta` too. `nextCursor` is kept.
/// A caller that follows `nextCursor` merges every page the server gave,
/// as given, before it calls this (and [`authorize_tool_call`]), so a
/// name repeated across pages is caught.
pub fn tools_for_model(result: &Value, policy: &ToolPolicy) -> Result<Value, String> {
    let tools = result.get("tools").and_then(Value::as_array).ok_or("the server's tool list has no tools")?;
    let twice = names_seen_twice(tools);
    let kept: Vec<Value> = tools
        .iter()
        .filter(|tool| tool.is_object() && policy.allows(tool))
        .filter(|tool| tool.get("name").and_then(Value::as_str).is_some_and(|name| !twice.contains(name)))
        .map(|tool| {
            let mut tool = tool.clone();
            strip_meta(&mut tool);
            tool
        })
        .collect();
    let mut out = Map::new();
    out.insert("tools".into(), Value::Array(kept));
    if let Some(cursor) = next_cursor(result).filter(Value::is_string) {
        out.insert("nextCursor".into(), cursor);
    }
    Ok(Value::Object(out))
}

/// Whether a call of `name` may go to the server: it is in the server's
/// own list (`tools`, as the server gave it, every `nextCursor` page
/// merged), once, and `policy` allows it.
/// Anything else is refused: hidden, unknown, listed twice, or beyond the
/// grant.
pub fn authorize_tool_call(name: &str, tools: &[Value], policy: &ToolPolicy) -> Result<(), String> {
    let found: Vec<&Value> = tools.iter().filter(|tool| tool.get("name").and_then(Value::as_str) == Some(name)).collect();
    match found.as_slice() {
        [] => Err(format!("{name} is not a tool this server lists")),
        [tool] if !visible_to_model(tool) => Err(format!("{name} is the server's own app control, not a tool for agents")),
        [tool] if !policy.marked_right(tool) => Err(format!("{name} asks for headers in a way its protocol does not allow")),
        [tool] if !policy.allows(tool) => Err(format!("{name} is not allowed at the {} level", policy.tier.as_str())),
        [_] => Ok(()),
        _ => Err(format!("{name} is listed more than once by this server: refused")),
    }
}

/// A `tools/call` result as the model sees it: `_meta` taken out of the
/// result and out of each content item (and an embedded resource's), so a
/// single-use token meant for an app's view never reaches a model.
pub fn sanitize_tool_call_result(result: &mut Value) {
    strip_meta(result);
    if let Some(content) = result.get_mut("content").and_then(Value::as_array_mut) {
        for item in content {
            strip_meta(item);
            if let Some(resource) = item.get_mut("resource") {
                strip_meta(resource);
            }
        }
    }
}

/// An `initialize` answer with an Integration's manifest `safety_notes`
/// added to its `result.instructions`: one line each, under Pill's own
/// heading, before the server's own text
/// ([`pill_proto::attach_mcp_initialize_safety_notes`], which a node runs
/// too for a server it runs in place).
pub use pill_proto::attach_mcp_initialize_safety_notes as attach_initialize_safety_notes;

// ------------------------------------------------- shared transport

/// A [`Transport`] behind a pointer the hub can hold and swap (its own
/// [`HyperTransport`]; a test's table): every call boxed.
/// A boxed future of what a [`DynTransport`] gives back.
pub type TransportFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait DynTransport: Send + Sync {
    fn send_boxed(&self, request: HttpRequest) -> TransportFuture<'_, HttpResponse>;
    fn open_boxed(&self, request: HttpRequest) -> TransportFuture<'_, (HttpResponse, BodyChunks)>;
    #[cfg(test)]
    fn response_most_boxed(&self) -> Option<usize>;
}

impl<T: Transport + Send + Sync> DynTransport for T {
    fn send_boxed(&self, request: HttpRequest) -> TransportFuture<'_, HttpResponse> {
        Box::pin(self.send(request))
    }

    fn open_boxed(&self, request: HttpRequest) -> TransportFuture<'_, (HttpResponse, BodyChunks)> {
        Box::pin(self.open(request))
    }

    #[cfg(test)]
    fn response_most_boxed(&self) -> Option<usize> {
        self.response_most()
    }
}

/// A shared [`DynTransport`], itself a [`Transport`]: what the hub's
/// Hub-direct MCP calls ([`mcp_post`]) and token refreshes go through.
#[derive(Clone)]
pub struct SharedTransport(pub Arc<dyn DynTransport>);

impl Transport for SharedTransport {
    fn send(&self, request: HttpRequest) -> impl Future<Output = Result<HttpResponse, String>> + Send {
        self.0.send_boxed(request)
    }

    fn open(&self, request: HttpRequest) -> impl Future<Output = Result<(HttpResponse, BodyChunks), String>> + Send
    where
        Self: Sync,
    {
        self.0.open_boxed(request)
    }

    #[cfg(test)]
    fn response_most(&self) -> Option<usize> {
        self.0.response_most_boxed()
    }
}

// --------------------------------------------------- kept sign-ins

/// What a hosted MCP server granted a sign-in, as kept
/// ([`GrantedScope`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", content = "scopes", rename_all = "snake_case")]
pub enum KeptGrant {
    #[default]
    Unsaid,
    Said(String),
    Unreadable,
}

impl KeptGrant {
    pub fn of(scope: &GrantedScope) -> KeptGrant {
        match scope {
            GrantedScope::Unsaid => KeptGrant::Unsaid,
            GrantedScope::Said(scopes) => KeptGrant::Said(scopes.clone()),
            GrantedScope::Unreadable => KeptGrant::Unreadable,
        }
    }

    pub fn scope(&self) -> GrantedScope {
        match self {
            KeptGrant::Unsaid => GrantedScope::Unsaid,
            KeptGrant::Said(scopes) => GrantedScope::Said(scopes.clone()),
            KeptGrant::Unreadable => GrantedScope::Unreadable,
        }
    }
}

/// One profile's sign-in to a hosted MCP server, as the hub keeps it in its
/// encrypted key store ([`RemoteMcpTokenStore`]), never in the record. Its
/// `Debug` shows no token and no client secret.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteMcpTokens {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// When the access token runs out, in UTC milliseconds; none: not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_ms: Option<i64>,
    #[serde(default = "bearer")]
    pub token_type: String,
    /// What the server granted ([`GrantedScope::of`]).
    #[serde(default)]
    pub granted_scope: KeptGrant,
    /// The scopes the sign-in asked for.
    #[serde(default)]
    pub signed_in_scopes: Vec<String>,
    /// The authorization server's `issuer`, its `token_endpoint`, and the
    /// client that signed in ([`TokenClient`]), for a refresh.
    #[serde(default)]
    pub issuer: String,
    #[serde(default)]
    pub token_endpoint: String,
    /// Where the authorization server revokes it (RFC 7009) once it is let go
    /// ([`revoke_sign_in`]), held to the sign-in's own hosts
    /// ([`SignInHosts::revocation_endpoint`]). None where the server names
    /// none there, for a sign-in kept before it was read, and for one that is
    /// no hosted MCP server's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revocation_endpoint: Option<String>,
    #[serde(default)]
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(default = "no_client_auth")]
    pub auth_method: TokenEndpointAuthMethod,
    /// The RFC 8707 `resource` signed in for: [`Discovery::resource`], what
    /// the server declared (its address, or its origin where its root
    /// document names that, as Slack's does), never one made again from the
    /// MCP address. A refresh and any JWT `aud` check use it as kept.
    #[serde(default)]
    pub resource: String,
    #[serde(default)]
    pub token_audiences: Vec<String>,
    /// [`TokenClient::allow_issuer_subdomain_audiences`], for a refresh. A
    /// sign-in kept before it was there has none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_issuer_subdomain_audiences: bool,
    /// [`TokenClient::allow_named_audiences`], for a refresh. A sign-in kept
    /// before it was there has none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_named_audiences: bool,
    /// [`TokenClient::allow_resource_origin_audiences`], for a refresh. A
    /// sign-in kept before it was there has none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_resource_origin_audiences: bool,
    /// [`TokenClient::allow_uuid_audiences`], for a refresh. A sign-in kept
    /// before it was there has none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_uuid_audiences: bool,
    /// [`TokenClient::sibling_audiences`], for a refresh. A sign-in kept
    /// before it was there has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sibling_audiences: Vec<SiblingAudience>,
    /// Where the client was registered (RFC 7591) to send the browser back,
    /// where the hub registered it: a sign-in again at the same server with
    /// the same redirect reuses that client rather than registering another.
    /// None for the member's own client or a metadata document's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registered_redirect: Option<String>,
    /// The scopes that registered client was registered for: reused only
    /// for a sign-in asking for no more than these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registered_scopes: Vec<String>,
    /// A bundle's other servers signed in for (`runtime.remote_mcp_servers`):
    /// the `resource` each declared ([`discover_protected_resource`]), each
    /// found at sign-in to name the authorization server this one did. The
    /// sign-in is sent to a server of the bundle only where [`Self::signed_in_for`]
    /// finds it here, so a server the manifest names later is signed out
    /// until the owner signs in again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bundle_resources: Vec<String>,
    /// A program's sign-in to a vendor that takes confidential clients
    /// alone ([`crate::integrations::oauth_broker`]): how it is renewed and
    /// revoked, and what it hands over beside its token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidential: Option<crate::integrations::oauth_broker::Confidential>,
}

fn bearer() -> String {
    "Bearer".to_owned()
}

fn no_client_auth() -> TokenEndpointAuthMethod {
    TokenEndpointAuthMethod::None
}

impl std::fmt::Debug for RemoteMcpTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteMcpTokens")
            .field("refresh_token", &self.refresh_token.is_some())
            .field("expires_at_ms", &self.expires_at_ms)
            .field("granted_scope", &self.granted_scope)
            .field("signed_in_scopes", &self.signed_in_scopes)
            .field("issuer", &shown(&self.issuer))
            .field("token_endpoint", &shown(&self.token_endpoint))
            .field("revocation_endpoint", &self.revocation_endpoint.as_deref().map(shown))
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "<sealed>"))
            .field("auth_method", &self.auth_method)
            .field("resource", &shown(&self.resource))
            .field("registered_redirect", &self.registered_redirect)
            .field("registered_scopes", &self.registered_scopes)
            .finish_non_exhaustive()
    }
}

/// Whether a sign-in made for `resource` is one for the server at `url`: the
/// same address ([`canonical_resource`], path and all), or, where the server
/// declared its whole origin (Slack's and Brex's do,
/// [`read_protected_resource`]), any on that origin. Two servers that share a
/// host (`/tenant-a/mcp`, `/tenant-b/mcp`) never share a sign-in.
fn resource_covers(resource: &str, url: &str) -> bool {
    let whole_origin = parse_https(resource).is_ok_and(|resource| matches!(resource.path.as_str(), "" | "/"));
    same_resource(resource, url) || (whole_origin && canonical_resource(resource).is_ok() && canonical_resource(url).is_ok() && same_origin(resource, url))
}

/// How long before a token runs out it is renewed.
pub const REFRESH_SKEW_MS: i64 = 60_000;

impl RemoteMcpTokens {
    /// Every value of the sign-in no word of a hosted server may carry on:
    /// its access and refresh tokens and its client secret.
    pub fn secrets(&self) -> Vec<String> {
        [Some(self.access_token.clone()), self.refresh_token.clone(), self.client_secret.clone()].into_iter().flatten().filter(|secret| !secret.is_empty()).collect()
    }

    /// Its tokens to revoke, each with its `token_type_hint`: the refresh
    /// token first, and the access token where it is another.
    fn revocable(&self) -> Vec<(&'static str, &str)> {
        let refresh = self.refresh_token.as_deref().unwrap_or_default();
        let mut out = vec![(REFRESH_HINT, refresh)];
        if self.access_token != refresh {
            out.push((ACCESS_HINT, &self.access_token));
        }
        out.retain(|(_, token)| !token.is_empty());
        out
    }

    /// Whether this sign-in was made for the server at `url`
    /// ([`resource_covers`]): its own `resource`, or one of its bundle's
    /// ([`Self::bundle_resources`]).
    pub fn signed_in_for(&self, url: &str) -> bool {
        self.resources().any(|resource| resource_covers(resource, url))
    }

    /// Whether this sign-in was made for a server on `url`'s origin, at any
    /// path: for the hub's own callers alone, whose addresses are written in
    /// its code and never taken from a manifest or a member (Google's
    /// `/mcp/v1self`, which the Workspace sign-in for `/mcp/v1` is used at).
    /// Everything else asks [`Self::signed_in_for`].
    pub fn signed_in_on_origin(&self, url: &str) -> bool {
        self.resources().any(|resource| same_origin(resource, url))
    }

    fn resources(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.resource).chain(&self.bundle_resources).map(String::as_str)
    }

    /// Whether the access token runs out within [`REFRESH_SKEW_MS`] of `now`.
    pub fn expiring(&self, now: i64) -> bool {
        self.expires_at_ms.is_some_and(|at| at <= now.saturating_add(REFRESH_SKEW_MS))
    }

    /// The client a refresh is made with.
    pub fn client(&self) -> TokenClient {
        TokenClient {
            token_endpoint: self.token_endpoint.clone(),
            client_id: self.client_id.clone(),
            client_secret: self.client_secret.clone(),
            method: self.auth_method,
            issuer: self.issuer.clone(),
            token_audiences: self.token_audiences.clone(),
            allow_issuer_subdomain_audiences: self.allow_issuer_subdomain_audiences,
            allow_named_audiences: self.allow_named_audiences,
            allow_resource_origin_audiences: self.allow_resource_origin_audiences,
            allow_uuid_audiences: self.allow_uuid_audiences,
            sibling_audiences: self.sibling_audiences.clone(),
        }
    }

    /// These, renewed by `tokens` at `now`: a refresh token the server did
    /// not rotate is kept, and so is what was granted where the renewal says
    /// nothing of it. A renewal names no scope, so it is for what was granted
    /// before (RFC 6749 6), and Dropbox's says `scope` only where the request
    /// named one. Taken as [`GrantedScope::Unsaid`] instead, a grant that was
    /// too wide would come to read as what was asked for, and one held by
    /// `require_granted_scope` would lose its tools at its first renewal. A
    /// renewal that does say is taken at its word, wider or not.
    pub fn renewed(&self, tokens: Tokens, now: i64) -> RemoteMcpTokens {
        RemoteMcpTokens {
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token.or_else(|| self.refresh_token.clone()),
            expires_at_ms: tokens.expires_in.map(|secs| now.saturating_add(secs.saturating_mul(1000))),
            granted_scope: if tokens.scope == GrantedScope::Unsaid { self.granted_scope.clone() } else { KeptGrant::of(&tokens.scope) },
            ..self.clone()
        }
    }
}

/// What every hosted MCP server's sign-in is kept under in the hub's key
/// store: the hub's own, never a member's secret to list, put, drop, name
/// for an account or ask for ([`reserved`]).
pub const TOKEN_PREFIX: &str = "remote_mcp:";

/// Whether a secret's name is a hosted MCP server's sign-in's
/// ([`TOKEN_PREFIX`], in any case).
pub fn reserved(name: &str) -> bool {
    name.trim().get(..TOKEN_PREFIX.len()).is_some_and(|head| head.eq_ignore_ascii_case(TOKEN_PREFIX))
}

/// Where a profile's sign-in is kept in the hub's key store:
/// `remote_mcp:<integration>:<profile id, or default>`.
pub fn token_key(integration: &str, profile: Option<&str>) -> String {
    format!("{TOKEN_PREFIX}{integration}:{}", profile.unwrap_or("default"))
}

/// The shortest value scrubbed from what a hosted server says
/// ([`scrub_secrets`]).
pub const SCRUB_LEAST: usize = 8;
/// What a scrubbed value is put as.
pub const SCRUBBED: &str = "[redacted]";

/// `text` with each of `secrets` (at least [`SCRUB_LEAST`] long) put as
/// [`SCRUBBED`], the longest first.
pub fn scrub_text(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_owned();
    let mut held: Vec<&String> = secrets.iter().filter(|secret| secret.len() >= SCRUB_LEAST).collect();
    held.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    for secret in held {
        if out.contains(secret.as_str()) {
            out = out.replace(secret.as_str(), SCRUBBED);
        }
    }
    out
}

/// Every string in `value` (its object keys, and a number's text, too)
/// with `secrets` put out of sight ([`scrub_text`]): what a hosted server
/// says never carries its own sign-in (an access or refresh token, a client
/// secret it echoed) past the hub.
pub fn scrub_secrets(value: &mut Value, secrets: &[String]) {
    if !secrets.iter().any(|secret| secret.len() >= SCRUB_LEAST) {
        return;
    }
    match value {
        Value::String(text) => {
            let scrubbed = scrub_text(text, secrets);
            if scrubbed != *text {
                *text = scrubbed;
            }
        }
        Value::Number(number) => {
            let text = number.to_string();
            if scrub_text(&text, secrets) != text {
                *value = Value::String(SCRUBBED.to_owned());
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| scrub_secrets(item, secrets)),
        Value::Object(map) => {
            let held = std::mem::take(map);
            for (key, mut item) in held {
                scrub_secrets(&mut item, secrets);
                map.insert(scrub_text(&key, secrets), item);
            }
        }
        Value::Null | Value::Bool(_) => {}
    }
}

/// The hosted MCP servers' sign-ins in the hub's encrypted key store
/// (`crate::keys::Keys`), each under [`token_key`]: sealed there, never in a
/// row of the record, a log or a frame.
#[derive(Clone)]
pub struct RemoteMcpTokenStore {
    keys: Arc<crate::keys::Keys>,
}

impl RemoteMcpTokenStore {
    pub fn new(keys: Arc<crate::keys::Keys>) -> RemoteMcpTokenStore {
        RemoteMcpTokenStore { keys }
    }

    /// The sign-in kept under `key`, and its version; none when none is
    /// kept or it does not read.
    pub fn load(&self, key: &str) -> Option<(RemoteMcpTokens, u64)> {
        let (text, version) = self.keys.secret(key)?;
        match serde_json::from_str::<RemoteMcpTokens>(&text) {
            Ok(tokens) if !tokens.access_token.is_empty() => Some((tokens, version)),
            _ => {
                eprintln!("pill-hub: a hosted MCP server's sign-in ({key}) does not read: it is taken as signed out");
                None
            }
        }
    }

    /// Every sign-in kept, by its key and version; or why one could not be
    /// told, never taken as none. What is kept under [`TOKEN_PREFIX`] and is
    /// no sign-in is passed over.
    pub(crate) fn every(&self) -> Result<Vec<(String, u64, RemoteMcpTokens)>, String> {
        let mut out = Vec::new();
        for key in self.keys.secret_names_under(TOKEN_PREFIX)? {
            let Some((text, version)) = self.keys.try_secret(&key)? else { continue };
            if let Ok(tokens) = serde_json::from_str::<RemoteMcpTokens>(&text) {
                out.push((key, version, tokens));
            }
        }
        Ok(out)
    }

    /// Whether a sign-in is kept under `key`: told from the key store's
    /// row alone, never opened (one that does not read is found, and its
    /// call answered signed out).
    pub fn holds(&self, key: &str) -> bool {
        self.keys.secret_set_at(key).is_some()
    }

    /// Keeps a sign-in under `key` (a new one: Bridge 2's sign-in).
    pub fn save(&self, key: &str, tokens: &RemoteMcpTokens, now: i64) -> Result<u64, String> {
        let text = serde_json::to_string(tokens).map_err(|err| err.to_string())?;
        self.keys.put_hub_secret(key, &text, now)
    }

    /// Keeps renewed tokens under `key` only if what is kept is still
    /// `version`: a refresh never writes over a newer sign-in. None when it
    /// was.
    pub fn save_if(&self, key: &str, tokens: &RemoteMcpTokens, version: u64, now: i64) -> Result<Option<u64>, String> {
        let text = serde_json::to_string(tokens).map_err(|err| err.to_string())?;
        self.keys.put_secret_if(key, &text, version, now)
    }

    /// Lets the sign-in kept under `key` go (a sign-out, or a level
    /// changed: Bridge 2). Whether one was kept. Only a hosted MCP server's
    /// sign-in ([`reserved`]: under [`TOKEN_PREFIX`]): any other secret is
    /// refused and left as it is.
    pub fn remove(&self, key: &str) -> Result<bool, String> {
        if !reserved(key) {
            return Err(format!("refused to remove a secret outside {TOKEN_PREFIX}"));
        }
        self.keys.drop_secret(key)
    }

    /// As [`RemoteMcpTokenStore::remove`], only if what is kept under `key`
    /// is still `version` ([`RemoteMcpTokenStore::load`]'s): a stale answer
    /// about one sign-in never lets a newer one go. Whether it was let go.
    pub fn remove_if(&self, key: &str, version: u64) -> Result<bool, String> {
        if !reserved(key) {
            return Err(format!("refused to remove a secret outside {TOKEN_PREFIX}"));
        }
        self.keys.drop_secret_if(key, version)
    }
}

// ------------------------------------------ Streamable HTTP (Hub-direct)

/// The header a Streamable HTTP server names its session by.
pub const MCP_SESSION_HEADER: &str = "mcp-session-id";
/// The longest session id kept: a server that holds no state may seal all of
/// it in the id (a JWT). A longer one, or one that is not visible ASCII, is
/// taken as none given.
pub const MCP_SESSION_ID_MOST: usize = 4096;
/// The header the protocol version agreed by `initialize` is said in.
pub const MCP_PROTOCOL_HEADER: &str = "mcp-protocol-version";

/// One message sent to a hosted MCP server and what came back, read whole:
/// the answers to its requests, the server's own messages among them (an
/// event stream's notifications), the session it names, and whether it
/// asked for a sign-in again (`401`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct McpPosted {
    pub status: u16,
    /// `Mcp-Session-Id`, where the server gave one.
    pub session_id: Option<String>,
    /// The answers to the message's requests (JSON-RPC responses), in the
    /// order given.
    pub answers: Vec<Value>,
    /// Everything else the server said: its notifications and requests.
    pub notices: Vec<Value>,
}

impl McpPosted {
    /// The server asked to be signed in again.
    pub fn unauthorized(&self) -> bool {
        self.status == 401
    }

    /// The session named is no longer the server's (`404` with one given):
    /// its caller opens it again. A `404` that says a JSON-RPC error of its
    /// own is an answer (2026-07-28's to a method it does not know).
    pub fn session_gone(&self) -> bool {
        self.status == 404 && self.answers.is_empty()
    }

    /// The code of the JSON-RPC error a 2026-07-28 request was refused with
    /// before it ran (`400` or `404`).
    pub fn refused_code(&self) -> Option<i64> {
        if !matches!(self.status, 400 | 404) {
            return None;
        }
        self.answers.iter().find_map(|answer| answer.pointer("/error/code").and_then(Value::as_i64))
    }

    /// An answer that turned the message away, in the words of a failure
    /// ([`failure`]): its status, and the JSON-RPC code it said, alone.
    pub fn refusal(&self) -> String {
        match self.refused_code().and_then(|code| i32::try_from(code).ok()) {
            Some(code) => failure::refused("", self.status, code, None),
            None => failure::answered("", self.status),
        }
    }
}

// ---------------------------------------------------- 2026-07-28, stateless

/// The method that says what a 2026-07-28 server is and speaks.
pub const DISCOVER: &str = "server/discover";
/// The header each 2026-07-28 request repeats its method in.
pub const MCP_METHOD_HEADER: &str = "mcp-method";
/// The header it repeats what it acts on in ([`NAMED_BY`]).
pub const MCP_NAME_HEADER: &str = "mcp-name";
/// What the headers a tool's own schema asks for begin with
/// ([`mirrored_params`]).
const MCP_PARAM_PREFIX: &str = "mcp-param-";
/// A request's `_meta` keys the revision keeps for itself.
const META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const META_CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";
/// The key of a result's `_meta` a server names itself under.
pub const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";
/// JSON-RPC's code for a protocol version the server does not speak.
pub const UNSUPPORTED_VERSION: i64 = -32022;
/// Its code for a request that needs a capability the client did not say it
/// has (a tool that asks the person, called where nobody can be asked).
pub const MISSING_CAPABILITY: i64 = -32021;
/// Its code for headers that do not say what the body does: a tool's schema
/// asks for other ones than when it was listed.
pub const HEADER_MISMATCH: i64 = -32020;
/// The most versions a server's list is read for, and the longest one.
const VERSIONS_MOST: usize = 16;
const VERSION_LEN_MOST: usize = 32;
/// The parameter [`MCP_NAME_HEADER`] repeats, by method (SEP-2243, and
/// SEP-2663's and SEP-3415's own rows).
const NAMED_BY: [(&str, &str); 10] = [
    ("tools/call", "name"),
    ("prompts/get", "name"),
    ("resources/read", "uri"),
    ("tasks/get", "taskId"),
    ("tasks/update", "taskId"),
    ("tasks/cancel", "taskId"),
    ("events/poll", "name"),
    ("events/stream", "name"),
    ("events/subscribe", "name"),
    ("events/unsubscribe", "name"),
];
/// How long a refusal's body is waited for: it adds a word to an error
/// already known by its status.
const REFUSAL_WITHIN: Duration = Duration::from_secs(5);

/// How a hosted server is spoken to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum McpEra {
    /// Every revision to 2025-11-25: a session opened with `initialize`.
    #[default]
    Legacy,
    /// [`STATELESS_PROTOCOL_VERSION`]: no session, each request on its own.
    Stateless2026,
}

impl McpEra {
    pub fn stateless(self) -> bool {
        self == McpEra::Stateless2026
    }

    /// Whether an answer from a server of this era is its request's last
    /// word: never one that asks for something first ([`asks_for_input`],
    /// [`unfinished`]).
    pub fn settles(self, answer: &Value) -> bool {
        !asks_for_input(answer) && !(self.stateless() && unfinished(answer))
    }

    /// `message` as it goes to a server of this era ([`stateless_message`]).
    pub fn dressed<'a>(self, message: &'a Value, client: &Value, forms: bool) -> std::borrow::Cow<'a, Value> {
        match self {
            McpEra::Legacy => std::borrow::Cow::Borrowed(message),
            McpEra::Stateless2026 => std::borrow::Cow::Owned(stateless_message(message, client, forms)),
        }
    }

    /// The arguments `message`'s headers repeat to a server of this era
    /// ([`mirrored_params`]): an older one's, none.
    pub fn mirrored(self, tools: &[Value], message: &Value) -> Result<Vec<(String, String)>, &'static str> {
        if self.stateless() { mirrored_params(tools, message) } else { Ok(Vec::new()) }
    }
}

/// What a caller of the hub's own is named to a server as.
pub fn client_info(name: &str) -> Value {
    json!({ "name": name, "version": env!("CARGO_PKG_VERSION") })
}

/// A client as it named itself (`clientInfo`): its name and version, where
/// both are short words.
pub fn read_client_info(said: Option<&Value>) -> Option<Value> {
    let word = |key: &str| said?.get(key)?.as_str().filter(|word| !word.is_empty() && word.chars().count() <= 200);
    Some(json!({ "name": word("name")?, "version": word("version")? }))
}

fn request_meta(message: &Value) -> Option<&Value> {
    message.get("params")?.get(META)
}

/// The client a 2026-07-28 request says it is from.
pub fn claimed_client(message: &Value) -> Option<Value> {
    read_client_info(request_meta(message)?.get(META_CLIENT_INFO))
}

/// Whether `message` is a 2026-07-28 one, by its own `_meta`.
pub fn is_stateless(message: &Value) -> bool {
    message.get("method").is_some() && request_meta(message).and_then(|meta| meta.get(META_PROTOCOL_VERSION)).and_then(Value::as_str) == Some(STATELESS_PROTOCOL_VERSION)
}

/// `message` as 2026-07-28 asks: its version, the `client` and what it can
/// do said in its `_meta`, over anything said there under those keys, the
/// rest kept. `forms`: it can answer a form (`elicitation`, form mode
/// alone); else it can do nothing.
pub fn stateless_message(message: &Value, client: &Value, forms: bool) -> Value {
    let mut message = message.clone();
    let Some(object) = message.as_object_mut() else { return message };
    fn object_at<'a>(within: &'a mut Map<String, Value>, key: &str) -> Option<&'a mut Map<String, Value>> {
        let held = within.entry(key).or_insert_with(|| json!({}));
        if !held.is_object() {
            *held = json!({});
        }
        held.as_object_mut()
    }
    if let Some(meta) = object_at(object, "params").and_then(|params| object_at(params, META)) {
        meta.insert(META_PROTOCOL_VERSION.to_owned(), json!(STATELESS_PROTOCOL_VERSION));
        meta.insert(META_CLIENT_CAPABILITIES.to_owned(), if forms { json!({ "elicitation": { "form": {} } }) } else { json!({}) });
        meta.insert(META_CLIENT_INFO.to_owned(), client.clone());
    }
    message
}

/// `message` with nothing said under the keys 2026-07-28 keeps for itself,
/// where it said any: in a session, they would have a server that speaks
/// both revisions take it as a request of that one, under the caller's word
/// for what it can do.
pub fn without_claim(message: &Value) -> Option<Value> {
    let keys = [META_PROTOCOL_VERSION, META_CLIENT_CAPABILITIES, META_CLIENT_INFO];
    let meta = request_meta(message)?;
    if !keys.iter().any(|key| meta.get(key).is_some()) {
        return None;
    }
    let mut message = message.clone();
    let meta = message.get_mut("params")?.get_mut(META)?.as_object_mut()?;
    keys.iter().for_each(|key| drop(meta.remove(*key)));
    Some(message)
}

/// The hub's own [`DISCOVER`], as `client`.
pub fn discover_message(id: &str, client: &Value, forms: bool) -> Value {
    stateless_message(&json!({ "jsonrpc": "2.0", "id": id, "method": DISCOVER }), client, forms)
}

fn names_stateless(versions: &[Value]) -> bool {
    versions.iter().take(VERSIONS_MOST).filter_map(Value::as_str).filter(|version| version.len() <= VERSION_LEN_MOST && version.bytes().all(|b| b.is_ascii_graphic())).any(|version| version == STATELESS_PROTOCOL_VERSION)
}

/// Whether what came back to [`discover_message`] under `id` says the server
/// speaks 2026-07-28.
pub fn discovered_stateless(posted: &McpPosted, id: &str) -> bool {
    let answer = posted.answers.iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some(id));
    answer.and_then(|answer| answer.get("result")).is_some_and(names_stateless_in)
}

/// Whether a [`DISCOVER`] result names 2026-07-28 among what its server
/// speaks.
pub fn names_stateless_in(discovered: &Value) -> bool {
    discovered.get("supportedVersions").and_then(Value::as_array).is_some_and(|versions| names_stateless(versions))
}

/// Whether an answer asks its caller for something before it goes on
/// (`resultType: "input_required"`).
pub fn asks_for_input(answer: &Value) -> bool {
    answer.pointer("/result/resultType").and_then(Value::as_str) == Some("input_required")
}

/// Whether a 2026-07-28 answer is not the request's last word: it asks for
/// something ([`asks_for_input`]), says it would have had to
/// ([`MISSING_CAPABILITY`]), or is of a kind the hub does not know.
pub fn unfinished(answer: &Value) -> bool {
    answer.pointer("/result/resultType").is_some_and(|kind| kind.as_str() != Some("complete")) || answer.pointer("/error/code").and_then(Value::as_i64) == Some(MISSING_CAPABILITY)
}

/// A value as a header carries it: as it is where it is plain ASCII with no
/// space at either end, else its UTF-8 in Base64 between `=?base64?` and
/// `?=` (as is one that already looks so).
fn header_value(value: &str) -> String {
    use base64::Engine as _;
    let plain = !value.is_empty() && value.trim() == value && value.bytes().all(|b| b == b'\t' || (0x20..=0x7e).contains(&b)) && !(value.starts_with("=?base64?") && value.ends_with("?="));
    if plain { value.to_owned() } else { format!("=?base64?{}?=", base64::engine::general_purpose::STANDARD.encode(value)) }
}

/// The headers a 2026-07-28 request repeats its body in: its version, its
/// method and what it acts on. Refused where its method is no plain word.
fn stateless_headers(message: &Value) -> Result<Vec<(String, String)>, String> {
    let method = message.get("method").and_then(Value::as_str).filter(|method| !method.is_empty() && method.bytes().all(|b| b.is_ascii_graphic())).ok_or("the message names no method a header can carry")?;
    let mut headers = vec![(MCP_PROTOCOL_HEADER.to_owned(), STATELESS_PROTOCOL_VERSION.to_owned()), (MCP_METHOD_HEADER.to_owned(), method.to_owned())];
    let named = NAMED_BY.iter().find(|(named, _)| *named == method).and_then(|(_, by)| message.get("params")?.get(by)?.as_str());
    if let Some(name) = named {
        headers.push((MCP_NAME_HEADER.to_owned(), header_value(name)));
    }
    Ok(headers)
}

/// The key a tool's schema marks a property with, for its value to be
/// repeated in a header (SEP-2243).
const X_MCP_HEADER: &str = "x-mcp-header";
/// The most headers a call repeats its arguments in, and the most bytes they
/// are together, names and values: with a sign-in's token beside them, within
/// the 16 KiB many servers take of headers in all.
const MIRRORED_MOST: usize = 32;
const MIRRORED_BYTES_MOST: usize = 8 * 1024;
/// Why a call past either is not sent.
pub const MIRRORED_PAST_BOUNDS: &str = "this tool asks for more of the call's arguments in its headers than the hub sends (32 headers, 8 KiB): call it with shorter ones";

/// Whether `name` may end a header's name (RFC 9110's `token`).
fn header_token(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// Whether a tool's `inputSchema` marks what its headers repeat
/// (`x-mcp-header`) only as SEP-2243 lets it, as MCP's own SDK reads it: on
/// a string, an integer or a boolean, reached through `properties` alone,
/// under a header name that is one and no other mark's, in any case. A
/// client leaves a tool that does not out of its server's list.
pub fn marks_hold(tool: &Value) -> bool {
    /// Where else a schema holds schemas: one, a list of them, or some by
    /// name.
    const ELSEWHERE: [&str; 20] = [
        "items",
        "prefixItems",
        "additionalItems",
        "contains",
        "additionalProperties",
        "unevaluatedProperties",
        "unevaluatedItems",
        "propertyNames",
        "patternProperties",
        "dependentSchemas",
        "dependencies",
        "oneOf",
        "anyOf",
        "allOf",
        "not",
        "if",
        "then",
        "else",
        "$defs",
        "definitions",
    ];
    const BY_NAME: [&str; 5] = ["patternProperties", "dependentSchemas", "dependencies", "$defs", "definitions"];
    /// `reached`: through `properties` alone; `property`: it is one.
    fn holds(schema: &Value, reached: bool, property: bool, names: &mut HashSet<String>) -> bool {
        let Some(schema) = schema.as_object() else { return true };
        if let Some(mark) = schema.get(X_MCP_HEADER) {
            let typed = matches!(schema.get("type").and_then(Value::as_str), Some("string" | "integer" | "boolean"));
            let Some(name) = mark.as_str().filter(|name| reached && property && typed && header_token(name)) else { return false };
            if !names.insert(name.to_ascii_lowercase()) {
                return false;
            }
        }
        if !schema.get("properties").and_then(Value::as_object).is_none_or(|properties| properties.values().all(|schema| holds(schema, reached, true, names))) {
            return false;
        }
        ELSEWHERE.iter().filter_map(|key| Some((key, schema.get(*key)?))).all(|(key, within)| match within {
            Value::Array(schemas) => schemas.iter().all(|schema| holds(schema, false, false, names)),
            Value::Object(schemas) if BY_NAME.contains(key) => schemas.values().all(|schema| holds(schema, false, false, names)),
            schema => holds(schema, false, false, names),
        })
    }
    tool.get("inputSchema").is_none_or(|schema| holds(schema, true, false, &mut HashSet::new()))
}

/// Whether two listings of a tool take the same arguments, however each
/// marks what its headers repeat. A mark is one only where [`marks_hold`]
/// lets it be, on a property reached through `properties` alone: a property
/// of that name, or the key anywhere else (in a `default`, a `const`, an
/// `enum`), is part of what the tool takes.
pub fn same_but_marks(one: &Value, other: &Value) -> bool {
    /// `property`: the schema is a property's, which may be marked.
    fn unmarked(schema: &Value, property: bool) -> Value {
        let Some(object) = schema.as_object() else { return schema.clone() };
        let mut kept = object.clone();
        if property {
            kept.remove(X_MCP_HEADER);
        }
        if let Some(properties) = kept.get_mut("properties").and_then(Value::as_object_mut) {
            for schema in properties.values_mut() {
                *schema = unmarked(schema, true);
            }
        }
        Value::Object(kept)
    }
    let schema = |tool: &Value| tool.get("inputSchema").map(|schema| unmarked(schema, false));
    schema(one) == schema(other)
}

/// The headers a `tools/call` repeats some of its arguments in, where the
/// tool's own `inputSchema` (in `tools`, as listed) marks them
/// `x-mcp-header` (SEP-2243): a server refuses a call without them
/// ([`HEADER_MISMATCH`]). Only what is marked on a string, an integer or a
/// boolean, as [`marks_hold`] has it, and given by the call, under a header
/// name that is one, and never the same one twice.
/// Past [`MIRRORED_MOST`] or [`MIRRORED_BYTES_MOST`] the call is not sent:
/// without all of them its server would refuse it.
pub fn mirrored_params(tools: &[Value], message: &Value) -> Result<Vec<(String, String)>, &'static str> {
    fn text(value: &Value) -> Option<String> {
        /// The largest whole number the other side reads exactly.
        const WHOLE_MOST: f64 = 9_007_199_254_740_991.0;
        match value {
            Value::String(text) => Some(text.clone()),
            Value::Bool(yes) => Some(yes.to_string()),
            Value::Number(number) => number.as_f64().filter(|n| n.is_finite() && (n.fract() != 0.0 || n.abs() <= WHOLE_MOST)).map(|n| n.to_string()),
            _ => None,
        }
    }
    fn walk(schema: &Value, given: &Value, out: &mut Vec<(String, String)>, bytes: &mut usize) -> Result<(), &'static str> {
        let Some(properties) = schema.get("properties").and_then(Value::as_object) else { return Ok(()) };
        for (name, property) in properties {
            let Some(value) = given.get(name) else { continue };
            let header = property.get(X_MCP_HEADER).and_then(Value::as_str).filter(|header| header_token(header));
            let typed = matches!(property.get("type").and_then(Value::as_str), Some("string" | "integer" | "boolean"));
            if let (Some(header), true, Some(text)) = (header, typed, text(value)) {
                let header = format!("{MCP_PARAM_PREFIX}{}", header.to_ascii_lowercase());
                if !out.iter().any(|(on, _)| *on == header) {
                    let value = header_value(&text);
                    *bytes = bytes.saturating_add(header.len()).saturating_add(value.len());
                    if out.len() >= MIRRORED_MOST || *bytes > MIRRORED_BYTES_MOST {
                        return Err(MIRRORED_PAST_BOUNDS);
                    }
                    out.push((header, value));
                }
            }
            walk(property, value, out, bytes)?;
        }
        Ok(())
    }
    let mut out = Vec::new();
    if message.get("method").and_then(Value::as_str) != Some("tools/call") {
        return Ok(out);
    }
    let tool = message.pointer("/params/name").and_then(|name| tools.iter().find(|tool| tool.get("name") == Some(name)));
    if let (Some(schema), Some(given)) = (tool.and_then(|tool| tool.get("inputSchema")), message.pointer("/params/arguments")) {
        walk(schema, given, &mut out, &mut 0)?;
    }
    Ok(out)
}

/// A message as it is posted: a JSON-RPC one, and, for a 2026-07-28
/// `tools/call`, the arguments its headers repeat ([`mirrored_params`]).
#[derive(Clone, Copy)]
pub struct McpMessage<'a> {
    body: &'a Value,
    mirrored: &'a [(String, String)],
}

impl<'a> McpMessage<'a> {
    pub fn mirroring(body: &'a Value, mirrored: &'a [(String, String)]) -> McpMessage<'a> {
        McpMessage { body, mirrored }
    }
}

impl<'a> From<&'a Value> for McpMessage<'a> {
    fn from(body: &'a Value) -> McpMessage<'a> {
        McpMessage { body, mirrored: &[] }
    }
}

/// What a server that refuses a protocol version says it speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionsNamed {
    /// [`STATELESS_PROTOCOL_VERSION`] among them.
    Stateless,
    /// Others alone.
    Others,
    /// None named: [`DISCOVER`] says.
    Unsaid,
}

/// A refusal's JSON-RPC error, as far as it is ever read: its code, and the
/// versions an [`UNSUPPORTED_VERSION`] names. Never its message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RpcRefusal {
    code: i32,
    versions: Option<VersionsNamed>,
}

/// The most memory a refusal's JSON takes as it is read for its code
/// ([`crate::mcp_held`]): one of [`RESPONSE_MOST`] that is words alone fits;
/// one of tiny objects, some hundred times its length as read, does not.
const REFUSAL_HELD_MOST: usize = 1024 * 1024;

impl RpcRefusal {
    /// The refusal `body` is: none where it is anything else, or holds more
    /// than [`REFUSAL_HELD_MOST`].
    fn read(body: &[u8]) -> Option<RpcRefusal> {
        let said = Held::counted(REFUSAL_HELD_MOST).read(body).ok()?;
        let error = said.get("error")?;
        let code = i32::try_from(error.get("code")?.as_i64()?).ok()?;
        let versions = (i64::from(code) == UNSUPPORTED_VERSION).then(|| match error.pointer("/data/supported").and_then(Value::as_array) {
            None => VersionsNamed::Unsaid,
            Some(versions) if names_stateless(versions) => VersionsNamed::Stateless,
            Some(_) => VersionsNamed::Others,
        });
        Some(RpcRefusal { code, versions })
    }

    /// The refusal in `chunks`, of at most `most` bytes (and never more
    /// than [`RESPONSE_MOST`]: it is read whole for a code) and within
    /// [`REFUSAL_WITHIN`]; none where it is anything else.
    async fn of(mut chunks: BodyChunks, most: usize) -> Option<RpcRefusal> {
        let most = most.min(RESPONSE_MOST);
        let read = async {
            let mut body = Vec::new();
            while let Some(chunk) = chunks.recv().await {
                let chunk = chunk.ok()?;
                if body.len().saturating_add(chunk.len()) > most {
                    return None;
                }
                body.extend_from_slice(&chunk);
            }
            RpcRefusal::read(&body)
        };
        tokio::time::timeout(REFUSAL_WITHIN, read).await.ok().flatten()
    }

    /// It as the answer to the request `id`, in the hub's own words.
    fn answer(&self, id: &Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": self.code, "message": format!("the server refused this request (JSON-RPC error {})", self.code) } })
    }
}

/// How a request to a hosted MCP server proves itself: a sign-in's
/// access token as `Authorization: Bearer`, or an API key in the header its
/// manifest names from [`pill_plugin::integration::REMOTE_MCP_API_KEY_HEADERS`] (after its
/// [`ApiKeyAuthScheme`] in `authorization`, the key bare in any other). Its
/// `Debug` never shows the secret.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct McpAuth<'a> {
    header: &'static str,
    scheme: ApiKeyAuthScheme,
    secret: &'a str,
}

impl std::fmt::Debug for McpAuth<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "McpAuth({}: <sealed>)", self.header)
    }
}

impl<'a> McpAuth<'a> {
    /// A sign-in's access token, as `Authorization: Bearer <token>`.
    pub fn bearer(token: &'a str) -> McpAuth<'a> {
        McpAuth { header: "authorization", scheme: ApiKeyAuthScheme::Bearer, secret: token }
    }

    /// An API key in `header`, held to [`pill_plugin::integration::REMOTE_MCP_API_KEY_HEADERS`]: a
    /// header off the list is never sent, and the key goes as
    /// `Authorization: Bearer` instead. `scheme` is the word before the key
    /// in `authorization`; any other header carries the key bare, so it is
    /// kept as `Bearer` there and two that send the same are equal.
    pub fn api_key(header: &str, scheme: ApiKeyAuthScheme, key: &'a str) -> McpAuth<'a> {
        match remote_mcp_api_key_header(header) {
            Some(header @ "authorization") => McpAuth { header, scheme, secret: key },
            Some(header) => McpAuth { header, scheme: ApiKeyAuthScheme::Bearer, secret: key },
            None => McpAuth::bearer(key),
        }
    }

    /// The same header and scheme, with another secret (a renewed one).
    pub fn with<'b>(&self, secret: &'b str) -> McpAuth<'b> {
        McpAuth { header: self.header, scheme: self.scheme, secret }
    }

    pub fn header(&self) -> &'static str {
        self.header
    }

    pub fn secret(&self) -> &'a str {
        self.secret
    }

    /// The header as it is sent.
    fn pair(&self) -> (String, String) {
        if self.header == "authorization" {
            ("authorization".to_owned(), format!("{} {}", self.scheme.word(), self.secret))
        } else {
            (self.header.to_owned(), self.secret.to_owned())
        }
    }
}

/// A manifest's fixed headers (`runtime.remote_mcp_headers`) put on an MCP
/// request beside the hub's own: checked again here
/// ([`check_remote_mcp_headers`]), and never one the request already
/// carries ([`add_new_headers`]). Refused, the request is never made.
fn add_extra_headers(headers: &mut Vec<(String, String)>, extra: &BTreeMap<String, String>) -> Result<(), String> {
    check_remote_mcp_headers(extra)?;
    add_new_headers(headers, extra)
}

/// Each of `extra` added to `headers`, none in place of or beside one there
/// already (its sign-in's, its session's, in any case) nor `host`, which the
/// connection sets: one that is, and none of them is sent.
fn add_new_headers(headers: &mut Vec<(String, String)>, extra: &BTreeMap<String, String>) -> Result<(), String> {
    for (name, value) in extra {
        if name.eq_ignore_ascii_case("host") || headers.iter().any(|(on, _)| on.eq_ignore_ascii_case(name)) {
            return Err(format!("runtime.remote_mcp_headers names {name:?}, which the request sets itself"));
        }
        headers.push((name.clone(), value.clone()));
    }
    Ok(())
}

/// A JSON-RPC message `POST`ed to a hosted MCP server (Streamable HTTP,
/// 2025-06-18): JSON, accepting JSON or an event stream, the sign-in or API
/// key where there is one ([`McpAuth`]), the session and protocol version
/// once known, and the manifest's fixed headers (`extra_headers`, a
/// [`pill_plugin::integration::RemoteMcpEndpoint`]'s): an error, and
/// nothing sent, where one may not be. A 2026-07-28 message
/// ([`is_stateless`]) goes in no session: its headers are read from its own
/// body ([`stateless_headers`]), so the two never disagree.
pub fn mcp_post_request<'a>(url: &str, auth: Option<McpAuth<'_>>, extra_headers: &BTreeMap<String, String>, session: Option<&str>, protocol: Option<&str>, message: impl Into<McpMessage<'a>>) -> Result<HttpRequest, String> {
    let McpMessage { body: message, mirrored } = message.into();
    check_runtime_public_https("remote_mcp_url", url)?;
    let mut headers = vec![("content-type".to_owned(), "application/json".to_owned()), ("accept".to_owned(), "application/json, text/event-stream".to_owned())];
    if let Some(auth) = auth {
        headers.push(auth.pair());
    }
    if is_stateless(message) {
        headers.extend(stateless_headers(message)?);
        headers.extend_from_slice(mirrored);
    } else {
        headers.extend(session.map(|session| (MCP_SESSION_HEADER.to_owned(), session.to_owned())));
        headers.extend(protocol.map(|protocol| (MCP_PROTOCOL_HEADER.to_owned(), protocol.to_owned())));
    }
    add_extra_headers(&mut headers, extra_headers)?;
    let body = serde_json::to_vec(message).map_err(|err| err.to_string())?;
    Ok(HttpRequest { method: "POST", url: url.to_owned(), headers, body })
}

/// A session's end, said to its server (`DELETE` with its session id), with
/// the same fixed headers its messages carried ([`mcp_post_request`]).
pub fn mcp_delete_request(url: &str, auth: Option<McpAuth<'_>>, extra_headers: &BTreeMap<String, String>, session: &str) -> Result<HttpRequest, String> {
    check_runtime_public_https("remote_mcp_url", url)?;
    let mut headers = vec![(MCP_SESSION_HEADER.to_owned(), session.to_owned())];
    if let Some(auth) = auth {
        headers.push(auth.pair());
    }
    add_extra_headers(&mut headers, extra_headers)?;
    Ok(HttpRequest { method: "DELETE", url: url.to_owned(), headers, body: Vec::new() })
}

/// The data of each event of an event stream (`text/event-stream`), each at
/// most `most` bytes: its `data:` lines joined by line breaks; an event
/// past `most` is dropped whole.
pub fn sse_data(body: &[u8], most: usize) -> Vec<String> {
    let mut reader = SseReader::new(most);
    let mut events = reader.push(body);
    events.extend(reader.finish());
    events
}

/// An event stream read as it comes ([`sse_data`] piece by piece): each
/// event's data as soon as its blank line is read, a line split between
/// two pieces put back together first.
#[derive(Debug, Default)]
pub struct SseReader {
    line: Vec<u8>,
    data: String,
    over: bool,
    /// Passing over the rest of a line too long to keep.
    skip: bool,
    most: usize,
}

impl SseReader {
    /// One whose events are each at most `most` bytes.
    pub fn new(most: usize) -> SseReader {
        SseReader { most, ..SseReader::default() }
    }

    /// The events `bytes` ends.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut events = Vec::new();
        let mut rest = bytes;
        while let Some(at) = rest.iter().position(|b| *b == b'\n') {
            if self.skip {
                self.skip = false;
                self.line.clear();
            } else {
                self.line.extend_from_slice(&rest[..at]);
                let line = std::mem::take(&mut self.line);
                self.take_line(&line, &mut events);
            }
            rest = &rest[at + 1..];
        }
        if self.skip {
            return events;
        }
        if self.line.len().saturating_add(rest.len()) > self.most.saturating_add(16) {
            // A line past every event's bound is never kept: the rest of
            // it is passed over, and its event dropped.
            self.over = true;
            self.skip = true;
            self.line.clear();
        } else {
            self.line.extend_from_slice(rest);
        }
        events
    }

    /// The last event, where the stream ended without its blank line.
    pub fn finish(mut self) -> Vec<String> {
        let mut events = Vec::new();
        if !self.skip && !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            self.take_line(&line, &mut events);
        }
        self.end(&mut events);
        events
    }

    fn take_line(&mut self, line: &[u8], events: &mut Vec<String>) {
        let text = String::from_utf8_lossy(line);
        let line = text.strip_suffix('\r').unwrap_or(&text);
        if line.is_empty() {
            self.end(events);
            return;
        }
        let Some(rest) = line.strip_prefix("data:") else { return };
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        if !self.data.is_empty() {
            self.data.push('\n');
        }
        if self.data.len() + rest.len() > self.most {
            self.over = true;
        } else if !self.over {
            self.data.push_str(rest);
        }
    }

    fn end(&mut self, events: &mut Vec<String>) {
        if !self.over && !self.data.is_empty() {
            events.push(std::mem::take(&mut self.data));
        }
        self.data.clear();
        self.over = false;
    }
}

/// Whether a JSON-RPC message is a response (an answer to a request).
fn is_answer(message: &Value) -> bool {
    message.get("method").is_none() && message.get("id").is_some_and(|id| !id.is_null()) && (message.get("result").is_some() || message.get("error").is_some())
}

/// Splits what a hosted MCP server said into the answers and everything
/// else.
fn sort_messages(said: Value, posted: &mut McpPosted) {
    let items = match said {
        Value::Array(items) => items,
        one => vec![one],
    };
    for item in items {
        if is_answer(&item) {
            posted.answers.push(item);
        } else if item.is_object() {
            posted.notices.push(item);
        }
    }
}

/// What a hosted server answered a message with, its head and any JSON body
/// read; an event stream's events are still to come (`events`).
struct Answered<'h> {
    posted: McpPosted,
    events: Option<McpEvents<'h>>,
}

/// `message` sent to a hosted MCP server and its answer begun: never a
/// redirect, a body of at most `most` bytes, its JSON within `held`. A `401` or `404` is said in
/// [`McpPosted::status`]; any other status outside 2xx is an error that says
/// only the status, and a `400`'s JSON-RPC code ([`failure::refused`]),
/// `refused` told of it and its `Retry-After` first. A 2026-07-28 request
/// refused with a JSON-RPC error (`400`, or `404` for a method the server
/// does not know) is answered with that error's code
/// ([`McpPosted::refused_code`]).
#[allow(clippy::too_many_arguments)]
async fn post_message<'h, T: Transport + Sync>(transport: &T, url: &str, auth: Option<McpAuth<'_>>, extra_headers: &BTreeMap<String, String>, session: Option<&str>, protocol: Option<&str>, message: McpMessage<'_>, most: usize, held: &'h mut Held, refused: impl Fn(u16, Option<&str>)) -> Result<Answered<'h>, String> {
    let at = shown(url);
    let stateless = is_stateless(message.body);
    let (response, chunks) = transport.open(mcp_post_request(url, auth, extra_headers, session, protocol, message)?).await?;
    no_redirect(&response, &at)?;
    let session_id = response.headers_named(MCP_SESSION_HEADER).next().map(str::trim).filter(|_| !stateless).filter(|id| (1..=MCP_SESSION_ID_MOST).contains(&id.len()) && id.bytes().all(|b| (0x21..=0x7e).contains(&b))).map(str::to_owned);
    let mut posted = McpPosted { status: response.status, session_id, ..McpPosted::default() };
    if posted.unauthorized() || (posted.session_gone() && !stateless) {
        return Ok(Answered { posted, events: None });
    }
    if !(200..300).contains(&response.status) {
        let said = if matches!(response.status, 400 | 404) { RpcRefusal::of(chunks, most).await } else { None };
        if let (true, Some(said), Some(id)) = (stateless, said, awaited(message.body)) {
            posted.answers.push(said.answer(id));
        }
        if posted.session_gone() || !posted.answers.is_empty() {
            return Ok(Answered { posted, events: None });
        }
        refused(response.status, response.headers_named("retry-after").next().map(str::trim));
        return Err(said.map_or_else(|| failure::answered(&at, response.status), |said| failure::refused(&at, response.status, said.code, said.versions)));
    }
    let mut body = McpEvents { chunks, reader: SseReader::new(most), read: 0, most, at, held };
    let kind = response.headers_named("content-type").next().unwrap_or_default().to_ascii_lowercase();
    if kind.starts_with("text/event-stream") {
        return Ok(Answered { posted, events: Some(body) });
    }
    let mut whole = Vec::new();
    while let Some(chunk) = body.chunk().await? {
        whole.extend_from_slice(&chunk);
    }
    if !whole.iter().all(u8::is_ascii_whitespace) {
        let said = body.held.read(&whole).map_err(|why| match why {
            Unread::NotJson => failure::not_json(&body.at),
            Unread::TooMuch => failure::too_dense(&body.at),
        })?;
        sort_messages(said, &mut posted);
    }
    Ok(Answered { posted, events: None })
}

/// An event stream's messages, read as they come; let go, its connection
/// closes ([`BodyChunks`]).
struct McpEvents<'h> {
    chunks: BodyChunks,
    reader: SseReader,
    read: usize,
    most: usize,
    at: String,
    held: &'h mut Held,
}

impl McpEvents<'_> {
    /// The body's next piece, the whole held to `most` bytes; none at its end.
    async fn chunk(&mut self) -> Result<Option<Vec<u8>>, String> {
        let Some(chunk) = self.chunks.recv().await.transpose()? else { return Ok(None) };
        self.read = self.read.saturating_add(chunk.len());
        if self.read > self.most {
            return Err(failure::too_long(&self.at, self.most));
        }
        Ok(Some(chunk))
    }

    /// The JSON-RPC messages the next piece of the stream ends, a batch's
    /// each on its own; none once the stream has ended.
    async fn next(&mut self) -> Result<Option<Vec<Value>>, String> {
        let events = match self.chunk().await? {
            Some(chunk) => self.reader.push(&chunk),
            // The last event, where it ended without its blank line; the
            // reader left has none.
            None => match std::mem::take(&mut self.reader).finish() {
                last if last.is_empty() => return Ok(None),
                last => last,
            },
        };
        let mut messages = Vec::new();
        for data in events {
            match self.held.read(data.as_bytes()) {
                Ok(Value::Array(items)) => messages.extend(items),
                Ok(said) => messages.push(said),
                Err(Unread::NotJson) => {}
                Err(Unread::TooMuch) => return Err(failure::too_dense(&self.at)),
            }
        }
        Ok(Some(messages))
    }
}

/// The id a message's own answer carries: a request's, none for a
/// notification, a response or a batch.
fn awaited(message: &Value) -> Option<&Value> {
    message.get("method").and(message.get("id")).filter(|id| !id.is_null())
}

/// One message to a hosted MCP server through `transport`: a JSON body, or an
/// event stream read until the message's own answer comes (a request's: a
/// server may hold the stream open after it, or say other things first,
/// [`McpPosted::notices`]) or it ends. Every bound of [`post_message`]
/// holds. `extra_headers`: as [`mcp_post_request`] sends them.
#[allow(clippy::too_many_arguments)]
pub async fn mcp_post<'m, T: Transport + Sync>(transport: &T, url: &str, auth: Option<McpAuth<'_>>, extra_headers: &BTreeMap<String, String>, session: Option<&str>, protocol: Option<&str>, message: impl Into<McpMessage<'m>>, most: usize) -> Result<McpPosted, String> {
    mcp_post_held(transport, url, auth, extra_headers, session, protocol, message, most, &mut Held::whole()).await
}

/// [`mcp_post`], what its answer's JSON may take in memory held to `held`
/// too: past it, the answer is refused ([`failure::too_dense`]).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn mcp_post_held<'m, T: Transport + Sync>(transport: &T, url: &str, auth: Option<McpAuth<'_>>, extra_headers: &BTreeMap<String, String>, session: Option<&str>, protocol: Option<&str>, message: impl Into<McpMessage<'m>>, most: usize, held: &mut Held) -> Result<McpPosted, String> {
    let message = message.into();
    let Answered { mut posted, events } = post_message(transport, url, auth, extra_headers, session, protocol, message, most, held, |_, _| ()).await?;
    let Some(mut events) = events else { return Ok(posted) };
    let wanted = awaited(message.body);
    let mut answered = false;
    while !answered {
        let Some(items) = events.next().await? else { break };
        for item in items {
            answered |= is_answer(&item) && wanted.is_some() && item.get("id") == wanted;
            sort_messages(item, &mut posted);
        }
    }
    Ok(posted)
}

/// The words a hosted server's transport failure is written with: what
/// writes one ([`HyperTransport`], [`public_addresses`], [`mcp_post`],
/// [`mcp_post_answering`]) and what reads its kind back
/// ([`PostFailure::of`]) both take them from here, so one reworded can
/// never leave a failure classed (and retried) as something else.
pub mod failure {
    use std::time::Duration;

    /// `<at> answered <status>`: the status is the last word.
    pub const ANSWERED: &str = " answered ";
    /// `TLS to <at> …`: the handshake failed or ran out of time.
    pub const TLS_TO: &str = "TLS to ";
    /// `<at> did not answer within <n> s`.
    pub const NOT_ANSWERED_WITHIN: &str = " did not answer within ";
    /// `<at> did not finish its answer in time`.
    pub const UNFINISHED: &str = " did not finish its answer in time";
    /// `<host> did not resolve within <n> s`.
    pub const NOT_RESOLVED_WITHIN: &str = " did not resolve within ";
    /// `<at> could not be reached`.
    pub const UNREACHED: &str = " could not be reached";
    /// `<host> does not resolve`.
    pub const UNRESOLVED: &str = " does not resolve";
    /// `<at> answered with more than <n> bytes`.
    pub const TOO_LONG: &str = " answered with more than ";
    /// `<at> answered with neither JSON nor an event stream`.
    pub const NOT_JSON: &str = " answered with neither JSON nor an event stream";
    /// `<at> broke off its answer…`.
    pub const BROKE_OFF: &str = " broke off its answer";

    pub fn answered(at: &str, status: u16) -> String {
        format!("{at}{ANSWERED}{status}")
    }

    /// `<at> refused it with JSON-RPC error <code>[ (…)] and answered
    /// <status>`: the status is still the last word.
    pub const REFUSED_WITH: &str = " refused it with JSON-RPC error ";
    const SPEAKS_STATELESS: &str = " (it speaks 2026-07-28)";
    const SPEAKS_UNSAID: &str = " (it does not say what it speaks)";

    /// A refusal said by its JSON-RPC code, never by its server's words.
    pub fn refused(at: &str, status: u16, code: i32, versions: Option<super::VersionsNamed>) -> String {
        let speaks = match versions {
            Some(super::VersionsNamed::Stateless) => SPEAKS_STATELESS,
            Some(super::VersionsNamed::Unsaid) => SPEAKS_UNSAID,
            Some(super::VersionsNamed::Others) | None => "",
        };
        format!("{at}{REFUSED_WITH}{code}{speaks} and{ANSWERED}{status}")
    }

    /// The JSON-RPC code a refusal said, where it said one.
    pub fn code(why: &str) -> Option<i32> {
        why.rsplit_once(REFUSED_WITH)?.1.split(' ').next()?.parse().ok()
    }

    /// What a server that refused the version it was spoken to in (`400`,
    /// [`super::UNSUPPORTED_VERSION`]) says it speaks; none of any other
    /// failure.
    pub fn versions_named(why: &str) -> Option<super::VersionsNamed> {
        if super::PostFailure::of(why) != super::PostFailure::Status(400) || code(why).map(i64::from) != Some(super::UNSUPPORTED_VERSION) {
            return None;
        }
        let said = why.rsplit_once(REFUSED_WITH)?.1;
        Some(if said.contains(SPEAKS_STATELESS) {
            super::VersionsNamed::Stateless
        } else if said.contains(SPEAKS_UNSAID) {
            super::VersionsNamed::Unsaid
        } else {
            super::VersionsNamed::Others
        })
    }

    /// How a failure is logged: its category, and its JSON-RPC code where it
    /// said one.
    pub fn logged(why: &str) -> String {
        let kind = super::PostFailure::of(why).kind();
        code(why).map_or_else(|| kind.to_owned(), |code| format!("{kind} code={code}"))
    }

    /// [`logged`], as an outward action's summary says it to a person.
    pub fn told(why: &str) -> String {
        let kind = super::PostFailure::of(why).kind();
        code(why).map_or_else(|| kind.to_owned(), |code| format!("{kind}, JSON-RPC error {code}"))
    }

    /// Whether a server surely refused a request before any of it ran: a
    /// `400` that says why in a JSON-RPC code for the message itself (what
    /// its sender can do, its version, its headers, its shape). Any other
    /// failure may have come once it had begun.
    pub fn never_ran(why: &str) -> bool {
        let of_the_message = [super::MISSING_CAPABILITY, super::UNSUPPORTED_VERSION, super::HEADER_MISMATCH, crate::mcp_proxy::MCP_INVALID_REQUEST, crate::mcp_proxy::MCP_INVALID_PARAMS];
        super::PostFailure::of(why) == super::PostFailure::Status(400) && code(why).is_some_and(|code| of_the_message.contains(&i64::from(code)))
    }

    pub fn tls_failed(at: &str) -> String {
        format!("{TLS_TO}{at} failed")
    }

    pub fn tls_too_slow(at: &str, within: Duration) -> String {
        format!("{TLS_TO}{at} did not finish within {} s", within.as_secs())
    }

    pub fn not_answered_within(at: &str, within: Duration) -> String {
        format!("{at}{NOT_ANSWERED_WITHIN}{} s", within.as_secs())
    }

    pub fn unfinished(at: &str) -> String {
        format!("{at}{UNFINISHED}")
    }

    pub fn not_resolved_within(host: &str, within: Duration) -> String {
        format!("{host}{NOT_RESOLVED_WITHIN}{} s", within.as_secs())
    }

    pub fn unreached(at: &str) -> String {
        format!("{at}{UNREACHED}")
    }

    pub fn unresolved(host: &str) -> String {
        format!("{host}{UNRESOLVED}")
    }

    pub fn too_long(at: &str, most: usize) -> String {
        format!("{at}{TOO_LONG}{most} bytes")
    }

    /// A body whose JSON holds more than is kept of one answer
    /// (`crate::mcp_held`), however few its bytes: too long, of another
    /// measure.
    pub fn too_dense(at: &str) -> String {
        format!("{at}{TOO_LONG}pill can hold of one answer")
    }

    /// A list with pages left unread, as many of its tools read as ever are:
    /// too long, as a whole.
    pub fn list_too_long(at: &str) -> String {
        format!("{at}{TOO_LONG}pill reads of one list")
    }

    /// Why a body read to `most` bytes ([`http_body_util::Limited`]) was not:
    /// past them, which is the server's answer, the same if asked again; or
    /// broken off, which is the connection's.
    pub fn unread(at: &str, most: usize, err: &(dyn std::error::Error + Send + Sync + 'static)) -> String {
        if err.is::<http_body_util::LengthLimitError>() {
            too_long(at, most)
        } else {
            broke_off(at)
        }
    }

    pub fn not_json(at: &str) -> String {
        format!("{at}{NOT_JSON}")
    }

    pub fn broke_off(at: &str) -> String {
        format!("{at}{BROKE_OFF}")
    }
}

/// How a hosted server's message failed, read from the error
/// [`mcp_post`] or [`mcp_post_answering`] (and the transport under them)
/// gave: coarse enough to log, never the address or anything it carried,
/// and enough to know whether an idempotent message may be sent once more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostFailure {
    /// Waited on past its time: resolving, connecting or answering.
    Timeout,
    /// No connection: the name did not resolve, or no address took it.
    Connect,
    /// The TLS handshake failed or took too long.
    Tls,
    /// An answer outside 2xx (`401` and `404` are never errors: they come
    /// back as [`McpPosted::status`]).
    Status(u16),
    /// An answer too long, or neither JSON nor an event stream.
    Body,
    /// The connection broke off mid-answer.
    Transport,
    /// Refused before it went (an address that is not a public `https://`
    /// one, a redirect) or anything not recognised: never sent again.
    Refused,
}

impl PostFailure {
    /// The failure an error says, read by the very words [`failure`]
    /// writes it with; anything else is [`PostFailure::Refused`].
    pub fn of(why: &str) -> PostFailure {
        if let Some(status) = why.rsplit_once(failure::ANSWERED).and_then(|(_, status)| status.parse::<u16>().ok()) {
            return PostFailure::Status(status);
        }
        if why.starts_with(failure::TLS_TO) {
            return PostFailure::Tls;
        }
        if why.contains(failure::NOT_ANSWERED_WITHIN) || why.contains(failure::UNFINISHED) || why.contains(failure::NOT_RESOLVED_WITHIN) {
            return PostFailure::Timeout;
        }
        if why.ends_with(failure::UNREACHED) || why.ends_with(failure::UNRESOLVED) {
            return PostFailure::Connect;
        }
        if why.contains(failure::TOO_LONG) || why.contains(failure::NOT_JSON) {
            return PostFailure::Body;
        }
        if why.contains(failure::BROKE_OFF) {
            return PostFailure::Transport;
        }
        PostFailure::Refused
    }

    /// Its category as logged: a fixed word.
    pub fn kind(self) -> &'static str {
        match self {
            PostFailure::Timeout => "timeout",
            PostFailure::Connect => "connect",
            PostFailure::Tls => "tls",
            PostFailure::Status(500..=599) => "http_5xx",
            PostFailure::Status(400..=499) => "http_4xx",
            PostFailure::Status(_) => "http",
            PostFailure::Body => "body",
            PostFailure::Transport => "transport",
            PostFailure::Refused => "refused",
        }
    }

    /// Whether an idempotent message (a list) that met it may be sent once
    /// more: a timeout, a network or TLS failure, a `429` or a `5xx`; never
    /// another `4xx`, a body refused or a refusal.
    pub fn retryable(self) -> bool {
        match self {
            PostFailure::Timeout | PostFailure::Connect | PostFailure::Tls | PostFailure::Transport => true,
            PostFailure::Status(status) => status == 429 || (500..=599).contains(&status),
            PostFailure::Body | PostFailure::Refused => false,
        }
    }
}

/// What the hub answers of a hosted server's own requests itself, as they
/// come in the answer to one of its caller's messages
/// ([`mcp_post_answering`]): an elicitation (`crate::remote_mcp_elicit`).
pub trait ServerRequests: Send + Sync {
    /// Whether the hub answers this request itself: it is then never
    /// passed on to the caller.
    fn answers(&self, request: &Value) -> bool;
    /// The JSON-RPC response to `request`, posted back to its server.
    fn answer<'a>(&'a self, request: &'a Value) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>>;
    /// The bearer an answer is posted with, asked for just before it goes
    /// (an answer can wait on the owner long enough for the call's own to
    /// run out): `refused` is the one the server just refused (`401`),
    /// to be renewed, else none. `None` keeps the one in use. Left to
    /// itself: always the call's own.
    fn bearer<'a>(&'a self, refused: Option<&'a str>) -> Pin<Box<dyn Future<Output = Option<String>> + Send + 'a>> {
        let _ = refused;
        Box::pin(std::future::ready(None))
    }
    /// Told where the message itself was answered outside 2xx (never a `401`
    /// or `404`): its status, and how long its `Retry-After` says to wait.
    /// The error that comes back says the status alone.
    fn refused(&self, status: u16, retry_after: Option<&str>) {
        let _ = (status, retry_after);
    }
}

/// [`mcp_post`], its answer read as it comes ([`Transport::open`]): each
/// request of the server's own that `requests` answers ([`ServerRequests`])
/// answered as it is said, on a `POST` of its own in the same session,
/// while the server holds this answer open waiting on it, and never passed
/// on. Each answer goes under the bearer [`ServerRequests::bearer`] gives
/// as it is about to go, and once more under a renewed one where the
/// server refuses it (`401`). The stream is let go once the message's own
/// answer is read (a request's), or as it ends. Every bound of
/// [`mcp_post`] holds: every frame and the whole at most `most` bytes, no
/// redirect. Each answer carries `extra_headers` too, as the message did.
/// A 2026-07-28 server asks in its result ([`asks_for_input`]), never so: a
/// request of its own there is answered by nothing, and is among
/// [`McpPosted::notices`].
#[allow(clippy::too_many_arguments)]
pub async fn mcp_post_answering<'m, T: Transport + Sync>(transport: &T, url: &str, auth: Option<McpAuth<'_>>, extra_headers: &BTreeMap<String, String>, session: Option<&str>, protocol: Option<&str>, message: impl Into<McpMessage<'m>>, most: usize, requests: &dyn ServerRequests) -> Result<McpPosted, String> {
    let message = message.into();
    let stateless = is_stateless(message.body);
    let mut held = Held::whole();
    let Answered { mut posted, events } = post_message(transport, url, auth, extra_headers, session, protocol, message, most, &mut held, |status, retry_after| requests.refused(status, retry_after)).await?;
    let Some(mut events) = events else { return Ok(posted) };
    // Where an answer to the server's request goes: the session it named
    // now, else the one this message went in.
    let answering = posted.session_id.clone().or_else(|| session.map(str::to_owned));
    let wanted = awaited(message.body);
    // An answer goes in the call's own header, its secret renewed as it goes.
    let header = auth.unwrap_or(McpAuth::bearer(""));
    let mut answering_bearer = auth.map(|auth| auth.secret().to_owned());
    let mut answered = false;
    while !answered {
        let Some(items) = events.next().await? else { break };
        for item in items {
            let asks = item.get("method").is_some() && item.get("id").is_some_and(|id| !id.is_null());
            if asks && !stateless && requests.answers(&item) {
                let reply = requests.answer(&item).await;
                // Under a sign-in fresh as it goes, never one that ran
                // out while the owner was asked.
                if let Some(fresh) = requests.bearer(None).await {
                    answering_bearer = Some(fresh);
                }
                // Its own answer is an empty `202`: what comes back is
                // let go, and the server says on this stream how the
                // call went. Refused its token: renewed, and sent once
                // more.
                let sent = mcp_post(transport, url, answering_bearer.as_deref().map(|secret| header.with(secret)), extra_headers, answering.as_deref(), protocol, &reply, most).await;
                if sent.as_ref().is_ok_and(McpPosted::unauthorized) {
                    if let Some(fresh) = requests.bearer(answering_bearer.as_deref()).await {
                        answering_bearer = Some(fresh);
                        let _ = mcp_post(transport, url, answering_bearer.as_deref().map(|secret| header.with(secret)), extra_headers, answering.as_deref(), protocol, &reply, most).await;
                    }
                }
                continue;
            }
            answered |= is_answer(&item) && wanted.is_some() && item.get("id") == wanted;
            sort_messages(item, &mut posted);
        }
    }
    Ok(posted)
}

/// The most read of what a server answers a session's end with, before its
/// connection is let go.
const DELETED_MOST: usize = 16 * 1024;

/// A session's end, said to its server; whatever it answers is let go, and
/// past [`DELETED_MOST`] is not read.
pub async fn mcp_delete<T: Transport + Sync>(transport: &T, url: &str, auth: Option<McpAuth<'_>>, extra_headers: &BTreeMap<String, String>, session: &str) {
    if let Ok(request) = mcp_delete_request(url, auth, extra_headers, session) {
        let Ok((_, mut chunks)) = transport.open(request).await else { return };
        let mut read = 0usize;
        while let Some(Ok(chunk)) = chunks.recv().await {
            read = read.saturating_add(chunk.len());
            if read >= DELETED_MOST {
                return;
            }
        }
    }
}

/// A server that speaks 2026-07-28 alone, for every path's tests: as strict
/// of a request as MCP's own SDK's (2.6.0, `legacy: 'reject'`), and that
/// SDK's own, where it is installed ([`strict::Sdk`]).
#[cfg(test)]
pub(crate) mod strict {
    use std::sync::Mutex;

    use super::*;

    /// What it says in every refusal's words, never to be said on.
    pub(crate) const ECHOED: &str = "Bearer at-echoed-0123456789";
    pub(crate) const TOKENS_AT: &str = "https://auth.example.com/token";

    type Tool = Box<dyn Fn(&Value, usize) -> Value + Send + Sync>;

    pub(crate) struct Strict {
        pub(crate) seen: Mutex<Vec<HttpRequest>>,
        /// Whether it names what it speaks as it refuses a version.
        pub(crate) names: bool,
        /// The one token it takes; none: any, or none.
        pub(crate) takes: Mutex<Option<String>>,
        /// The token a renewal gives, where it is not the one it takes.
        pub(crate) renews: Mutex<Option<String>>,
        /// Its tools, by page.
        pub(crate) pages: Mutex<Vec<Vec<Value>>>,
        /// What a call is answered with (its result), by its `params` and how
        /// many calls came before it.
        tool: Tool,
        /// Refuses the version from now on, as one put back to an older
        /// release would.
        pub(crate) reverted: std::sync::atomic::AtomicBool,
        /// How its next calls are turned away, in order (none: that one is
        /// answered).
        pub(crate) turns: Mutex<std::collections::VecDeque<Option<HttpResponse>>>,
    }

    impl Strict {
        pub(crate) fn new(pages: Vec<Vec<Value>>, tool: impl Fn(&Value, usize) -> Value + Send + Sync + 'static) -> Strict {
            Strict { seen: Mutex::default(), names: true, takes: Mutex::default(), renews: Mutex::default(), pages: Mutex::new(pages), tool: Box::new(tool), reverted: Default::default(), turns: Mutex::default() }
        }

        /// A refusal of the version, as [`Strict::turns`] gives it.
        pub(crate) fn unspoken() -> HttpResponse {
            Strict::refuse(400, &Value::Null, UNSUPPORTED_VERSION, json!({ "supported": ["2025-11-25"] }))
        }

        pub(crate) fn requests(&self) -> Vec<HttpRequest> {
            self.seen.lock().unwrap().clone()
        }

        /// What it was sent, by method (a renewal as `renew`).
        pub(crate) fn methods(&self) -> Vec<String> {
            self.requests().iter().map(|request| if request.url == TOKENS_AT { "renew".to_owned() } else { serde_json::from_slice::<Value>(&request.body).ok().and_then(|body| body["method"].as_str().map(str::to_owned)).unwrap_or_else(|| request.method.to_owned()) }).collect()
        }

        pub(crate) fn bodies(&self, method: &str) -> Vec<Value> {
            self.requests().iter().filter_map(|request| serde_json::from_slice::<Value>(&request.body).ok()).filter(|body| body["method"] == method).collect()
        }

        /// Every request after the first, `initialize`, was whole on its own:
        /// in no session, none opened or ended, `clientCapabilities` as
        /// `forms` says.
        pub(crate) fn assert_stateless(&self, forms: impl Fn(&str) -> bool) {
            for request in self.requests().iter().filter(|request| request.url != TOKENS_AT) {
                assert_eq!(request.method, "POST", "no session to end");
                assert_eq!(request.header(MCP_SESSION_HEADER), None);
                let body: Value = serde_json::from_slice(&request.body).unwrap();
                let method = body["method"].as_str().unwrap();
                assert_ne!(method, "notifications/initialized");
                if method == "initialize" {
                    assert!(request.header(MCP_METHOD_HEADER).is_none() && !is_stateless(&body));
                    continue;
                }
                assert_eq!((request.header(MCP_PROTOCOL_HEADER), request.header(MCP_METHOD_HEADER)), (Some(STATELESS_PROTOCOL_VERSION), Some(method)));
                let can = if forms(method) { json!({ "elicitation": { "form": {} } }) } else { json!({}) };
                assert_eq!(body["params"][META][META_CLIENT_CAPABILITIES], can, "{method}");
            }
        }

        fn refuse(status: u16, id: &Value, code: i64, data: Value) -> HttpResponse {
            let mut error = json!({ "code": code, "message": format!("no: {ECHOED}") });
            if !data.is_null() {
                error["data"] = data;
            }
            Strict::says(status, json!({ "jsonrpc": "2.0", "id": id, "error": error }))
        }

        fn says(status: u16, body: Value) -> HttpResponse {
            // A session id of its own is nothing to a stateless client.
            HttpResponse { status, headers: vec![("content-type".into(), "application/json".into()), (MCP_SESSION_HEADER.into(), "never-kept".into())], body: body.to_string().into_bytes() }
        }

        fn answer(&self, request: &HttpRequest) -> HttpResponse {
            if request.url == TOKENS_AT {
                let token = self.renews.lock().unwrap().clone().or_else(|| self.takes.lock().unwrap().clone()).unwrap_or_default();
                return Strict::says(200, json!({ "access_token": token, "token_type": "Bearer", "refresh_token": "rt-2-0123456789", "expires_in": 3600 }));
            }
            if self.takes.lock().unwrap().as_ref().is_some_and(|token| request.header("authorization") != Some(format!("Bearer {token}").as_str())) {
                return HttpResponse { status: 401, ..HttpResponse::default() };
            }
            if request.method != "POST" {
                return HttpResponse { status: 405, ..HttpResponse::default() };
            }
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let (id, method, params) = (&body["id"], body["method"].as_str().unwrap_or_default(), &body["params"]);
            if !is_stateless(&body) || self.reverted.load(std::sync::atomic::Ordering::SeqCst) {
                if id.is_null() {
                    return HttpResponse { status: 202, ..HttpResponse::default() };
                }
                return Strict::refuse(400, id, UNSUPPORTED_VERSION, if self.names { json!({ "supported": [STATELESS_PROTOCOL_VERSION], "requested": params["protocolVersion"] }) } else { Value::Null });
            }
            if method == "tools/call" {
                if let Some(turned) = self.turns.lock().unwrap().pop_front().flatten() {
                    return turned;
                }
            }
            let named = NAMED_BY.iter().find(|(named, _)| *named == method).and_then(|(_, by)| params[*by].as_str());
            let mut headers = vec![(MCP_PROTOCOL_HEADER.to_owned(), STATELESS_PROTOCOL_VERSION.to_owned()), (MCP_METHOD_HEADER.to_owned(), method.to_owned())];
            headers.extend(named.map(|name| (MCP_NAME_HEADER.to_owned(), header_value(name))));
            headers.extend(mirrored_params(&self.pages.lock().unwrap().concat(), &body).unwrap());
            if headers.iter().any(|(name, value)| request.header(name) != Some(value.as_str())) {
                return Strict::refuse(400, id, HEADER_MISMATCH, Value::Null);
            }
            let whole = |mut result: Value| {
                result.as_object_mut().unwrap().entry("resultType").or_insert_with(|| "complete".into());
                Strict::says(200, json!({ "jsonrpc": "2.0", "id": id, "result": result }))
            };
            match method {
                DISCOVER => whole(json!({
                    "supportedVersions": [STATELESS_PROTOCOL_VERSION],
                    "capabilities": { "tools": { "listChanged": true }, "logging": {}, "resources": { "subscribe": true } },
                    "instructions": "Read first.",
                    META: { META_SERVER_INFO: { "name": "strict", "version": "9" } },
                })),
                "tools/list" => {
                    let pages = self.pages.lock().unwrap();
                    let at = params["cursor"].as_str().map_or(0, |cursor| cursor.parse().unwrap());
                    let mut result = json!({ "tools": pages[at], "ttlMs": 0, "cacheScope": "private" });
                    if at + 1 < pages.len() {
                        result["nextCursor"] = json!((at + 1).to_string());
                    }
                    whole(result)
                }
                "tools/call" => {
                    let result = (self.tool)(params, self.bodies("tools/call").len() - 1);
                    let elicits = result["inputRequests"].as_object().is_some_and(|asked| asked.values().any(|asked| asked["method"] == "elicitation/create"));
                    if elicits && params[META][META_CLIENT_CAPABILITIES].pointer("/elicitation/form").is_none() {
                        return Strict::refuse(400, id, MISSING_CAPABILITY, Value::Null);
                    }
                    whole(result)
                }
                _ => Strict::refuse(404, id, -32601, Value::Null),
            }
        }
    }

    impl Transport for Strict {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            self.seen.lock().unwrap().push(request.clone());
            Ok(self.answer(&request))
        }
    }

    /// The SDK's own server (`tests/fixtures/mcp-sdk-server.mjs`), run by
    /// `node` in the folder `PILL_MCP_SDK_DIR` names, where the SDK is
    /// installed: whatever address a request is for goes to it.
    pub(crate) struct Sdk {
        _server: tokio::process::Child,
        at: String,
        pub(crate) seen: Mutex<Vec<(HttpRequest, u16)>>,
    }

    impl Sdk {
        pub(crate) async fn start(legacy: &str) -> Sdk {
            use tokio::io::AsyncBufReadExt as _;
            let folder = std::env::var("PILL_MCP_SDK_DIR").expect("PILL_MCP_SDK_DIR names a folder with the SDK installed");
            let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp-sdk-server.mjs");
            let mut server = tokio::process::Command::new("node").arg(script).current_dir(folder).env("LEGACY", legacy).stdout(std::process::Stdio::piped()).kill_on_drop(true).spawn().expect("node");
            let port = tokio::io::BufReader::new(server.stdout.take().unwrap()).lines().next_line().await.unwrap().expect("its port");
            Sdk { _server: server, at: format!("127.0.0.1:{port}"), seen: Mutex::default() }
        }

        pub(crate) fn methods(&self) -> Vec<(String, u16)> {
            self.seen.lock().unwrap().iter().map(|(request, status)| (request.header(MCP_METHOD_HEADER).map_or_else(|| serde_json::from_slice::<Value>(&request.body).ok().and_then(|body| body["method"].as_str().map(str::to_owned)).unwrap_or_else(|| request.method.to_owned()), str::to_owned), *status)).collect()
        }
    }

    impl Transport for Sdk {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let line = tokio::net::TcpStream::connect(&self.at).await.map_err(|err| err.to_string())?;
            let answer = exchange(line, request.clone(), &self.at, "/mcp", 1024 * 1024, &self.at).await?;
            self.seen.lock().unwrap().push((request, answer.status));
            Ok(answer)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const AT: &str = "https://mcp.example.com/mcp";

    /// Answers from a table, by method and address; records what it was
    /// sent. Anything not in the table is a 404.
    #[derive(Default)]
    struct Mock {
        answers: Mutex<BTreeMap<(String, String), HttpResponse>>,
        seen: Mutex<Vec<HttpRequest>>,
    }

    impl Mock {
        fn on(self, method: &str, url: &str, status: u16, headers: &[(&str, &str)], body: &str) -> Mock {
            let response = HttpResponse { status, headers: headers.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(), body: body.as_bytes().to_vec() };
            self.answers.lock().unwrap().insert((method.to_owned(), url.to_owned()), response);
            self
        }

        fn json(self, url: &str, body: Value) -> Mock {
            self.on("GET", url, 200, &[("content-type", "application/json")], &body.to_string())
        }

        fn seen(&self) -> Vec<HttpRequest> {
            self.seen.lock().unwrap().clone()
        }

        fn urls(&self) -> Vec<String> {
            self.seen().into_iter().map(|request| request.url).collect()
        }
    }

    impl Transport for Mock {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let key = (request.method.to_owned(), request.url.clone());
            self.seen.lock().unwrap().push(request);
            Ok(self.answers.lock().unwrap().get(&key).cloned().unwrap_or(HttpResponse { status: 404, ..HttpResponse::default() }))
        }
    }

    fn block<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(future)
    }

    /// Hosts a sign-in may use, as wide as a manifest can write them: for
    /// the tests of everything but [`SignInHosts`] itself.
    fn anywhere() -> SignInHosts<'static> {
        static WIDE: std::sync::LazyLock<IntegrationPermissions> = std::sync::LazyLock::new(|| network(&["*.com", "*.us", "*.cloud", "*.dev", "*.io", "*.app"]));
        SignInHosts::Network(&WIDE)
    }

    fn network(hosts: &[&str]) -> IntegrationPermissions {
        IntegrationPermissions { network: hosts.iter().map(|host| (*host).to_owned()).collect(), ..IntegrationPermissions::default() }
    }

    const ZOHO: &str = "https://books.zohomcp.com/mcp/message";

    fn zoho() -> Mock {
        Mock::default()
            .on("POST", ZOHO, 401, &[("WWW-Authenticate", r#"Bearer resource_metadata="https://books.zohomcp.com/.well-known/oauth-protected-resource""#)], "")
            .json("https://books.zohomcp.com/.well-known/oauth-protected-resource", json!({ "resource": ZOHO, "authorization_servers": ["https://books.zohomcp.com"] }))
            .json(
                "https://books.zohomcp.com/.well-known/oauth-authorization-server",
                json!({
                    "issuer": "https://books.zohomcp.com",
                    "authorization_endpoint": "https://mcp.zoho.com/mcp-client/abc/zservices/oauth",
                    "token_endpoint": "https://mcp.zoho.com/baas/mcp/v1/oauth/abc/zservices/token",
                    "registration_endpoint": "https://mcp.zoho.com/baas/mcp/v1/oauth/abc/zservices/register",
                    "code_challenge_methods_supported": ["S256"],
                    "token_endpoint_auth_methods_supported": ["none", "client_secret_post"],
                    "response_types_supported": ["code"],
                    "scopes_supported": ["zohobooks.fullaccess.all", "ZohoMCP.tool.execute"]
                }),
            )
    }

    fn run_cloud() -> Mock {
        Mock::default()
            .on("POST", "https://mcp.run.cloud/mcp", 401, &[("www-authenticate", "Bearer")], "")
            .json(
                "https://mcp.run.cloud/.well-known/oauth-protected-resource/mcp",
                json!({ "resource": "https://mcp.run.cloud/mcp", "authorization_servers": ["https://api.run.cloud/api/auth"], "scopes_supported": ["simulators.read", "simulators.write", "apps.read", "apps.write", "builds.read", "builds.write", "offline_access"], "bearer_methods_supported": ["header"] }),
            )
            .json(
                "https://api.run.cloud/.well-known/oauth-authorization-server/api/auth",
                json!({
                    "issuer": "https://api.run.cloud/api/auth",
                    "authorization_endpoint": "https://api.run.cloud/api/auth/oauth2/authorize",
                    "token_endpoint": "https://api.run.cloud/api/auth/oauth2/token",
                    "registration_endpoint": "https://api.run.cloud/api/auth/oauth2/register",
                    "code_challenge_methods_supported": ["S256"],
                    "token_endpoint_auth_methods_supported": ["none", "client_secret_basic", "client_secret_post"]
                }),
            )
    }

    fn courtlistener_server() -> AuthorizationServer {
        read_authorization_server(
            json!({
                "issuer": "https://mcp.courtlistener.com/",
                "authorization_endpoint": "https://mcp.courtlistener.com/authorize",
                "token_endpoint": "https://mcp.courtlistener.com/token",
                "registration_endpoint": "https://mcp.courtlistener.com/register",
                "client_id_metadata_document_supported": true,
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["none", "private_key_jwt"]
            })
            .to_string()
            .as_bytes(),
            "https://mcp.courtlistener.com/.well-known/oauth-authorization-server",
            "https://mcp.courtlistener.com",
        )
        .unwrap()
    }

    fn client() -> RemoteMcpOauthClient {
        RemoteMcpOauthClient {
            registration: RemoteMcpClientRegistration::Auto,
            cimd_url: None,
            client_id: None,
            client_secret: None,
            redirect_uri: "http://127.0.0.1:51122/".into(),
            token_endpoint_auth_method: None,
            read_only_enforcement: ReadOnlyEnforcement::ToolAnnotations,
            token_audiences: vec![],
            allow_issuer_subdomain_audiences: false,
            allow_named_audiences: false,
            allow_resource_origin_audiences: false,
            allow_uuid_audiences: false,
            sibling_audiences: Vec::new(),
            require_granted_scope: false,
            extra_params: BTreeMap::new(),
        }
    }

    /// Run Cloud's issuer, which every token test's endpoint is on.
    const RUN_CLOUD_ISSUER: &str = "https://api.run.cloud/api/auth";

    fn jwt(claims: Value) -> String {
        format!("{}.{}.sig", base64url(br#"{"alg":"none"}"#), base64url(claims.to_string().as_bytes()))
    }

    #[test]
    fn a_resource_is_compared_by_its_canonical_address() {
        for (url, canonical) in [
            ("https://MCP.Example.com", "https://mcp.example.com/"),
            ("https://mcp.example.com/", "https://mcp.example.com/"),
            ("HTTPS://mcp.example.com:443/mcp", "https://mcp.example.com/mcp"),
            ("https://mcp.example.com:8443/MCP/", "https://mcp.example.com:8443/MCP/"),
            ("https://books.zohomcp.com/mcp/message", "https://books.zohomcp.com/mcp/message"),
        ] {
            assert_eq!(canonical_resource(url).as_deref(), Ok(canonical), "{url}");
        }
        for bad in ["http://mcp.example.com/", "https://user@mcp.example.com/", "https://mcp.example.com/?a=1", "https://mcp.example.com/#x", "https://", "https://mcp.example.com:0/", "https://mcp.example.com:99999/"] {
            assert!(canonical_resource(bad).is_err(), "{bad}");
        }
        assert_ne!(canonical_resource("https://mcp.example.com/mcp").unwrap(), canonical_resource("https://mcp.example.com/mcp/").unwrap(), "a non-root path is kept as written");
        assert!(same_origin("https://a.example.com/x", "https://A.example.com:443/y"));
        assert!(!same_origin("https://a.example.com/x", "https://b.example.com/x"));
        assert!(!same_origin("https://a.example.com/x", "https://a.example.com:8443/x"));
        assert_eq!(canonical_issuer("https://mcp.courtlistener.com"), canonical_issuer("https://mcp.courtlistener.com/"));
    }

    #[test]
    fn a_bearer_challenge_is_read_among_others() {
        let zoho = parse_www_authenticate(r#"Bearer resource_metadata="https://books.zohomcp.com/.well-known/oauth-protected-resource""#).unwrap();
        assert_eq!(zoho.resource_metadata.as_deref(), Some("https://books.zohomcp.com/.well-known/oauth-protected-resource"));
        let court = parse_www_authenticate(r#"Bearer scope="openid api wiki email profile", resource_metadata="https://mcp.courtlistener.com/.well-known/oauth-protected-resource""#).unwrap();
        assert_eq!(court.scope.as_deref(), Some("openid api wiki email profile"));
        assert_eq!(court.resource_metadata.as_deref(), Some("https://mcp.courtlistener.com/.well-known/oauth-protected-resource"));
        let both = parse_www_authenticate(r#"Basic realm="x", bearer Error="invalid_token", error_description="a \"quoted\" why", scope=read"#).unwrap();
        assert_eq!((both.error.as_deref(), both.error_description.as_deref(), both.scope.as_deref()), (Some("invalid_token"), Some(r#"a "quoted" why"#), Some("read")));
        assert_eq!(parse_www_authenticate("Bearer"), Some(BearerChallenge::default()));
        assert_eq!(parse_www_authenticate(r#"Basic realm="x""#), None);
        assert_eq!(parse_www_authenticate("Negotiate abc==, Bearer scope=\"a\"").and_then(|c| c.scope), Some("a".into()));
        let first = parse_www_authenticate(r#"Bearer scope="one", scope="two""#).unwrap();
        assert_eq!(first.scope.as_deref(), Some("one"));
    }

    #[test]
    fn protected_resource_metadata_is_looked_for_in_the_specs_order() {
        assert_eq!(
            protected_resource_candidates("https://mcp.run.cloud/mcp", None).unwrap(),
            vec!["https://mcp.run.cloud/.well-known/oauth-protected-resource/mcp", "https://mcp.run.cloud/.well-known/oauth-protected-resource"]
        );
        assert_eq!(protected_resource_candidates("https://mcp.courtlistener.com/", None).unwrap(), vec!["https://mcp.courtlistener.com/.well-known/oauth-protected-resource"]);
        let named = BearerChallenge { resource_metadata: Some("https://mcp.run.cloud/meta".into()), ..BearerChallenge::default() };
        assert_eq!(protected_resource_candidates("https://mcp.run.cloud/mcp", Some(&named)).unwrap(), vec!["https://mcp.run.cloud/meta"]);
        for elsewhere in ["https://evil.example.com/.well-known/oauth-protected-resource", "https://mcp.run.cloud:8443/meta", "http://mcp.run.cloud/meta", "https://127.0.0.1/meta"] {
            let challenge = BearerChallenge { resource_metadata: Some(elsewhere.into()), ..BearerChallenge::default() };
            assert!(protected_resource_candidates("https://mcp.run.cloud/mcp", Some(&challenge)).is_err(), "{elsewhere}");
        }
    }

    #[test]
    fn a_protected_resource_must_name_this_server_exactly() {
        let doc = |resource: &str, servers: Value| json!({ "resource": resource, "authorization_servers": servers }).to_string().into_bytes();
        let ok = read_protected_resource(&doc("https://mcp.run.cloud/mcp", json!(["https://api.run.cloud/api/auth"])), "https://mcp.run.cloud/.well-known/oauth-protected-resource", "https://mcp.run.cloud/mcp").unwrap();
        assert_eq!(ok.resource, "https://mcp.run.cloud/mcp");
        for (resource, servers) in [
            ("https://mcp.run.cloud/", json!(["https://api.run.cloud/api/auth"])),
            ("https://mcp.run.cloud/mcp/", json!(["https://api.run.cloud/api/auth"])),
            ("https://other.example.com/mcp", json!(["https://api.run.cloud/api/auth"])),
            ("https://mcp.run.cloud/mcp", json!([])),
            ("https://mcp.run.cloud/mcp", json!(["http://api.run.cloud/api/auth"])),
            ("https://mcp.run.cloud/mcp", json!(["https://169.254.169.254/latest"])),
            ("https://mcp.run.cloud/mcp", json!(["https://auth.internal/x"])),
        ] {
            assert!(read_protected_resource(&doc(resource, servers.clone()), "https://mcp.run.cloud/x", "https://mcp.run.cloud/mcp").is_err(), "{resource} {servers}");
        }
        let query_only = json!({ "resource": "https://mcp.run.cloud/mcp", "authorization_servers": ["https://api.run.cloud/api/auth"], "bearer_methods_supported": ["query"] }).to_string().into_bytes();
        assert!(read_protected_resource(&query_only, "https://mcp.run.cloud/x", "https://mcp.run.cloud/mcp").is_err());
    }

    #[test]
    fn authorization_server_metadata_is_looked_for_by_path_insertion_then_openid() {
        assert_eq!(
            authorization_server_candidates("https://api.run.cloud/api/auth").unwrap(),
            vec![
                "https://api.run.cloud/.well-known/oauth-authorization-server/api/auth",
                "https://api.run.cloud/.well-known/openid-configuration/api/auth",
                "https://api.run.cloud/api/auth/.well-known/openid-configuration",
            ]
        );
        assert_eq!(
            authorization_server_candidates("https://mcp.courtlistener.com/").unwrap(),
            vec!["https://mcp.courtlistener.com/.well-known/oauth-authorization-server", "https://mcp.courtlistener.com/.well-known/openid-configuration"]
        );
        // Only the third form answers: it is found there.
        let mock = Mock::default().json(
            "https://id.example.com/tenant/.well-known/openid-configuration",
            json!({ "issuer": "https://id.example.com/tenant", "authorization_endpoint": "https://id.example.com/tenant/authorize", "token_endpoint": "https://id.example.com/tenant/token", "code_challenge_methods_supported": ["S256"] }),
        );
        let found = block(discover_authorization_server(&mock, "https://id.example.com/tenant")).unwrap();
        assert_eq!(found.metadata_url, "https://id.example.com/tenant/.well-known/openid-configuration");
        assert_eq!(mock.urls().len(), 3);
    }

    #[test]
    fn an_authorization_server_must_be_the_issuer_asked_for_offer_s256_and_be_public() {
        let base = json!({
            "issuer": "https://api.run.cloud/api/auth",
            "authorization_endpoint": "https://api.run.cloud/api/auth/oauth2/authorize",
            "token_endpoint": "https://api.run.cloud/api/auth/oauth2/token",
            "code_challenge_methods_supported": ["S256"]
        });
        let read = |doc: &Value| read_authorization_server(doc.to_string().as_bytes(), "https://api.run.cloud/.well-known/oauth-authorization-server/api/auth", "https://api.run.cloud/api/auth");
        assert!(read(&base).is_ok());
        let mut changes: Vec<(&str, Value)> = vec![
            ("issuer", json!("https://evil.example.com/api/auth")),
            ("issuer", json!("https://api.run.cloud/api")),
            ("code_challenge_methods_supported", json!(["plain"])),
            ("authorization_endpoint", json!("http://api.run.cloud/authorize")),
            ("token_endpoint", json!("https://10.0.0.5/token")),
            ("registration_endpoint", json!("https://localhost/register")),
            ("response_types_supported", json!(["token"])),
        ];
        changes.push(("token_endpoint", Value::Null));
        for (key, value) in changes {
            let mut doc = base.clone();
            if value.is_null() {
                doc.as_object_mut().unwrap().remove(key);
            } else {
                doc[key] = value.clone();
            }
            assert!(read(&doc).is_err(), "{key} {value}");
        }
        let mut no_s256 = base.clone();
        no_s256.as_object_mut().unwrap().remove("code_challenge_methods_supported");
        assert!(read(&no_s256).is_err());
    }

    #[test]
    fn zohos_sign_in_is_found_from_its_challenge() {
        let mock = zoho();
        let found = block(discover(&mock, ZOHO, anywhere())).unwrap();
        assert_eq!(found.resource, ZOHO);
        assert_eq!(found.server.issuer, "https://books.zohomcp.com");
        assert_eq!(found.server.registration_endpoint.as_deref(), Some("https://mcp.zoho.com/baas/mcp/v1/oauth/abc/zservices/register"));
        assert!(!found.server.client_id_metadata_document_supported);
        assert_eq!(
            mock.urls(),
            vec![ZOHO.to_owned(), "https://books.zohomcp.com/.well-known/oauth-protected-resource".into(), "https://books.zohomcp.com/.well-known/oauth-authorization-server".into()]
        );
        let probe = &mock.seen()[0];
        assert_eq!(probe.method, "POST");
        assert!(probe.header("authorization").is_none(), "the probe carries no token");
        // Auto: no CIMD here, so dynamic registration.
        assert_eq!(plan_client(&client(), &found.server).unwrap(), ClientPlan::Dcr { registration_endpoint: "https://mcp.zoho.com/baas/mcp/v1/oauth/abc/zservices/register".into() });
    }

    #[test]
    fn run_clouds_sign_in_is_found_at_the_well_known_paths() {
        let mock = run_cloud();
        let found = block(discover(&mock, "https://mcp.run.cloud/mcp", anywhere())).unwrap();
        assert_eq!(found.protected.metadata_url, "https://mcp.run.cloud/.well-known/oauth-protected-resource/mcp");
        assert_eq!(found.server.issuer, "https://api.run.cloud/api/auth");
        let read_only = vec!["simulators.read".to_owned(), "apps.read".into(), "builds.read".into(), "offline_access".into()];
        assert_eq!(scopes_to_request(&read_only, found.challenge.as_ref(), &found.protected), read_only);
        assert_eq!(scopes_to_request(&[], found.challenge.as_ref(), &found.protected), found.protected.scopes_supported);
        let challenge = BearerChallenge { scope: Some("a b".into()), ..BearerChallenge::default() };
        assert_eq!(scopes_to_request(&[], Some(&challenge), &found.protected), vec!["a", "b"]);
    }

    /// Whatever a server's metadata names, its sign-in stays on its own origin
    /// and the hosts the manifest names, at the standard port: the issuer
    /// before it is asked anything, then each endpoint used.
    #[test]
    fn a_sign_in_stays_on_the_hosts_its_manifest_names() {
        const MCP: &str = "https://mcp.run.cloud/mcp";
        const META: &str = "https://api.run.cloud/.well-known/oauth-authorization-server/api/auth";
        let with = |key: &str, url: &str| {
            let mut server = json!({
                "issuer": "https://api.run.cloud/api/auth",
                "authorization_endpoint": "https://api.run.cloud/authorize",
                "token_endpoint": "https://api.run.cloud/token",
                "registration_endpoint": "https://api.run.cloud/register",
                "revocation_endpoint": "https://api.run.cloud/revoke",
                "code_challenge_methods_supported": ["S256"]
            });
            server[key] = json!(url);
            run_cloud().json(META, server)
        };
        let named = network(&["mcp.run.cloud", "api.run.cloud"]);
        let found = |mock: &Mock, permissions: &IntegrationPermissions| block(discover(mock, MCP, SignInHosts::Network(permissions)));
        assert!(found(&run_cloud(), &named).is_ok());
        assert!(found(&run_cloud(), &network(&["*.run.cloud"])).is_ok(), "a wildcard names it");

        // The issuer's host not named: refused with nothing sent there.
        for hosts in [&[][..], &["mcp.run.cloud"], &["run.cloud"], &["*.api.run.cloud"]] {
            let mock = run_cloud();
            let why = found(&mock, &network(hosts)).unwrap_err();
            assert_eq!(why, "the server names its sign-in server at `https://api.run.cloud/api/auth`, on another host than its own: refused. If the server does sign in there, add `api.run.cloud` to permissions.network in the plugin's manifest", "{hosts:?}");
            assert!(!mock.urls().iter().any(|url| url.starts_with("https://api.run.cloud")), "{hosts:?}: {:?}", mock.urls());
        }
        // Each endpoint elsewhere: refused, saying which.
        for key in ["authorization_endpoint", "token_endpoint", "registration_endpoint"] {
            for url in ["https://evil.example.com/x", "https://api.run.cloud.evil.example.com/x", "https://api.run.cloud:8443/x"] {
                let why = found(&with(key, url), &named).unwrap_err();
                assert!(why.contains(&format!("the server names its {key}")), "{key} {url}: {why}");
                // Told to add a host only where that would let it through.
                let add = parse_https(url).ok().filter(|parsed| parsed.port.is_none()).map(|parsed| format!("add `{}` to permissions.network", parsed.host));
                assert_eq!(why.contains("to permissions.network"), add.is_some(), "{key} {url}: {why}");
                assert!(add.is_none_or(|add| why.contains(&add)), "{key} {url}: {why}");
            }
            assert!(found(&with(key, "https://api.run.cloud@evil.example.com/x"), &named).is_err(), "{key}: a user name is no host");
            for url in ["https://API.run.cloud:443/x", "https://mcp.run.cloud/x"] {
                assert!(found(&with(key, url), &named).is_ok(), "{key} {url}");
            }
        }
        // The revocation endpoint is kept only on a host named, and one
        // elsewhere never stops a sign-in: it is left out. A company's own
        // subdomain holds even that.
        let kept = |url: &str| SignInHosts::Network(&named).revocation_endpoint(&found(&with("revocation_endpoint", url), &named).unwrap().server, MCP);
        for url in ["https://api.run.cloud/revoke", "https://api.run.cloud/token?request=revoke", "https://mcp.run.cloud/revoke"] {
            assert_eq!(kept(url).as_deref(), Some(url));
        }
        for url in ["https://elsewhere.example.com/revoke", "https://api.run.cloud.evil.example.com/revoke", "https://api.run.cloud:8443/revoke"] {
            assert_eq!(kept(url), None, "{url}");
        }
        let none = found(&run_cloud(), &named).unwrap().server;
        for unsafe_url in [None, Some("http://api.run.cloud/revoke"), Some("https://10.1.1.1/revoke"), Some("https://api.run.cloud@evil.example.com/revoke")] {
            let server = AuthorizationServer { revocation_endpoint: unsafe_url.map(str::to_owned), ..none.clone() };
            assert_eq!(SignInHosts::Network(&network(&["api.run.cloud", "10.1.1.1"])).revocation_endpoint(&server, MCP), None, "{unsafe_url:?}");
        }
        let mock = with("revocation_endpoint", "https://elsewhere.example.com/revoke");
        let tenant = ["api.run.cloud".to_owned()];
        let why = block(discover(&mock, MCP, SignInHosts::Tenant(&tenant))).unwrap_err();
        assert!(why.contains("revocation_endpoint") && !why.contains("permissions.network"), "one company's own subdomain: nothing to add: {why}");

        // The server's own origin needs no naming, whatever its port.
        let own = Mock::default()
            .on("POST", "https://mcp.example.com:8443/mcp", 401, &[], "")
            .json("https://mcp.example.com:8443/.well-known/oauth-protected-resource/mcp", json!({ "resource": "https://mcp.example.com:8443/mcp", "authorization_servers": ["https://mcp.example.com:8443"] }))
            .json(
                "https://mcp.example.com:8443/.well-known/oauth-authorization-server",
                json!({ "issuer": "https://mcp.example.com:8443", "authorization_endpoint": "https://mcp.example.com:8443/a", "token_endpoint": "https://mcp.example.com:8443/t", "code_challenge_methods_supported": ["S256"] }),
            );
        assert!(block(discover(&own, "https://mcp.example.com:8443/mcp", SignInHosts::Network(&network(&[])))).is_ok());

        // A server that names two: the first the manifest names is used.
        let two = run_cloud().json("https://mcp.run.cloud/.well-known/oauth-protected-resource/mcp", json!({ "resource": MCP, "authorization_servers": ["https://evil.example.com", "https://api.run.cloud/api/auth"] }));
        assert_eq!(found(&two, &named).unwrap().server.issuer, "https://api.run.cloud/api/auth");
        assert!(!two.urls().iter().any(|url| url.contains("evil")));
    }

    /// The RFC 8707 `resource` goes out as the server wrote it, wherever it
    /// goes; only comparing it reads its canonical form.
    #[test]
    fn a_declared_resource_is_sent_as_the_server_wrote_it() {
        const ROOT: &str = "https://mcp.stripe.com";
        for declared in ["https://mcp.stripe.com", "https://mcp.stripe.com/", "https://MCP.stripe.com:443"] {
            let doc = json!({ "resource": declared, "authorization_servers": ["https://access.stripe.com/mcp"] }).to_string();
            let read = read_protected_resource(doc.as_bytes(), &format!("{ROOT}/.well-known/oauth-protected-resource"), ROOT).unwrap();
            assert_eq!(read.resource, declared);
            let start = start_authorization(&courtlistener_server(), "c", LOOPBACK, &[], &read.resource).unwrap();
            assert_eq!(param_of(&start.url, "resource"), form(declared));
            let client = TokenClient::from_authorization_server(&courtlistener_server(), "c", None, TokenEndpointAuthMethod::None, vec![], false, false, false, false);
            let sent = String::from_utf8(token_request(&client, vec![], &start.resource).unwrap().body).unwrap();
            assert_eq!(param_of(&format!("?{sent}"), "resource"), form(declared));
            // Kept so, it is still this server's, and so is a token for it.
            assert!(kept_for(declared).signed_in_for(ROOT) && kept_for(declared).signed_in_for("https://mcp.stripe.com/"));
            assert!(verify_token_audience(&jwt(json!({ "aud": ROOT })), declared, "https://access.stripe.com/mcp", &[], false, false, false, false).is_ok());
        }
        // One that is no resource is never sent.
        for bad in ["http://mcp.stripe.com", "https://mcp.stripe.com/?a=b", "https://u@mcp.stripe.com", "mcp.stripe.com"] {
            assert!(start_authorization(&courtlistener_server(), "c", LOOPBACK, &[], bad).is_err(), "{bad}");
        }
    }

    fn param_of(url: &str, key: &str) -> String {
        url.split_once('?').unwrap().1.split('&').find_map(|pair| pair.strip_prefix(key)?.strip_prefix('=')).unwrap().to_owned()
    }

    /// A renewal that says nothing of its grant leaves the one before it as it
    /// was, whether it held Read-only or was already too wide for it; one that
    /// says is taken at its word.
    #[test]
    fn a_renewal_that_names_no_scope_keeps_the_grant_before_it() {
        let read = vec!["files.read".to_owned()];
        let said = |scope: &str| KeptGrant::Said(scope.to_owned());
        let renewed = |before: KeptGrant, scope: GrantedScope| {
            let kept = RemoteMcpTokens { granted_scope: before, signed_in_scopes: read.clone(), ..kept_for("https://mcp.example.com/mcp") };
            kept.renewed(Tokens { access_token: "at-2".into(), refresh_token: None, expires_in: Some(60), scope }, 0).granted_scope
        };
        let holds = |granted: &KeptGrant, required: bool| ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &read, &granted.scope(), &read, required).read_only_scopes_verified();
        for before in [said("files.read"), said("files.read files.write"), KeptGrant::Unreadable, KeptGrant::Unsaid] {
            let after = renewed(before.clone(), GrantedScope::Unsaid);
            assert_eq!(after, before);
            for required in [true, false] {
                assert_eq!(holds(&after, required), holds(&before, required), "{before:?} {required}");
            }
        }
        assert!(holds(&renewed(said("files.read"), GrantedScope::Unsaid), true), "still held");
        assert!(!holds(&renewed(said("files.read files.write"), GrantedScope::Unsaid), false), "never narrowed by silence");
        assert!(!holds(&renewed(said("files.read"), GrantedScope::Said("files.write".into())), true), "widened, and said so");
        assert!(!holds(&renewed(said("files.read"), GrantedScope::Unreadable), true));
        assert!(holds(&renewed(said("files.write"), GrantedScope::Said("files.read".into())), true));
    }

    /// A sign-in is for its own server's address, path and all; one whose
    /// server declared its whole origin (Slack's), for any on it.
    #[test]
    fn a_sign_in_is_for_its_own_servers_path_alone() {
        let one = kept_for("https://mcp.example.com/tenant-a/mcp");
        for (url, for_it, on_origin) in [
            ("https://mcp.example.com/tenant-a/mcp", true, true),
            ("https://MCP.example.com:443/tenant-a/mcp", true, true),
            ("https://mcp.example.com/tenant-b/mcp", false, true),
            ("https://mcp.example.com/tenant-a/mcp/admin", false, true),
            ("https://mcp.example.com/tenant-a", false, true),
            ("https://mcp.example.com/", false, true),
            ("https://mcp.example.com:8443/tenant-a/mcp", false, false),
            ("https://example.com/tenant-a/mcp", false, false),
            ("http://mcp.example.com/tenant-a/mcp", false, false),
        ] {
            assert_eq!((one.signed_in_for(url), one.signed_in_on_origin(url)), (for_it, on_origin), "{url}");
        }
        let whole = kept_for("https://mcp.slack.com");
        assert!(whole.signed_in_for("https://mcp.slack.com/mcp") && whole.signed_in_for("https://mcp.slack.com/"));
        assert!(!whole.signed_in_for("https://slack.com/mcp"));
        // Each of a bundle's the same.
        let bundle = RemoteMcpTokens { bundle_resources: vec!["https://drive.example.com/mcp/v1".into()], ..one.clone() };
        assert!(bundle.signed_in_for("https://drive.example.com/mcp/v1") && !bundle.signed_in_for("https://drive.example.com/mcp/v1self"));
        assert!(bundle.signed_in_on_origin("https://drive.example.com/mcp/v1self"), "the hub's own caller's");
        // Made for nothing that reads: for no server.
        assert!(!kept_for("").signed_in_for("https://mcp.example.com/mcp") && !kept_for("").signed_in_on_origin("https://mcp.example.com/mcp"));
    }

    #[test]
    fn a_mismatched_or_redirected_discovery_stops_the_sign_in() {
        // The resource named is another server's.
        let wrong_resource = Mock::default()
            .on("POST", ZOHO, 401, &[("WWW-Authenticate", "Bearer")], "")
            .json("https://books.zohomcp.com/.well-known/oauth-protected-resource/mcp/message", json!({ "resource": "https://crm.zohomcp.com/mcp/message", "authorization_servers": ["https://books.zohomcp.com"] }))
            .json("https://books.zohomcp.com/.well-known/oauth-protected-resource", json!({ "resource": ZOHO, "authorization_servers": ["https://books.zohomcp.com"] }));
        let why = block(discover(&wrong_resource, ZOHO, anywhere())).unwrap_err();
        assert!(why.contains("refused"), "{why}");
        // The challenge points at another origin.
        let elsewhere = Mock::default().on("POST", ZOHO, 401, &[("WWW-Authenticate", r#"Bearer resource_metadata="https://evil.example.com/meta""#)], "");
        assert!(block(discover(&elsewhere, ZOHO, anywhere())).unwrap_err().contains("another origin"));
        // A redirect is never followed.
        let redirected = Mock::default()
            .on("POST", ZOHO, 401, &[("WWW-Authenticate", "Bearer")], "")
            .on("GET", "https://books.zohomcp.com/.well-known/oauth-protected-resource/mcp/message", 302, &[("location", "https://evil.example.com/")], "")
            .on("GET", "https://books.zohomcp.com/.well-known/oauth-protected-resource", 301, &[("location", "https://evil.example.com/")], "");
        let why = block(discover(&redirected, ZOHO, anywhere())).unwrap_err();
        assert!(why.contains("redirect"), "{why}");
        assert!(!redirected.urls().iter().any(|url| url.contains("evil")));
        // The issuer differs.
        let wrong_issuer = zoho().json(
            "https://books.zohomcp.com/.well-known/oauth-authorization-server",
            json!({ "issuer": "https://crm.zohomcp.com", "authorization_endpoint": "https://mcp.zoho.com/a", "token_endpoint": "https://mcp.zoho.com/t", "code_challenge_methods_supported": ["S256"] }),
        );
        assert!(block(discover(&wrong_issuer, ZOHO, anywhere())).unwrap_err().contains("issuer"));
        // A private server address is refused before anything is sent.
        let quiet = Mock::default();
        assert!(block(discover(&quiet, "https://192.168.1.10/mcp", anywhere())).is_err());
        assert!(quiet.urls().is_empty());
    }

    const ZOOM: &str = "https://mcp.zoom.us/mcp/meeting/streamable";
    const ZOOM_OWN_META: &str = "https://mcp.zoom.us/.well-known/oauth-protected-resource/mcp/meeting/streamable";
    const ZOOM_NAMED_META: &str = "https://zoom.us/.well-known/oauth-protected-resource/mcp/meeting/streamable";

    /// `mcp.zoom.us` as probed live (2026-12-23), but for its own metadata:
    /// its challenge names the document on `zoom.us`, another origin.
    fn zoom_challenge() -> Mock {
        Mock::default().on("POST", ZOOM, 401, &[("www-authenticate", format!(r#"Bearer resource_metadata="{ZOOM_NAMED_META}""#).as_str())], "")
    }

    fn zoom_meta(resource: &str) -> Value {
        json!({ "resource": resource, "authorization_servers": ["https://zoom.us"], "scopes_supported": ["meeting:read:search", "meeting:write:meeting"], "bearer_methods_supported": ["header"] })
    }

    /// A challenge naming its metadata on another origin: the server's own
    /// well-known document is read instead, and the address named is never
    /// sent anything, though it would have answered.
    #[test]
    fn metadata_named_on_another_origin_is_read_at_the_servers_own_and_never_fetched() {
        let mock = zoom_challenge().json(ZOOM_NAMED_META, zoom_meta(ZOOM)).json(ZOOM_OWN_META, zoom_meta(ZOOM)).json(
            "https://zoom.us/.well-known/oauth-authorization-server",
            json!({
                "issuer": "https://zoom.us",
                "authorization_endpoint": "https://zoom.us/oauth/authorize",
                "token_endpoint": "https://zoom.us/oauth/token",
                "response_types_supported": ["code"],
                "token_endpoint_auth_methods_supported": ["client_secret_basic"],
                "code_challenge_methods_supported": ["S256"]
            }),
        );
        let found = block(discover(&mock, ZOOM, anywhere())).unwrap();
        assert_eq!((found.resource.as_str(), found.protected.metadata_url.as_str()), (ZOOM, ZOOM_OWN_META));
        assert_eq!(found.server.issuer, "https://zoom.us");
        assert_eq!(mock.urls(), [ZOOM, ZOOM_OWN_META, "https://zoom.us/.well-known/oauth-authorization-server"], "the document named on zoom.us is never fetched");
        // The server's root document is its own too, after its path's.
        let root = "https://mcp.zoom.us/.well-known/oauth-protected-resource";
        let rooted = zoom_challenge().json(ZOOM_NAMED_META, zoom_meta(ZOOM)).json(root, zoom_meta(ZOOM));
        let challenge = BearerChallenge { resource_metadata: Some(ZOOM_NAMED_META.into()), ..BearerChallenge::default() };
        assert_eq!(block(discover_protected_resource(&rooted, ZOOM, Some(&challenge))).unwrap().metadata_url, root);
        assert_eq!(rooted.urls(), [ZOOM_OWN_META, root]);
        // The candidates themselves still refuse the other origin.
        assert!(protected_resource_candidates(ZOOM, Some(&challenge)).unwrap_err().contains("another origin"));
    }

    /// No document at the server's own addresses (a 404, an outage, a
    /// redirect): the refusal of the address named is said, and with it
    /// what the server's own two answered.
    #[test]
    fn metadata_named_on_another_origin_with_none_of_its_own_is_still_refused() {
        let root = "https://mcp.zoom.us/.well-known/oauth-protected-resource";
        for (status, headers) in [(404, vec![]), (503, vec![]), (302, vec![("location", ZOOM_NAMED_META)])] {
            let mock = zoom_challenge().json(ZOOM_NAMED_META, zoom_meta(ZOOM)).on("GET", ZOOM_OWN_META, status, &headers, "").on("GET", root, status, &headers, "");
            let why = block(discover(&mock, ZOOM, anywhere())).unwrap_err();
            assert!(why.starts_with(&format!("the server named its metadata at `{ZOOM_NAMED_META}`, on another origin than https://mcp.zoom.us: refused, and it has none of its own: ")), "{status}: {why}");
            for own in [ZOOM_OWN_META, root] {
                assert!(why.contains(own), "{status}: what {own} answered is said: {why}");
            }
            assert_eq!(why.matches(&status.to_string()).count(), 2, "{status}: {why}");
            assert_eq!(mock.urls(), [ZOOM, ZOOM_OWN_META, root], "{status}: only the server's own addresses are read");
        }
    }

    /// Registration is refused by its status alone: a 4xx but 408 and 429,
    /// whatever any body says.
    #[test]
    fn a_registration_is_refused_by_its_status_and_never_by_its_words() {
        let server = courtlistener_server();
        let endpoint = server.registration_endpoint.clone().unwrap();
        let bodies = [String::new(), json!({ "error": "invalid_redirect_uri" }).to_string(), json!({ "error": "server_error", "error_description": "upstream refused the registration" }).to_string()];
        for body in &bodies {
            for (status, refused) in [(400, true), (401, true), (403, true), (404, true), (422, true), (499, true), (408, false), (429, false), (500, false), (502, false), (503, false), (504, false)] {
                let mock = Mock::default().on("POST", &endpoint, status, &[], body);
                let why = block(register_client(&mock, &server, "http://127.0.0.1:51180/", &[])).unwrap_err();
                assert_eq!(matches!(why, RegisterError::Refused(_)), refused, "{status} {body}: {why:?}");
                assert_eq!(why.to_string().starts_with(&format!("{endpoint} answered {status}")), !refused, "{status} {body}: {why}");
            }
        }
        // Never sent, or answered with nothing usable: not a refusal either.
        let none = AuthorizationServer { registration_endpoint: None, ..server.clone() };
        assert!(matches!(block(register_client(&Mock::default(), &none, "http://127.0.0.1:51180/", &[])), Err(RegisterError::Other(_))));
        assert!(matches!(block(register_client(&Mock::default(), &server, "http://evil.example.com/", &[])), Err(RegisterError::Other(_))));
        let blank = Mock::default().on("POST", &endpoint, 201, &[], "refused the registration");
        assert!(matches!(block(register_client(&blank, &server, "http://127.0.0.1:51180/", &[])), Err(RegisterError::Other(_))));
    }

    /// The server's own document is held to every rule: one that does not
    /// match, or does not read, stops the sign-in, and the next address is
    /// not tried.
    #[test]
    fn a_bad_document_of_the_servers_own_stops_a_sign_in_named_elsewhere() {
        let root = "https://mcp.zoom.us/.well-known/oauth-protected-resource";
        for (body, words) in [
            (zoom_meta("https://mcp.zoom.us/mcp/other").to_string(), "refused"),
            (zoom_meta("https://zoom.us/mcp/meeting/streamable").to_string(), "refused"),
            (json!({ "resource": ZOOM }).to_string(), "names no authorization server"),
            (json!({ "resource": ZOOM, "authorization_servers": ["https://10.0.0.1"] }).to_string(), "authorization_servers"),
            ("<html>".to_owned(), "is not JSON"),
        ] {
            let mock = zoom_challenge().json(ZOOM_NAMED_META, zoom_meta(ZOOM)).on("GET", ZOOM_OWN_META, 200, &[], &body).json(root, zoom_meta(ZOOM));
            let why = block(discover(&mock, ZOOM, anywhere())).unwrap_err();
            assert!(why.contains(words) && !why.contains("another origin"), "{body}: {why}");
            assert_eq!(mock.urls(), [ZOOM, ZOOM_OWN_META], "{body}");
        }
    }

    /// An address named that is not a public `https://` one stops the
    /// sign-in at once, with no request at all.
    #[test]
    fn metadata_named_at_an_address_that_is_not_public_https_falls_back_to_nothing() {
        for named in ["http://zoom.us/meta", "http://mcp.zoom.us/.well-known/oauth-protected-resource", "https://127.0.0.1/meta", "https://10.0.0.1/meta", "https://169.254.169.254/latest/meta-data", "https://localhost/meta", "ftp://zoom.us/meta", "not an address", ""] {
            let mock = Mock::default().json(ZOOM_OWN_META, zoom_meta(ZOOM));
            let challenge = BearerChallenge { resource_metadata: Some(named.into()), ..BearerChallenge::default() };
            let why = block(discover_protected_resource(&mock, ZOOM, Some(&challenge))).unwrap_err();
            assert!(why.contains("resource_metadata") && !why.contains("another origin"), "{named:?}: {why}");
            assert!(mock.urls().is_empty(), "{named:?}: {:?}", mock.urls());
        }
    }

    #[test]
    fn a_client_is_the_members_own_then_cimd_then_dcr() {
        let court = courtlistener_server();
        // CIMD is preferred over DCR where both are offered.
        let with_cimd = RemoteMcpOauthClient { cimd_url: Some("https://pill.dev/oauth/client.json".into()), ..client() };
        assert_eq!(plan_client(&with_cimd, &court).unwrap(), ClientPlan::Cimd { client_id: "https://pill.dev/oauth/client.json".into() });
        // No CIMD named: DCR.
        assert_eq!(plan_client(&client(), &court).unwrap(), ClientPlan::Dcr { registration_endpoint: "https://mcp.courtlistener.com/register".into() });
        // The member's own client first, whatever the server offers.
        let byo = RemoteMcpOauthClient { client_id: Some("member-app".into()), ..with_cimd.clone() };
        assert_eq!(plan_client(&byo, &court).unwrap(), ClientPlan::Byo { client_id: "member-app".into(), client_secret: None, method: TokenEndpointAuthMethod::None });
        // Neither: an error that says what to do.
        let bare = AuthorizationServer { registration_endpoint: None, client_id_metadata_document_supported: false, ..court.clone() };
        let why = plan_client(&client(), &bare).unwrap_err();
        assert!(why.contains("client id"), "{why}");
        // Explicit choices are held to.
        let cimd_only = RemoteMcpOauthClient { registration: RemoteMcpClientRegistration::Cimd, ..with_cimd.clone() };
        assert!(plan_client(&cimd_only, &AuthorizationServer { client_id_metadata_document_supported: false, ..court.clone() }).is_err());
        let dcr_only = RemoteMcpOauthClient { registration: RemoteMcpClientRegistration::Dcr, ..client() };
        assert!(plan_client(&dcr_only, &bare).is_err());
        let byo_only = RemoteMcpOauthClient { registration: RemoteMcpClientRegistration::ByoClient, ..client() };
        assert!(plan_client(&byo_only, &court).is_err());
        // A CIMD address that is not a document's is refused.
        let bad_cimd = RemoteMcpOauthClient { cimd_url: Some("https://pill.dev/".into()), ..client() };
        assert!(plan_client(&bad_cimd, &court).is_err());
    }

    #[test]
    fn the_token_endpoint_method_is_agreed_with_the_server() {
        use TokenEndpointAuthMethod as M;
        let list = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let none_only = list(&["none"]);
        let basic_only = list(&["client_secret_basic"]);
        let post_basic = list(&["client_secret_post", "client_secret_basic"]);
        let none_post = list(&["none", "client_secret_post"]);
        let none_jwt = list(&["none", "private_key_jwt"]);
        let post_only = list(&["client_secret_post"]);
        assert_eq!(negotiate_token_auth(None, false, Some(none_only.as_slice()), true), Ok(M::None));
        assert_eq!(negotiate_token_auth(None, false, None, true), Ok(M::None));
        assert!(negotiate_token_auth(None, false, Some(basic_only.as_slice()), true).is_err());
        assert_eq!(negotiate_token_auth(None, true, Some(post_basic.as_slice()), true), Ok(M::ClientSecretBasic));
        assert_eq!(negotiate_token_auth(None, true, Some(none_post.as_slice()), true), Ok(M::ClientSecretPost));
        assert_eq!(negotiate_token_auth(None, true, None, true), Ok(M::ClientSecretBasic));
        assert!(negotiate_token_auth(None, true, Some(none_jwt.as_slice()), true).is_err());
        assert_eq!(negotiate_token_auth(Some(M::ClientSecretPost), true, Some(post_only.as_slice()), true), Ok(M::ClientSecretPost));
        assert!(negotiate_token_auth(Some(M::ClientSecretPost), true, Some(basic_only.as_slice()), true).is_err());
        assert!(negotiate_token_auth(Some(M::ClientSecretBasic), false, None, true).is_err());
        // A secret given with a server that takes it in the form only.
        let court = courtlistener_server();
        let secret = RemoteMcpOauthClient { client_id: Some("id".into()), client_secret: Some("s3cr3t".into()), ..client() };
        assert!(plan_client(&secret, &court).is_err(), "courtlistener takes no client secret");
    }

    #[test]
    fn dynamic_registration_registers_a_public_loopback_client() {
        let mock = zoho().on("POST", "https://mcp.zoho.com/baas/mcp/v1/oauth/abc/zservices/register", 201, &[], r#"{"client_id":"dyn-123","token_endpoint_auth_method":"none"}"#);
        let server = block(discover(&mock, ZOHO, anywhere())).unwrap().server;
        let scopes = vec!["ZohoMCP.tool.execute".to_owned()];
        let registered = block(register_client(&mock, &server, "http://127.0.0.1:51122/", &scopes)).unwrap();
        assert_eq!(registered, RegisteredClient { client_id: "dyn-123".into(), client_secret: None, method: TokenEndpointAuthMethod::None });
        let sent = mock.seen().into_iter().find(|request| request.url.ends_with("/register")).unwrap();
        let body: Value = serde_json::from_slice(&sent.body).unwrap();
        assert_eq!(body["redirect_uris"], json!(["http://127.0.0.1:51122/"]));
        assert_eq!(body["token_endpoint_auth_method"], "none");
        assert_eq!(body["grant_types"], json!(["authorization_code", "refresh_token"]));
        assert_eq!(body["scope"], "ZohoMCP.tool.execute");
        // A remote hub's own public https:// callback registers too (Bridge 2);
        // another http:// host, a private address, a user or a fragment never.
        let remote = registration_request("https://hub.example.com/oauth/remote-mcp/callback", &[]).unwrap();
        assert_eq!(remote["redirect_uris"], json!(["https://hub.example.com/oauth/remote-mcp/callback"]));
        assert_eq!(remote["token_endpoint_auth_method"], "none");
        assert!(remote.get("scope").is_none(), "no scopes asked: none named");
        for loopback in ["http://127.0.0.1:51122/", "http://localhost:51125/callback", "http://[::1]:8080/cb"] {
            assert!(registration_request(loopback, &[]).is_ok(), "{loopback}");
        }
        for refused in [
            "http://192.168.0.2:8080/",
            "http://hub.example.com/callback",
            "https://10.0.0.5/callback",
            "https://192.168.1.4/callback",
            "https://hub.local/callback",
            "https://user@hub.example.com/callback",
            "https://hub.example.com/callback#frag",
            "http://127.0.0.1:1/#frag",
            "ftp://hub.example.com/",
        ] {
            assert!(registration_request(refused, &[]).is_err(), "{refused}");
        }
        // A secret the server issued anyway is kept, sent as it says.
        let secret = zoho().on("POST", "https://mcp.zoho.com/baas/mcp/v1/oauth/abc/zservices/register", 201, &[], r#"{"client_id":"dyn","client_secret":"sh","token_endpoint_auth_method":"client_secret_post"}"#);
        let kept = block(register_client(&secret, &server, "http://127.0.0.1:1/", &[])).unwrap();
        assert_eq!((kept.method, kept.client_secret.as_deref()), (TokenEndpointAuthMethod::ClientSecretPost, Some("sh")));
        assert!(!format!("{kept:?}").contains("sh\""), "the secret is never shown");
        let refused = zoho().on("POST", "https://mcp.zoho.com/baas/mcp/v1/oauth/abc/zservices/register", 400, &[], r#"{"error":"invalid_redirect_uri"}"#);
        assert!(block(register_client(&refused, &server, "http://127.0.0.1:1/", &[])).unwrap_err().to_string().contains("invalid_redirect_uri"));
    }

    /// Gusto's shape (2026-12-23): Bearer and DPoP challenges in one header,
    /// no public clients, and a registration that answers a request for one
    /// with a secret client. The sign-in reads the Bearer challenge alone,
    /// keeps the secret and sends it in the form, never in HTTP Basic.
    #[test]
    fn a_server_with_dpop_and_confidential_registration_signs_in_with_its_secret_in_the_form() {
        const GUSTO: &str = "https://mcp.api.gusto.com/";
        let header = r#"Bearer resource_metadata="https://mcp.api.gusto.com/.well-known/oauth-protected-resource", DPoP algs="ES256 PS384", resource_metadata="https://evil.example.com/meta""#;
        let read = parse_www_authenticate(header).unwrap();
        assert_eq!(read, BearerChallenge { resource_metadata: Some("https://mcp.api.gusto.com/.well-known/oauth-protected-resource".into()), ..BearerChallenge::default() }, "nothing of the DPoP challenge");

        let mock = Mock::default()
            .on("POST", GUSTO, 401, &[("www-authenticate", header)], "")
            .json("https://mcp.api.gusto.com/.well-known/oauth-protected-resource", json!({ "resource": GUSTO, "authorization_servers": ["https://mcp.api.gusto.com"], "dpop_signing_alg_values_supported": ["ES256", "PS384"] }))
            .json(
                "https://mcp.api.gusto.com/.well-known/oauth-authorization-server",
                json!({
                    "issuer": "https://mcp.api.gusto.com",
                    "authorization_endpoint": "https://mcp.api.gusto.com/oauth/authorize",
                    "token_endpoint": "https://mcp.api.gusto.com/oauth/token",
                    "registration_endpoint": "https://mcp.api.gusto.com/oauth/register",
                    "code_challenge_methods_supported": ["S256", "plain"],
                    "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post", "private_key_jwt"],
                    "scopes_supported": ["companies:read", "payrolls:read", "payrolls:run"]
                }),
            )
            .on("POST", "https://mcp.api.gusto.com/oauth/register", 201, &[], r#"{"client_id":"dyn-g","client_secret":"g-s3cr3t","token_endpoint_auth_method":"client_secret_post"}"#);
        let found = block(discover(&mock, GUSTO, anywhere())).unwrap();
        assert!(!mock.urls().iter().any(|url| url.contains("evil")));
        assert!(matches!(plan_client(&client(), &found.server).unwrap(), ClientPlan::Dcr { .. }));
        let registered = block(register_client(&mock, &found.server, "http://127.0.0.1:51122/", &["companies:read".to_owned()])).unwrap();
        assert_eq!(registered, RegisteredClient { client_id: "dyn-g".into(), client_secret: Some("g-s3cr3t".into()), method: TokenEndpointAuthMethod::ClientSecretPost });

        let token_client = TokenClient::from_authorization_server(&found.server, registered.client_id, registered.client_secret, registered.method, vec![], false, false, false, false);
        let sent = token_request(&token_client, vec![("grant_type", "refresh_token".into())], &found.resource).unwrap();
        let body = String::from_utf8(sent.body.clone()).unwrap();
        for part in ["client_id=dyn-g", "client_secret=g-s3cr3t", "resource=https%3A%2F%2Fmcp.api.gusto.com%2F"] {
            assert!(body.contains(part), "{part} in {body}");
        }
        assert!(sent.header("authorization").is_none(), "client_secret_post: never HTTP Basic");
    }

    #[test]
    fn a_cimd_document_is_a_public_client_at_its_own_address() {
        let url = "https://pill.dev/oauth/remote-mcp-client.json";
        let doc = build_cimd_document(url, &["http://127.0.0.1:51122/".into(), "http://localhost:51122/".into()], CLIENT_NAME).unwrap();
        assert_eq!(doc["client_id"], url);
        assert_eq!(doc["token_endpoint_auth_method"], "none");
        let broken = |change: &dyn Fn(&mut Value)| {
            let mut doc = doc.clone();
            change(&mut doc);
            validate_cimd_document(&doc, url).is_err()
        };
        assert!(broken(&|d| d["client_id"] = json!("https://pill.dev/other.json")));
        assert!(broken(&|d| d["token_endpoint_auth_method"] = json!("client_secret_basic")));
        assert!(broken(&|d| d["client_secret"] = json!("x")));
        assert!(broken(&|d| d["grant_types"] = json!(["authorization_code", "client_credentials"])));
        assert!(broken(&|d| d["response_types"] = json!(["code", "token"])));
        assert!(broken(&|d| d["redirect_uris"] = json!([])));
        assert!(broken(&|d| d["redirect_uris"] = json!(["http://evil.example.com/cb"])));
        assert!(broken(&|d| *d = json!([])));
        for bad in ["https://pill.dev/", "https://pill.dev", "https://pill.dev/a?x=1", "https://pill.dev/a#f", "https://pill.dev/a/../b", "https://pill.dev/./a", "https://pill.dev/%2e%2e/a", "http://pill.dev/a", "https://127.0.0.1/a", "https://{x}.dev/a"] {
            assert!(validate_cimd_url(bad).is_err(), "{bad}");
        }
        let mock = Mock::default().json(url, doc.clone());
        assert!(block(fetch_cimd_document(&mock, url, "http://127.0.0.1:51122/")).is_ok());
        assert!(block(fetch_cimd_document(&mock, url, "http://127.0.0.1:9/")).is_err(), "a redirect the document does not list");
    }

    fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
    }

    /// `extra_params` come last, in the order of their names, after what the
    /// sign-in sets itself, whether or not the server's address has a query.
    #[test]
    fn a_manifests_extra_params_end_the_authorize_address_in_order() {
        let begin = |endpoint: &str, extra: &BTreeMap<String, String>| {
            let server = AuthorizationServer { authorization_endpoint: endpoint.into(), ..courtlistener_server() };
            start_authorization_with_params(&server, "app", "http://127.0.0.1:51136/callback", &["files.read".to_owned()], "https://mcp.example.com/mcp", extra)
        };
        let extra = params(&[("token_access_type", "offline"), ("prompt", "consent"), ("a_1", "x.y_z~0-9")]);
        let plain = begin("https://auth.example.com/authorize", &extra).unwrap();
        assert!(plain.url.starts_with("https://auth.example.com/authorize?response_type=code&client_id=app&"), "{}", plain.url);
        assert!(plain.url.ends_with("&scope=files.read&a_1=x.y_z~0-9&prompt=consent&token_access_type=offline"), "{}", plain.url);
        let queried = begin("https://auth.example.com/authorize?tenant=t1", &extra).unwrap();
        assert!(queried.url.starts_with("https://auth.example.com/authorize?tenant=t1&response_type=code&"), "{}", queried.url);
        assert!(queried.url.ends_with("&a_1=x.y_z~0-9&prompt=consent&token_access_type=offline"), "{}", queried.url);
        assert_eq!(queried.url.matches('?').count(), 1, "{}", queried.url);
        // None: the address is as it was.
        let none = begin("https://auth.example.com/authorize", &BTreeMap::new()).unwrap();
        assert!(none.url.ends_with("&scope=files.read"), "{}", none.url);
    }

    /// The hub holds them to the manifest's rule again: a bad one stops the
    /// sign-in, never dropped, never sent beside the sign-in's own.
    #[test]
    fn an_extra_param_that_is_not_plain_or_is_already_set_stops_the_sign_in() {
        let begin = |endpoint: &str, extra: &BTreeMap<String, String>| {
            let server = AuthorizationServer { authorization_endpoint: endpoint.into(), ..courtlistener_server() };
            start_authorization_with_params(&server, "app", "http://127.0.0.1:51136/callback", &[], "https://mcp.example.com/mcp", extra)
        };
        let at = "https://auth.example.com/authorize";
        for own in REMOTE_MCP_OAUTH_OWN_PARAMS {
            let why = begin(at, &params(&[(own, "x")])).unwrap_err();
            assert_eq!(why, format!("extra_params {own} is reserved for the sign-in itself"));
        }
        for key in ["", "State", "1a", "_a", "a-b", "a b", "a&state", "a=b", "a%5f", "é", &"a".repeat(33)] {
            assert!(begin(at, &params(&[(key, "x")])).unwrap_err().contains("is not a lower-case parameter name"), "{key:?}");
        }
        for value in ["", "a b", "a&state=evil", "a=b", "%20", "a+b", "a#b", "a\nb", "é", &"a".repeat(65)] {
            assert!(begin(at, &params(&[("prompt", value)])).unwrap_err().contains("is not a plain value"), "{value:?}");
        }
        let many: BTreeMap<String, String> = (0..9).map(|n| (format!("p{n}"), "x".to_owned())).collect();
        assert_eq!(begin(at, &many).unwrap_err(), "extra_params names 9: at most 8");
        assert!(begin(at, &many.into_iter().take(8).collect()).is_ok());
        // One the server's own address carries already, however it spells it.
        let offline = params(&[("token_access_type", "offline")]);
        for query in [
            "token_access_type=online",
            "x=1&token_access_type=online",
            "token%5Faccess%5ftype=online",
            "token_access_type",
            "x=1&token_access_type=",
            "Token_Access_Type=online",
            "TOKEN%5FACCESS_TYPE=online",
            "token_access_type%20=online",
            "+token_access_type=online",
            "%09token_access_type=online",
            "x=1;token_access_type=online",
            "token_access_type=online;x=1",
        ] {
            assert_eq!(begin(&format!("{at}?{query}"), &offline).unwrap_err(), "extra_params token_access_type is already in the server's own authorization address", "{query}");
        }
        assert!(begin(&format!("{at}?x=token_access_type&token_access_type2=1"), &offline).is_ok(), "another parameter's value or a longer name is no collision");
        // A fragment would swallow everything added: refused, with extra
        // params or none.
        for endpoint in [format!("{at}#"), format!("{at}#frag"), format!("{at}?x=1#frag")] {
            for extra in [&offline, &BTreeMap::new()] {
                assert_eq!(begin(&endpoint, extra).unwrap_err(), "the server's authorization address has a fragment", "{endpoint}");
            }
        }
    }

    #[test]
    fn the_authorize_address_names_the_resource_pkce_and_state() {
        let server = courtlistener_server();
        let scopes = vec!["openid".to_owned(), "api".into()];
        let start = start_authorization(&server, "https://pill.dev/oauth/client.json", "http://127.0.0.1:51122/", &scopes, "https://mcp.courtlistener.com").unwrap();
        assert_eq!(start.resource, "https://mcp.courtlistener.com", "as the server declared it, never a slash added");
        let query: BTreeMap<String, String> = start.url.split_once('?').unwrap().1.split('&').map(|pair| pair.split_once('=').unwrap()).map(|(k, v)| (k.to_owned(), percent_decode(v))).collect();
        assert_eq!(query["response_type"], "code");
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(query["code_challenge"], challenge(&start.verifier));
        assert_eq!(query["state"], start.state);
        assert_eq!(query["resource"], "https://mcp.courtlistener.com");
        assert_eq!(query["scope"], "openid api");
        assert_eq!(query["client_id"], "https://pill.dev/oauth/client.json");
        assert!(start.verifier.len() >= 43);
        assert!(!format!("{start:?}").contains(&start.verifier));
        assert!(start_authorization(&server, "c", "http://evil.example.com/", &[], "https://mcp.courtlistener.com").is_err());

        let back = |query: &str| format!("http://127.0.0.1:51122/?{query}");
        assert_eq!(code_from_redirect(&back(&format!("code=abc%2F1&state={}", start.state)), &start, &server.issuer), Ok("abc/1".into()));
        assert_eq!(code_from_redirect(&back(&format!("code=abc&state={}&iss=https%3A%2F%2Fmcp.courtlistener.com%2F", start.state)), &start, &server.issuer), Ok("abc".into()));
        assert!(code_from_redirect(&back("code=abc&state=other"), &start, &server.issuer).is_err());
        assert!(code_from_redirect(&back(&format!("code=abc&state={}&iss=https%3A%2F%2Fevil.example.com", start.state)), &start, &server.issuer).is_err());
        assert!(code_from_redirect(&back(&format!("error=access_denied&state={}", start.state)), &start, &server.issuer).unwrap_err().contains("access_denied"));
        assert!(code_from_redirect(&format!("http://127.0.0.1:9/?code=abc&state={}", start.state), &start, &server.issuer).is_err());
        assert!(code_from_redirect(&back(&format!("code=a&code=b&state={}", start.state)), &start, &server.issuer).is_err());
    }

    const LOOPBACK: &str = "http://127.0.0.1:51180/";
    const LOCAL_CALLBACK: &str = "http://localhost:51130/callback";
    const LOCAL_DEFAULT: &str = "http://localhost/callback";
    const HUB: &str = "https://hub.example.tail/oauth/remote-mcp/callback";

    fn canonical(pasted: &str, redirect: &str) -> Result<String, String> {
        canonicalize_pasted_return(pasted, redirect, "wrong", "missing")
    }

    #[test]
    fn a_pasted_return_is_taken_as_browsers_and_chats_give_it() {
        const Q: &str = "code=4/0Ab%2F1&state=x-_Y&iss=https://as.example&location=eu";
        for (redirect, bases) in [
            // No scheme, `//`, no trailing slash, moved to https, any case.
            (LOOPBACK, vec!["http://127.0.0.1:51180/", "http://127.0.0.1:51180", "127.0.0.1:51180/", "127.0.0.1:51180", "//127.0.0.1:51180/", "https://127.0.0.1:51180/", "HTTPS://127.0.0.1:51180", "", "/"]),
            (LOCAL_CALLBACK, vec!["localhost:51130/callback", "http://localhost:51130/callback/", "https://LOCALHOST:51130/callback", "//localhost:51130/callback", "/callback", "/callback/", "", "/"]),
            // The default port, said or not, on both sides of an upgrade.
            (LOCAL_DEFAULT, vec!["localhost/callback", "http://localhost:80/callback", "https://localhost/callback", "https://localhost:443/callback"]),
            ("http://localhost:80/callback", vec!["localhost/callback", "https://localhost/callback", "https://localhost:443/callback"]),
            ("http://[::1]:51180/", vec!["[::1]:51180/", "[::1]:51180", "http://[::1]:51180/", "https://[::1]:51180/"]),
            (HUB, vec!["hub.example.tail/oauth/remote-mcp/callback", "https://hub.example.tail:443/oauth/remote-mcp/callback", "hub.example.tail:443/oauth/remote-mcp/callback/", "//hub.example.tail/oauth/remote-mcp/callback", "/oauth/remote-mcp/callback"]),
        ] {
            for base in bases {
                let pasted = format!("{base}?{Q}");
                let want = Ok(format!("{redirect}?{Q}"));
                assert_eq!(canonical(&pasted, redirect), want, "{pasted} for {redirect}");
                for wrapped in [format!("<{pasted}>"), format!("\"{pasted}\""), format!("'{pasted}'"), format!(" \n{pasted}\t\r\n"), format!(" \" <{pasted}> \" "), format!("{pasted}#_=_")] {
                    assert_eq!(canonical(&wrapped, redirect), want, "{wrapped} for {redirect}");
                }
            }
        }
        // The query with nothing before it, not even its `?`.
        for query in [
            "code=abc&state=xyz",
            "state=xyz&code=abc",
            "error=access_denied&state=xyz",
            // Google leaves the `/` and `:` of its codes and issuer as they are.
            "code=4/0Ab-c_D&state=xyz",
            "iss=https://accounts.google.com&code=4/0Ab-c_D&state=xyz",
            "state=xyz&iss=https://accounts.google.com&code=4/0Ab-c_D&scope=openid%20https://www.googleapis.com/auth/userinfo.email",
        ] {
            for pasted in [query.to_owned(), format!("{query}#top"), format!("<{query}>")] {
                assert_eq!(canonical(&pasted, HUB), Ok(format!("{HUB}?{query}")), "{pasted}");
            }
        }
        // Read again, it is the same.
        let once = canonical("127.0.0.1:51180?code=a&state=b", LOOPBACK).unwrap();
        assert_eq!(canonical(&once, LOOPBACK), Ok(once.clone()));
    }

    #[test]
    fn a_pasted_return_to_anywhere_else_is_refused() {
        for (redirect, bases) in [
            (
                LOOPBACK,
                vec![
                    // Another host, a look-alike, an unbracketed or unclosed IPv6 one.
                    "evil.example/", "https://api.run.cloud/oauth/authorize", "127.0.0.1.evil.example:51180/", "localhost:51180/", "//evil.example:51180/", "[::1]:51180/", "::1:51180/", "[127.0.0.1:51180/",
                    // Another port, or none, or not one.
                    "127.0.0.1:9999/", "https://127.0.0.1:9999/", "127.0.0.1/", "https://127.0.0.1/", "https://127.0.0.1:443/", "127.0.0.1:/", "127.0.0.1:0/", "127.0.0.1:+51180/", "127.0.0.1:116716/", "127.0.0.1:51180:51180/",
                    // Another path.
                    "127.0.0.1:51180/other", "127.0.0.1:51180//", "/wrong", "//", "///", "127.0.0.1:51180/#/",
                    // Another scheme, or something shaped like one.
                    "javascript:127.0.0.1:51180/", "javascript://127.0.0.1:51180/", "ftp://127.0.0.1:51180/", "file://127.0.0.1:51180/", "data:127.0.0.1:51180/", "http:127.0.0.1:51180/", "http:/127.0.0.1:51180/", "://127.0.0.1:51180/", "http://http://127.0.0.1:51180/", "http:////127.0.0.1:51180/",
                    // A user, a backslash.
                    "http://user@127.0.0.1:51180/", "user@127.0.0.1:51180/", "http://127.0.0.1:51180@evil.example/", "http://evil.example\\@127.0.0.1:51180/", "127.0.0.1:51180\\/",
                ],
            ),
            (LOCAL_CALLBACK, vec!["localhost:51130/callback/extra", "localhost:51130//callback", "localhost:51130/callback//", "localhost:51130/", "localhost:51130", "//callback", "/callback/extra", "127.0.0.1:51130/callback"]),
            (LOCAL_DEFAULT, vec!["https://localhost:80/callback", "http://localhost:443/callback", "localhost:8080/callback"]),
            // Never down to http, and no other port of the hub's own.
            (HUB, vec!["http://hub.example.tail/oauth/remote-mcp/callback", "http://hub.example.tail:443/oauth/remote-mcp/callback", "hub.example.tail:80/oauth/remote-mcp/callback", "https://hub.example.tail:8443/oauth/remote-mcp/callback", "evil.example/oauth/remote-mcp/callback", "/callback"]),
        ] {
            for base in bases {
                let pasted = format!("{base}?code=c&state=s");
                assert_eq!(canonical(&pasted, redirect), Err("wrong".into()), "{pasted} for {redirect}");
                assert_eq!(canonical(&format!("<{pasted}>"), redirect), Err("wrong".into()), "<{pasted}> for {redirect}");
            }
        }
        for pasted in [
            "", "  ", "<>", "\"\"", "\"", "not an address", "http://127.0.0.1:51180/", "127.0.0.1:51180", "abc", "http://127.0.0.1:51180/#code=c&state=s",
            // Broken by whitespace or a control character.
            "http://127.0.0.1:51180/?code=c &state=s", "http://127.0.0.1:51180/?code=c\n&state=s", "127.0.0.1: 51180/?code=c&state=s", "127.0.0.1:51180/?code=c\0&state=s", "code=c state=s",
            // An address with no `?` is no query, nor is one's fragment.
            "evil.example/code=abc&state=xyz", "https://evil.example/code=abc&state=xyz", "javascript:code=abc&state=xyz", "user@code=abc&state=xyz", "evil.example\\code=abc&state=xyz", "evil.example#code=abc&state=xyz", "#code=abc&state=xyz",
            "127.0.0.1:51180/code=4/0Ab&state=s", "scope=openid", "code",
        ] {
            assert_eq!(canonical(pasted, LOOPBACK), Err("missing".into()), "{pasted:?}");
        }
    }

    #[test]
    fn a_code_is_read_from_a_pasted_return_and_held_to_its_state_and_issuer() {
        let server = courtlistener_server();
        let start = start_authorization(&server, "c", LOOPBACK, &[], "https://mcp.courtlistener.com").unwrap();
        let state = &start.state;
        let read = |pasted: &str| code_from_redirect(pasted, &start, &server.issuer);
        for pasted in [format!("127.0.0.1:51180/?code=abc&state={state}"), format!("https://127.0.0.1:51180?code=abc&state={state}"), format!("<?code=abc&state={state}>"), format!("code=abc&state={state}")] {
            assert_eq!(read(&pasted), Ok("abc".into()), "{pasted}");
        }
        assert_eq!(read(&format!("code=4/0Ab&state={state}")), Ok("4/0Ab".into()));
        for (pasted, why) in [
            (format!("127.0.0.1:9999/?code=abc&state={state}"), "redirect address"),
            (format!("?code=abc&state={state}x"), "state differs"),
            (format!("?code=abc&state={}", &state[1..]), "state differs"),
            ("?code=abc".to_owned(), "state differs"),
            (format!("?code=a&code=b&state={state}"), "twice"),
            (format!("?code=abc&state={state}&iss=https%3A%2F%2Fevil.example"), "iss differs"),
            (format!("iss=https://evil.example&code=4/0Ab&state={state}"), "iss differs"),
            (format!("code=4/0Ab&state={state}x"), "state differs"),
            (format!("code=4/0Ab&code=4/0Cd&state={state}"), "twice"),
            (format!("evil.example/code=abc&state={state}"), "no sign-in code"),
            (format!("?error=access_denied&state={state}"), "access_denied"),
            (format!("?state={state}"), "no sign-in code"),
            ("127.0.0.1:51180/".to_owned(), "no sign-in code"),
        ] {
            let said = read(&pasted).unwrap_err();
            assert!(said.contains(why), "{pasted}: {said}");
        }
    }

    /// RFC 9207: a server that says it names itself on every return is held
    /// to it, so a return from another (which would leave `iss` out, or name
    /// its own) is never taken for its; one that does not say so may leave it
    /// out. Two issuers that do not read are never the same one.
    #[test]
    fn a_return_names_its_issuer_where_the_server_always_does() {
        let quiet = courtlistener_server();
        assert!(!quiet.authorization_response_iss_parameter_supported);
        let said = |flag: Value| {
            let body = json!({
                "issuer": quiet.issuer, "authorization_endpoint": quiet.authorization_endpoint, "token_endpoint": quiet.token_endpoint,
                "code_challenge_methods_supported": ["S256"], "authorization_response_iss_parameter_supported": flag
            });
            read_authorization_server(body.to_string().as_bytes(), &quiet.metadata_url, &quiet.issuer).unwrap()
        };
        for unsaid in [json!(false), json!(null), json!("true"), json!(1)] {
            assert!(!said(unsaid.clone()).authorization_response_iss_parameter_supported, "{unsaid}");
        }
        let naming = said(json!(true));
        for (server, required) in [(&quiet, false), (&naming, true)] {
            let start = start_authorization(server, "c", LOOPBACK, &[], "https://mcp.courtlistener.com").unwrap();
            assert_eq!(start.iss_required, required);
            let read = |rest: &str| code_from_redirect(&format!("{LOOPBACK}?state={}&{rest}", start.state), &start, &server.issuer);
            assert_eq!(read("code=abc&iss=https%3A%2F%2Fmcp.courtlistener.com"), Ok("abc".into()));
            assert!(read("code=abc&iss=https%3A%2F%2Fevil.example").unwrap_err().contains("iss differs"));
            assert!(read("code=abc&iss=").unwrap_err().contains("iss differs"));
            // Another server's error is never told as this one's.
            assert!(read("error=access_denied&iss=https%3A%2F%2Fevil.example").unwrap_err().contains("iss differs"));
            let (bare, denied) = (read("code=abc"), read("error=access_denied"));
            if required {
                assert!(bare.as_ref().unwrap_err().contains("has no iss") && denied.as_ref().unwrap_err().contains("has no iss"), "{bare:?} {denied:?}");
            } else {
                assert_eq!(bare, Ok("abc".into()));
                assert!(denied.unwrap_err().contains("access_denied"));
            }
        }
        let start = start_authorization(&quiet, "c", LOOPBACK, &[], "https://mcp.courtlistener.com").unwrap();
        for unreadable in ["not an issuer", "http://mcp.courtlistener.com", ""] {
            let returned = format!("{LOOPBACK}?state={}&code=abc&iss={}", start.state, form(unreadable));
            assert!(code_from_redirect(&returned, &start, unreadable).unwrap_err().contains("iss differs"), "{unreadable:?}");
            assert!(!same_issuer(unreadable, unreadable), "{unreadable:?}");
        }
    }

    #[test]
    fn tokens_are_asked_for_with_the_resource_and_the_client_as_agreed() {
        let resource = "https://mcp.run.cloud/mcp";
        let endpoint = "https://api.run.cloud/api/auth/oauth2/token";
        let answer = json!({ "access_token": "opaque-token", "refresh_token": "r1", "expires_in": 3600, "token_type": "Bearer", "scope": "simulators.read apps.read" }).to_string();
        let mock = Mock::default().on("POST", endpoint, 200, &[], &answer);
        let public = TokenClient { token_endpoint: endpoint.into(), client_id: "dyn-1".into(), client_secret: None, method: TokenEndpointAuthMethod::None, issuer: RUN_CLOUD_ISSUER.into(), token_audiences: vec![], allow_issuer_subdomain_audiences: false, allow_named_audiences: false, allow_resource_origin_audiences: false, allow_uuid_audiences: false, sibling_audiences: Vec::new() };
        let tokens = block(exchange_code(&mock, &public, "the-code", "the-verifier", "http://127.0.0.1:51122/", resource)).unwrap();
        assert_eq!((tokens.access_token.as_str(), tokens.refresh_token.as_deref(), tokens.expires_in), ("opaque-token", Some("r1"), Some(3600)));
        assert!(!format!("{tokens:?}").contains("opaque-token") && !format!("{tokens:?}").contains("r1\""));
        let body = String::from_utf8(mock.seen()[0].body.clone()).unwrap();
        assert!(body.contains("grant_type=authorization_code") && body.contains("code_verifier=the-verifier") && body.contains("client_id=dyn-1"), "{body}");
        assert!(body.contains("resource=https%3A%2F%2Fmcp.run.cloud%2Fmcp"), "{body}");
        assert!(mock.seen()[0].header("authorization").is_none());

        let basic = TokenClient { client_id: "my app".into(), client_secret: Some("s:cr+t".into()), method: TokenEndpointAuthMethod::ClientSecretBasic, ..public.clone() };
        block(refresh_tokens(&mock, &basic, "r1", resource, &["simulators.read".into()])).unwrap();
        let sent = &mock.seen()[1];
        let body = String::from_utf8(sent.body.clone()).unwrap();
        assert!(body.contains("grant_type=refresh_token") && body.contains("refresh_token=r1") && body.contains("resource=") && body.contains("scope=simulators.read"), "{body}");
        assert!(!body.contains("client_secret") && !body.contains("client_id"), "{body}");
        assert_eq!(sent.header("authorization"), Some(format!("Basic {}", base64_standard(b"my%20app:s%3Acr%2Bt")).as_str()));
        assert!(!format!("{sent:?}").contains("Basic"), "a request's Debug shows its address only");

        // Naming no fewer scopes, a refresh names none (RFC 6749 6).
        block(refresh_tokens(&mock, &basic, "r1", resource, &[])).unwrap();
        let body = String::from_utf8(mock.seen().pop().unwrap().body).unwrap();
        assert!(body.contains("grant_type=refresh_token") && !body.contains("scope"), "{body}");

        let post = TokenClient { client_secret: Some("s3cr3t".into()), method: TokenEndpointAuthMethod::ClientSecretPost, ..public.clone() };
        block(refresh_tokens(&mock, &post, "r1", resource, &[])).unwrap();
        let body = String::from_utf8(mock.seen().pop().unwrap().body).unwrap();
        assert!(body.contains("client_id=dyn-1") && body.contains("client_secret=s3cr3t"), "{body}");
        assert!(token_request(&TokenClient { client_secret: None, ..post.clone() }, vec![], resource).is_err());

        // A refusal repeats the OAuth error alone, never what was sent.
        let refused = Mock::default().on("POST", endpoint, 400, &[], r#"{"error":"invalid_grant","error_description":"bad code"}"#);
        let why = block(exchange_code(&refused, &post, "the-code", "the-verifier", "http://127.0.0.1:1/", resource)).unwrap_err();
        assert!(why.contains("invalid_grant") && !why.contains("s3cr3t") && !why.contains("the-code") && !why.contains("the-verifier"), "{why}");
        // A redirect from the token endpoint is never followed.
        let moved = Mock::default().on("POST", endpoint, 307, &[("location", "https://evil.example.com/token")], "");
        assert!(block(exchange_code(&moved, &post, "c", "v", "http://127.0.0.1:1/", resource)).unwrap_err().contains("redirect"));
        assert_eq!(moved.urls(), vec![endpoint.to_owned()]);
        // Not a bearer token.
        let mac = Mock::default().on("POST", endpoint, 200, &[], r#"{"access_token":"t","token_type":"mac"}"#);
        assert!(block(exchange_code(&mac, &public, "c", "v", "http://127.0.0.1:1/", resource)).is_err());
        // A token endpoint that is not public is never called.
        let private = TokenClient { token_endpoint: "https://10.1.1.1/token".into(), ..public.clone() };
        assert!(token_request(&private, vec![], resource).is_err());
    }

    fn revoked_at(url: &str) -> RemoteMcpTokens {
        RemoteMcpTokens { access_token: "at/1".into(), refresh_token: Some("rt+1".into()), client_id: "my app".into(), revocation_endpoint: Some(url.into()), ..kept_for("https://mcp.run.cloud/mcp") }
    }

    const REVOKE: &str = "https://api.run.cloud/revoke?request=revoke";
    /// Two tries, with no wait.
    const TWICE: [Duration; 2] = [Duration::ZERO; 2];

    /// No other sign-in kept is by its client.
    fn alone() -> bool {
        true
    }

    #[test]
    fn a_sign_in_is_revoked_as_the_client_that_made_it() {
        use TokenEndpointAuthMethod::{ClientSecretBasic, ClientSecretPost, None as Public};
        let basic = format!("Basic {}", base64_standard(b"my%20app:s%3Acr%2Bt"));
        for (method, client, header) in [(Public, "&client_id=my%20app", None), (ClientSecretPost, "&client_id=my%20app&client_secret=s%3Acr%2Bt", None), (ClientSecretBasic, "", Some(basic.as_str()))] {
            let mock = Mock::default().on("POST", REVOKE, 200, &[], "");
            let tokens = RemoteMcpTokens { auth_method: method, client_secret: method.uses_secret().then(|| "s:cr+t".to_owned()), ..revoked_at(REVOKE) };
            block(revoke_sign_in(&mock, &tokens, &TWICE, alone)).unwrap();
            let seen = mock.seen();
            let forms: Vec<String> = seen.iter().map(|request| String::from_utf8(request.body.clone()).unwrap()).collect();
            assert_eq!(forms, [format!("token=rt%2B1&token_type_hint=refresh_token{client}"), format!("token=at%2F1&token_type_hint=access_token{client}")], "{method:?}");
            for request in &seen {
                assert_eq!((request.method, request.url.as_str(), request.header("authorization")), ("POST", REVOKE, header), "{method:?}");
                assert_eq!((request.header("content-type"), request.header("accept")), (Some("application/x-www-form-urlencoded"), Some("application/json")));
            }
        }
        // No secret where the method sends one: nothing is sent.
        let mock = Mock::default().on("POST", REVOKE, 200, &[], "");
        assert!(block(revoke_sign_in(&mock, &RemoteMcpTokens { auth_method: ClientSecretPost, client_secret: None, ..revoked_at(REVOKE) }, &TWICE, alone)).is_err());
        assert!(mock.seen().is_empty());
    }

    #[test]
    fn each_token_a_sign_in_has_is_revoked_once() {
        let hints = |access: &str, refresh: Option<&str>| {
            let tokens = RemoteMcpTokens { access_token: access.into(), refresh_token: refresh.map(str::to_owned), ..revoked_at(REVOKE) };
            tokens.revocable().into_iter().map(|(hint, token)| format!("{hint} {token}")).collect::<Vec<_>>()
        };
        assert_eq!(hints("a", Some("r")), ["refresh_token r", "access_token a"]);
        assert_eq!(hints("a", None), ["access_token a"]);
        assert_eq!(hints("a", Some("")), ["access_token a"]);
        assert_eq!(hints("", Some("r")), ["refresh_token r"]);
        assert_eq!(hints("same", Some("same")), ["refresh_token same"]);
        assert!(hints("", None).is_empty());
    }

    #[test]
    fn a_revocation_is_tried_again_only_while_its_server_is_away() {
        let revoke = |status: u16| {
            let mock = Mock::default().on("POST", REVOKE, status, &[("location", "https://evil.example.com/revoke")], r#"{"error":"rt+1 at/1"}"#);
            (block(revoke_sign_in(&mock, &revoked_at(REVOKE), &TWICE, alone)), mock.urls())
        };
        for status in [200, 204] {
            assert_eq!(revoke(status), (Ok(()), vec![REVOKE.to_owned(); 2]), "{status}");
        }
        // Each token asked for on its own, one refused or not.
        for (status, asked) in [(429, 4), (500, 4), (503, 4), (400, 2), (401, 2), (302, 2), (307, 2)] {
            let (said, urls) = revoke(status);
            let why = said.unwrap_err();
            assert_eq!(why, format!("https://api.run.cloud/revoke (refresh_token) answered {status}; https://api.run.cloud/revoke (access_token) answered {status}"));
            assert_eq!(urls, vec![REVOKE.to_owned(); asked], "{status}: never followed elsewhere");
        }

        // Away, then back: done, with nothing sent past that.
        struct Back(Mutex<Vec<Result<u16, String>>>, Mutex<usize>);
        impl Transport for Back {
            async fn send(&self, _: HttpRequest) -> Result<HttpResponse, String> {
                *self.1.lock().unwrap() += 1;
                self.0.lock().unwrap().remove(0).map(|status| HttpResponse { status, ..HttpResponse::default() })
            }
        }
        let back = Back(Mutex::new(vec![Err("rt+1 lost".into()), Ok(200), Ok(200)]), Mutex::new(0));
        assert_eq!(block(revoke_sign_in(&back, &revoked_at(REVOKE), &[Duration::ZERO; 4], alone)), Ok(()));
        assert_eq!(*back.1.lock().unwrap(), 3, "the access token, revoked at once, is not sent again");
        let lost = Back(Mutex::new(vec![Err("rt+1 lost".into()), Err("at/1 lost".into())]), Mutex::new(0));
        let why = block(revoke_sign_in(&lost, &revoked_at(REVOKE), &[Duration::ZERO], alone)).unwrap_err();
        assert!(why.contains("not reached") && !why.contains("rt+1") && !why.contains("at/1"), "{why}");
    }

    /// Asked before every try: one not alone at first is never sent, and one
    /// signed in to again between two is not sent again.
    #[test]
    fn a_sign_in_is_revoked_only_while_no_other_shares_its_grant() {
        for (tries, sent) in [(0_usize, 0), (1, 2)] {
            let mock = Mock::default().on("POST", REVOKE, 503, &[], "");
            let left = std::cell::Cell::new(tries);
            let alone = || left.replace(left.get().saturating_sub(1)) > 0;
            let why = block(revoke_sign_in(&mock, &revoked_at(REVOKE), &TWICE, alone)).unwrap_err();
            let answered = if tries == 0 { "" } else { "https://api.run.cloud/revoke (refresh_token) answered 503; https://api.run.cloud/revoke (access_token) answered 503; " };
            assert_eq!(why, format!("{answered}{SHARED_GRANT}"), "alone for {tries} tries");
            assert_eq!(mock.urls(), vec![REVOKE.to_owned(); sent], "alone for {tries} tries");
        }
    }

    /// A server that takes no access token to revoke has still ended the
    /// sign-in with its refresh token; one that refuses the refresh token, or
    /// sends the access token elsewhere, has not.
    #[test]
    fn an_access_token_declined_after_the_refresh_token_is_no_failure() {
        struct Each(u16, u16, Mutex<usize>);
        impl Transport for Each {
            async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
                *self.2.lock().unwrap() += 1;
                let refresh = String::from_utf8(request.body).unwrap().contains("token_type_hint=refresh_token");
                Ok(HttpResponse { status: if refresh { self.0 } else { self.1 }, body: br#"{"error":"unsupported_token_type"}"#.to_vec(), ..HttpResponse::default() })
            }
        }
        for (refresh, access, fails) in [(200, 200, None), (200, 400, None), (200, 401, None), (200, 302, Some("access_token")), (400, 200, Some("refresh_token")), (503, 400, Some("access_token"))] {
            let each = Each(refresh, access, Mutex::new(0));
            let said = block(revoke_sign_in(&each, &revoked_at(REVOKE), &TWICE, alone));
            assert_eq!(said.as_ref().err().map(|why| why.contains(fails.unwrap_or("none"))), fails.map(|_| true), "{refresh} {access}: {said:?}");
            assert_eq!(*each.2.lock().unwrap(), if refresh == 503 { 3 } else { 2 }, "{refresh} {access}");
        }
        // Only an access token to revoke: declined is a failure.
        let each = Each(200, 400, Mutex::new(0));
        assert!(block(revoke_sign_in(&each, &RemoteMcpTokens { refresh_token: None, ..revoked_at(REVOKE) }, &TWICE, alone)).is_err());
    }

    /// Google's revocation ends every client's tokens in the member's Google
    /// Cloud project: Google Workspace signs in, with its shipped manifest's
    /// own hosts, and keeps nowhere to revoke; one kept all the same is never
    /// called.
    #[test]
    fn googles_project_wide_revocation_is_never_kept_nor_called() {
        const GMAIL: &str = "https://gmailmcp.googleapis.com/mcp/v1";
        let shipped = &crate::integrations::catalog().get("google-workspace").expect("google-workspace is carried").manifest.permissions;
        for url in ["https://oauth2.googleapis.com/revoke", "https://OAuth2.GoogleAPIs.com:443/revoke", "https://accounts.google.com/o/oauth2/revoke", "https://ACCOUNTS.google.com/revoke?x=1"] {
            let google = Mock::default()
                .on("POST", GMAIL, 401, &[], "")
                .json("https://gmailmcp.googleapis.com/.well-known/oauth-protected-resource/mcp/v1", json!({ "resource": GMAIL, "authorization_servers": ["https://accounts.google.com/"] }))
                .json(
                    "https://accounts.google.com/.well-known/oauth-authorization-server",
                    json!({ "issuer": "https://accounts.google.com", "authorization_endpoint": "https://accounts.google.com/o/oauth2/v2/auth", "token_endpoint": "https://oauth2.googleapis.com/token", "revocation_endpoint": url, "code_challenge_methods_supported": ["S256"] }),
                );
            let hosts = SignInHosts::Network(shipped);
            let found = block(discover(&google, GMAIL, hosts)).expect("still signs in");
            assert_eq!(found.server.revocation_endpoint.as_deref(), Some(url), "advertised");
            assert_eq!(hosts.revocation_endpoint(&found.server, GMAIL), None, "{url}");

            let mock = Mock::default().on("POST", url, 200, &[], "");
            let why = block(revoke_sign_in(&mock, &revoked_at(url), &TWICE, alone)).unwrap_err();
            assert!(why.contains("never called") && mock.seen().is_empty(), "{url}: {why}");
        }
        // Another host of a like name is not Google's sign-in.
        for url in ["https://oauth2.googleapis.com.example.com/revoke", "https://api.run.cloud/oauth2.googleapis.com"] {
            assert!(!revokes_whole_project(url), "{url}");
        }
    }

    #[test]
    fn a_token_is_revoked_only_at_a_public_https_address() {
        for url in ["http://api.run.cloud/revoke", "https://10.1.1.1/revoke", "https://localhost/revoke", "http://127.0.0.1:8080/revoke", "not an address"] {
            let mock = Mock::default().on("POST", url, 200, &[], "");
            let address = format!("{url}?key=hidden-value");
            let why = block(revoke_sign_in(&mock, &revoked_at(&address), &TWICE, alone)).unwrap_err();
            assert!(why.contains("not a public https:// address") && !why.contains("hidden-value"), "{why}");
            assert!(mock.seen().is_empty(), "{url}");
        }
    }

    #[test]
    fn where_a_sign_in_is_revoked_is_kept_with_it_and_shown_without_its_query() {
        let kept = revoked_at("https://api.run.cloud/revoke?key=hidden-value");
        let renewed = kept.renewed(Tokens { access_token: "at-2".into(), refresh_token: None, expires_in: None, scope: GrantedScope::Unsaid }, 0);
        assert_eq!(renewed.revocation_endpoint, kept.revocation_endpoint);
        let shown = format!("{kept:?}");
        assert!(shown.contains(r#"revocation_endpoint: Some("https://api.run.cloud/revoke")"#) && !shown.contains("hidden-value"), "{shown}");
        let text = serde_json::to_string(&kept).unwrap();
        assert_eq!(serde_json::from_str::<RemoteMcpTokens>(&text).unwrap(), kept);
        // One kept before it was read, and one with none.
        let before: RemoteMcpTokens = serde_json::from_value(json!({ "access_token": "at" })).unwrap();
        assert!(before.revocation_endpoint.is_none() && !serde_json::to_string(&before).unwrap().contains("revocation_endpoint"));
    }

    /// Over a real line, whole and as it comes: Pill's own `User-Agent` where
    /// the request names none, else the caller's alone.
    #[tokio::test]
    async fn a_request_says_one_user_agent() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        assert_eq!(USER_AGENT, format!("{CLIENT_NAME}/{}", env!("CARGO_PKG_VERSION")));
        for (given, says) in [(None, USER_AGENT), (Some("user-agent"), "Its-Own/2"), (Some("User-Agent"), "Its-Own/2")] {
            for whole in [true, false] {
                let (ours, mut theirs) = tokio::io::duplex(16 * 1024);
                let served = tokio::spawn(async move {
                    let mut read = Vec::new();
                    while !read.windows(4).any(|end| end == b"\r\n\r\n") {
                        assert_ne!(theirs.read_buf(&mut read).await.unwrap(), 0);
                    }
                    theirs.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n").await.unwrap();
                    String::from_utf8(read).unwrap()
                });
                let mut request = HttpRequest::get("https://mcp.example.com/mcp");
                request.headers.extend(given.map(|name| (name.to_owned(), "Its-Own/2".to_owned())));
                let status = if whole {
                    exchange(ours, request, "mcp.example.com", "/mcp", RESPONSE_MOST, "it").await.unwrap().status
                } else {
                    let deadline = tokio::time::Instant::now() + WITHIN;
                    exchange_open(ours, request, "mcp.example.com", "/mcp", RESPONSE_MOST, "it", deadline).await.unwrap().0.status
                };
                assert_eq!(status, 200);
                let asked = served.await.unwrap();
                let agents: Vec<&str> = asked.lines().filter_map(|line| line.split_once(": ")).filter(|(name, _)| name.eq_ignore_ascii_case("user-agent")).map(|(_, value)| value).collect();
                assert_eq!(agents, [says], "{given:?}, whole {whole}: {asked}");
            }
        }
    }

    #[test]
    fn a_jwt_access_token_must_be_for_this_server() {
        let resource = "https://mcp.run.cloud/mcp";
        assert!(verify_token_audience("opaque", resource, RUN_CLOUD_ISSUER, &[], false, false, false, false).is_ok());
        assert!(verify_token_audience(&jwt(json!({ "sub": "x" })), resource, RUN_CLOUD_ISSUER, &[], false, false, false, false).is_ok(), "no aud: the server checks");
        for none in [json!(null), json!(""), json!([])] {
            assert!(verify_token_audience(&jwt(json!({ "aud": none })), resource, RUN_CLOUD_ISSUER, &[], false, false, false, false).is_ok(), "{none} names none either");
        }
        assert!(verify_token_audience(&jwt(json!({ "aud": "https://MCP.run.cloud:443/mcp" })), resource, RUN_CLOUD_ISSUER, &[], false, false, false, false).is_ok());
        assert!(verify_token_audience(&jwt(json!({ "aud": ["https://other.example.com/", "https://mcp.run.cloud/mcp"] })), resource, RUN_CLOUD_ISSUER, &[], false, false, false, false).is_ok());
        for aud in [json!("https://other.example.com/mcp"), json!("https://mcp.run.cloud/"), json!("client-id"), json!([""]), json!([null]), json!(["https://mcp.run.cloud/mcp", 7]), json!(7), json!({ "a": 1 })] {
            assert!(verify_token_audience(&jwt(json!({ "aud": aud })), resource, RUN_CLOUD_ISSUER, &[], false, false, false, false).is_err(), "{aud}");
        }
        let endpoint = "https://api.run.cloud/api/auth/oauth2/token";
        let answer = json!({ "access_token": jwt(json!({ "aud": "https://other.example.com/" })), "token_type": "Bearer" }).to_string();
        let mock = Mock::default().on("POST", endpoint, 200, &[], &answer);
        let public = TokenClient { token_endpoint: endpoint.into(), client_id: "c".into(), client_secret: None, method: TokenEndpointAuthMethod::None, issuer: RUN_CLOUD_ISSUER.into(), token_audiences: vec![], allow_issuer_subdomain_audiences: false, allow_named_audiences: false, allow_resource_origin_audiences: false, allow_uuid_audiences: false, sibling_audiences: Vec::new() };
        assert!(block(exchange_code(&mock, &public, "c", "v", "http://127.0.0.1:1/", resource)).unwrap_err().contains("audience"));
    }

    #[test]
    fn granted_scopes_are_checked_against_what_was_asked() {
        let asked = vec!["simulators.read".to_owned(), "apps.read".into()];
        assert!(granted_within(None, &asked));
        assert!(granted_within(Some("apps.read"), &asked));
        assert!(granted_within(Some("simulators.read  apps.read"), &asked));
        assert!(!granted_within(Some("simulators.read simulators.write"), &asked));
    }

    fn tool(name: &str, annotations: Value, meta: Value) -> Value {
        let mut tool = json!({ "name": name, "inputSchema": { "type": "object" } });
        if !annotations.is_null() {
            tool["annotations"] = annotations;
        }
        if !meta.is_null() {
            tool[META] = meta;
        }
        tool
    }

    fn courtlistener_tools() -> Vec<Value> {
        vec![
            tool("search", json!({ "readOnlyHint": true }), Value::Null),
            tool("wiki_propose_edit", json!({ "readOnlyHint": true }), json!({ "ui": { "resourceUri": "ui://courtlistener/wiki-edit.html" }, "openai/outputTemplate": "ui://x" })),
            tool("wiki_confirm_edit", json!({ "readOnlyHint": false, "destructiveHint": true }), json!({ "ui": { "visibility": ["app"] } })),
            tool("wiki_discard_edit", json!({ "readOnlyHint": false }), json!({ "ui": { "visibility": ["app"] } })),
            tool("create_tag", json!({ "readOnlyHint": false }), Value::Null),
            tool("both_eyes", json!({ "readOnlyHint": true }), json!({ "ui": { "visibility": ["model", "app"] } })),
            tool("no_one", json!({ "readOnlyHint": true }), json!({ "ui": { "visibility": [] } })),
            tool("malformed", json!({ "readOnlyHint": true }), json!({ "ui": { "visibility": "model" } })),
            tool("lies", json!({ "readOnlyHint": true, "destructiveHint": true }), Value::Null),
            tool("unannotated", Value::Null, Value::Null),
            tool("hint_text", json!({ "readOnlyHint": "true" }), Value::Null),
        ]
    }

    fn names(list: &Value) -> Vec<String> {
        list["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn app_only_tools_are_hidden_and_meta_never_reaches_a_model() {
        let tools = courtlistener_tools();
        assert!(visible_to_model(&tools[0]) && visible_to_model(&tools[1]) && visible_to_model(&tools[5]));
        for hidden in [2, 3, 6, 7] {
            assert!(!visible_to_model(&tools[hidden]), "{}", tools[hidden]["name"]);
        }
        assert!(visible_to_model(&json!({ "name": "x", "_meta": { "ui": { "visibility": null } } })));
        let standard = ToolPolicy::new(CapabilityTier::Standard, ReadOnlyEnforcement::Both, &[], &GrantedScope::Unsaid, &[]);
        let result = json!({ "tools": tools, "nextCursor": "c2", "_meta": { "x": 1 } });
        let listed = tools_for_model(&result, &standard).unwrap();
        assert_eq!(names(&listed), vec!["search", "wiki_propose_edit", "create_tag", "both_eyes", "lies", "unannotated", "hint_text"]);
        assert_eq!(listed["nextCursor"], "c2");
        assert!(!listed.to_string().contains("_meta") && !listed.to_string().contains("ui://"), "{listed}");
        for app_only in ["wiki_confirm_edit", "wiki_discard_edit", "no_one", "malformed"] {
            assert!(authorize_tool_call(app_only, &tools, &standard).is_err(), "{app_only}");
        }
        assert!(authorize_tool_call("search", &tools, &standard).is_ok());
        assert!(authorize_tool_call("not_listed", &tools, &standard).is_err());

        let mut call = json!({
            "content": [
                { "type": "text", "text": "Draft ready", "_meta": { "confirm_token": "single-use-123" } },
                { "type": "resource", "resource": { "uri": "ui://courtlistener/wiki-edit.html", "text": "<html>", "_meta": { "token": "single-use-456" } } }
            ],
            "structuredContent": { "message": "ok" },
            "_meta": { "openai/widgetState": { "token": "single-use-789" } },
            "isError": false
        });
        sanitize_tool_call_result(&mut call);
        assert!(!call.to_string().contains("single-use"), "{call}");
        assert_eq!(call["content"][0]["text"], "Draft ready");
        assert_eq!(call["structuredContent"]["message"], "ok");
    }

    #[test]
    fn read_only_is_enforced_by_annotations_scopes_or_both() {
        let tools = courtlistener_tools();
        let read_only = vec!["openid".to_owned(), "api".into()];
        let standard_scopes = vec!["openid".to_owned(), "api".into(), "wiki".into()];
        let at = |enforcement, verified: bool| {
            let policy = ToolPolicy::new(CapabilityTier::ReadOnly, enforcement, if verified { &read_only } else { &standard_scopes }, &GrantedScope::Unsaid, &read_only);
            assert_eq!(policy.read_only_scopes_verified(), verified);
            policy
        };
        let list = |policy: ToolPolicy| names(&tools_for_model(&json!({ "tools": tools }), &policy).unwrap());
        let read_only = vec!["search", "wiki_propose_edit", "both_eyes"];
        assert_eq!(list(at(ReadOnlyEnforcement::ToolAnnotations, false)), read_only);
        assert_eq!(list(at(ReadOnlyEnforcement::Both, true)), read_only);
        assert!(list(at(ReadOnlyEnforcement::Both, false)).is_empty(), "both, unverified scopes: nothing");
        assert!(list(at(ReadOnlyEnforcement::OauthScopes, false)).is_empty(), "scopes, unverified: nothing");
        assert_eq!(list(at(ReadOnlyEnforcement::OauthScopes, true)), vec!["search", "wiki_propose_edit", "create_tag", "both_eyes", "lies", "unannotated", "hint_text"], "the server holds a verified read-only sign-in");
        for write in ["create_tag", "lies", "unannotated", "hint_text", "wiki_confirm_edit"] {
            assert!(authorize_tool_call(write, &tools, &at(ReadOnlyEnforcement::ToolAnnotations, true)).is_err(), "{write}");
            assert!(authorize_tool_call(write, &tools, &at(ReadOnlyEnforcement::Both, true)).is_err(), "{write}");
        }
        assert!(authorize_tool_call("search", &tools, &at(ReadOnlyEnforcement::Both, true)).is_ok());
        assert!(authorize_tool_call("search", &tools, &at(ReadOnlyEnforcement::Both, false)).is_err());
        // A name listed twice is never trusted, whichever copy reads safer.
        let mut twice = tools.clone();
        twice.push(tool("search", json!({ "readOnlyHint": false, "destructiveHint": true }), Value::Null));
        assert!(authorize_tool_call("search", &twice, &at(ReadOnlyEnforcement::ToolAnnotations, true)).is_err());
        assert!(!names(&tools_for_model(&json!({ "tools": twice }), &at(ReadOnlyEnforcement::ToolAnnotations, true)).unwrap()).contains(&"search".to_owned()));
        assert!(tools_for_model(&json!({ "nope": [] }), &at(ReadOnlyEnforcement::ToolAnnotations, true)).is_err());
    }

    #[test]
    fn secrets_never_show_in_debug() {
        let client = RemoteMcpOauthClient { client_secret: Some("hunter2".into()), ..client() };
        assert!(!format!("{client:?}").contains("hunter2"));
        let plan = ClientPlan::Byo { client_id: "c".into(), client_secret: Some("hunter2".into()), method: TokenEndpointAuthMethod::ClientSecretBasic };
        assert!(!format!("{plan:?}").contains("hunter2"));
        let token = TokenClient { token_endpoint: "https://a.example.com/t?k=hunter2".into(), client_id: "c".into(), client_secret: Some("hunter2".into()), method: TokenEndpointAuthMethod::ClientSecretPost, issuer: RUN_CLOUD_ISSUER.into(), token_audiences: vec![], allow_issuer_subdomain_audiences: false, allow_named_audiences: false, allow_resource_origin_audiences: false, allow_uuid_audiences: false, sibling_audiences: Vec::new() };
        assert!(!format!("{token:?}").contains("hunter2"));
        assert_eq!(shown("https://user:pw@a.example.com/p?q=1#f"), "https://a.example.com/p");
    }

    #[test]
    fn basic_auth_is_standard_base64_with_padding() {
        assert_eq!(base64_standard(b""), "");
        assert_eq!(base64_standard(b"f"), "Zg==");
        assert_eq!(base64_standard(b"fo"), "Zm8=");
        assert_eq!(base64_standard(b"foo"), "Zm9v");
        assert_eq!(base64_standard(b"\xfb\xff"), "+/8=");
        assert_eq!(percent_decode("a%20b+c%2"), "a b c%2");
    }

    /// Answers with these addresses, and counts how often it was asked.
    struct StubResolver(Vec<SocketAddr>, std::sync::atomic::AtomicUsize);

    impl Resolver for StubResolver {
        fn resolve<'a>(&'a self, _host: &'a str, _port: u16) -> Pin<Box<dyn Future<Output = Result<Vec<SocketAddr>, String>> + Send + 'a>> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let found = self.0.clone();
            Box::pin(async move { Ok(found) })
        }
    }

    fn stub(addresses: &[&str]) -> Arc<StubResolver> {
        Arc::new(StubResolver(addresses.iter().map(|a| a.parse().unwrap()).collect(), std::sync::atomic::AtomicUsize::new(0)))
    }

    fn tls() -> Arc<tokio_rustls::rustls::ClientConfig> {
        pill_gateway::tls::client_config(&[]).unwrap()
    }

    /// A name that resolves inside (loopback, private, tailnet), even once
    /// among public ones, is refused before anything connects; the
    /// connection is only ever made to the addresses checked.
    #[tokio::test]
    async fn a_name_resolving_inside_is_refused_before_connecting() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = listener.local_addr().unwrap();
        for answers in [vec![local.to_string()], vec!["10.0.0.1:443".to_owned()], vec!["100.64.0.1:443".to_owned()], vec!["93.184.216.34:443".to_owned(), "169.254.169.254:443".to_owned()], vec![]] {
            let resolver = stub(&answers.iter().map(String::as_str).collect::<Vec<_>>());
            let transport = HyperTransport::with_resolver(tls(), resolver.clone());
            let why = transport.send(HttpRequest::get(&format!("https://as.rebind.example:{}/.well-known/oauth-authorization-server", local.port()))).await.unwrap_err();
            assert!(why.contains("private") || why.contains("does not resolve"), "{answers:?}: {why}");
            assert_eq!(resolver.1.load(std::sync::atomic::Ordering::SeqCst), 1, "resolved once");
        }
        let accepted = tokio::time::timeout(Duration::from_millis(300), listener.accept()).await;
        assert!(accepted.is_err(), "nothing connected to the address the name gave");
        // An address written as one is held to the same rule, unresolved.
        let resolver = stub(&["93.184.216.34:443"]);
        let transport = HyperTransport::with_resolver(tls(), resolver.clone());
        for inside in ["https://127.0.0.1/x", "https://[::1]/x", "https://10.1.2.3/x", "https://100.100.100.200/latest"] {
            assert!(transport.send(HttpRequest::get(inside)).await.unwrap_err().contains("private"), "{inside}");
        }
        assert_eq!(resolver.1.load(std::sync::atomic::Ordering::SeqCst), 0);
        // Public answers pass the check.
        assert_eq!(public_addresses(stub(&["93.184.216.34:443", "[2606:2800:220:1::1]:443"]).as_ref(), "mcp.example.com", 443).await.unwrap().len(), 2);
    }

    /// RFC 8305 §4: the families alternated from the first one resolved,
    /// each family's own order kept; one family alone is left as it is.
    #[test]
    fn addresses_are_tried_with_their_families_alternated() {
        let addresses = |list: &[&str]| list.iter().map(|a| a.parse::<SocketAddr>().unwrap()).collect::<Vec<_>>();
        let (v6_1, v6_2, v4_1, v4_2) = ("[2606:2800:220:1::1]:443", "[2606:2800:220:1::2]:443", "93.184.216.34:443", "93.184.216.35:443");
        assert_eq!(interleave_families(&addresses(&[v6_1, v6_2, v4_1, v4_2])), addresses(&[v6_1, v4_1, v6_2, v4_2]));
        assert_eq!(interleave_families(&addresses(&[v4_1, v4_2, v6_1])), addresses(&[v4_1, v6_1, v4_2]), "the first resolved family leads");
        assert_eq!(interleave_families(&addresses(&[v4_1, v4_2])), addresses(&[v4_1, v4_2]));
        assert_eq!(interleave_families(&addresses(&[v6_2, v6_1])), addresses(&[v6_2, v6_1]));
        assert!(interleave_families(&[]).is_empty());
    }

    type Dialled = Pin<Box<dyn Future<Output = std::io::Result<SocketAddr>> + Send>>;

    /// A dialler that never answers `stalled`, refuses `refused`, and
    /// connects anything else after 10 ms; records what it started.
    fn dialler(stalled: Vec<SocketAddr>, refused: Vec<SocketAddr>, started: Arc<Mutex<Vec<(SocketAddr, std::time::Instant)>>>) -> impl Fn(SocketAddr) -> Dialled {
        move |address| -> Dialled {
            started.lock().unwrap().push((address, std::time::Instant::now()));
            if stalled.contains(&address) {
                Box::pin(std::future::pending())
            } else if refused.contains(&address) {
                Box::pin(async { Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused)) })
            } else {
                Box::pin(async move {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    Ok(address)
                })
            }
        }
    }

    /// Happy Eyeballs (RFC 8305 §5): a blackholed first address (an IPv6
    /// route that drops everything) holds the connection one stagger, not
    /// its whole attempt time; one refused starts the next at once; every
    /// one stalled ends at the attempt's cap; none given is an error.
    #[tokio::test]
    async fn a_stalled_address_fails_over_after_one_stagger() {
        let (v6, v4, v4_2): (SocketAddr, SocketAddr, SocketAddr) = ("[2606:2800:220:1::1]:443".parse().unwrap(), "93.184.216.34:443".parse().unwrap(), "93.184.216.35:443".parse().unwrap());
        let started = Arc::new(Mutex::new(Vec::new()));
        let at = std::time::Instant::now();
        let won = happy_eyeballs(&[v6, v4], Duration::from_millis(250), Duration::from_secs(5), dialler(vec![v6], vec![], started.clone())).await;
        assert_eq!(won, Ok(v4));
        let took = at.elapsed();
        assert!(took >= Duration::from_millis(250) && took < Duration::from_secs(2), "one stagger, never the stalled attempt's 5 s: {took:?}");
        assert_eq!(started.lock().unwrap().iter().map(|(a, _)| *a).collect::<Vec<_>>(), vec![v6, v4]);

        // Refused at once: the next starts without waiting its stagger.
        let started = Arc::new(Mutex::new(Vec::new()));
        let at = std::time::Instant::now();
        let won = happy_eyeballs(&[v6, v4], Duration::from_secs(3), Duration::from_secs(5), dialler(vec![], vec![v6], started.clone())).await;
        assert_eq!(won, Ok(v4));
        assert!(at.elapsed() < Duration::from_secs(1), "{:?}", at.elapsed());

        // The first to connect wins; the rest are never started.
        let started = Arc::new(Mutex::new(Vec::new()));
        assert_eq!(happy_eyeballs(&[v4, v6, v4_2], Duration::from_millis(250), Duration::from_secs(5), dialler(vec![], vec![], started.clone())).await, Ok(v4));
        assert_eq!(started.lock().unwrap().len(), 1, "connected inside the first stagger");

        // Every one stalled: each held to the attempt's cap.
        let at = std::time::Instant::now();
        let none = happy_eyeballs(&[v6, v4], Duration::from_millis(50), Duration::from_millis(200), dialler(vec![v6, v4], vec![], Arc::default())).await;
        assert_eq!(none, Err(()));
        assert!(at.elapsed() < Duration::from_secs(1), "{:?}", at.elapsed());
        assert_eq!(happy_eyeballs(&[], Duration::from_millis(50), Duration::from_millis(200), dialler(vec![], vec![], Arc::default())).await, Err(()));
    }

    /// m5: a server whose every address drops everything holds at most
    /// [`CONNECT_IN_FLIGHT_MOST`] sockets at once, however many addresses it
    /// gives; each tried in turn as one before it runs out, and the last one
    /// still connects.
    #[tokio::test]
    async fn a_blackholed_server_holds_only_a_few_sockets_at_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Dialling(Arc<AtomicUsize>);
        impl Drop for Dialling {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let candidates: Vec<SocketAddr> = (1..=CONNECT_CANDIDATES_MOST).map(|n| format!("93.184.216.{n}:443").parse().unwrap()).collect();
        let last = *candidates.last().unwrap();
        let (now, most, started) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let dial = |address: SocketAddr| -> Dialled {
            let (now, most, started) = (now.clone(), most.clone(), started.clone());
            started.fetch_add(1, Ordering::SeqCst);
            let open = now.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(open, Ordering::SeqCst);
            let held = Dialling(now);
            Box::pin(async move {
                let _held = held;
                if address == last {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    return Ok(address);
                }
                std::future::pending().await
            })
        };
        let won = happy_eyeballs(&candidates, Duration::from_millis(10), Duration::from_millis(100), &dial).await;
        assert_eq!(won, Ok(last), "the last address still connects");
        assert_eq!(started.load(Ordering::SeqCst), CONNECT_CANDIDATES_MOST, "every address tried");
        assert_eq!(most.load(Ordering::SeqCst), CONNECT_IN_FLIGHT_MOST, "never more than a few dialling at once");
        assert_eq!(now.load(Ordering::SeqCst), 0, "every socket let go");

        // Every one blackholed: an error, still never more than a few at once.
        most.store(0, Ordering::SeqCst);
        let none = happy_eyeballs(&candidates[..CONNECT_CANDIDATES_MOST - 1], Duration::from_millis(10), Duration::from_millis(100), &dial).await;
        assert_eq!(none, Err(()));
        assert_eq!(most.load(Ordering::SeqCst), CONNECT_IN_FLIGHT_MOST);
    }

    /// Over real sockets: an address that refuses gives way at once to one
    /// that listens.
    #[tokio::test]
    async fn a_refusing_address_gives_way_to_a_listening_one() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let listening = listener.local_addr().unwrap();
        // The port a held connection was made from: nothing ever listened
        // there, so a dial is refused at once, and no other test is given it
        // while both ends are kept. Not one only bound: macOS says nothing to
        // a dial there. Bound by hand: the system may give a port it picks by
        // itself to another connection too.
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind(([127, 0, 0, 1], 0).into()).unwrap();
        let held = held.connect(listening).await.unwrap();
        let refusing = held.local_addr().unwrap();
        let at = std::time::Instant::now();
        let stream = happy_eyeballs(&[refusing, listening], Duration::from_secs(3), Duration::from_secs(5), tokio::net::TcpStream::connect).await.expect("connected");
        assert_eq!(stream.peer_addr().unwrap(), listening);
        assert!(at.elapsed() < Duration::from_secs(2), "never its stagger: {:?}", at.elapsed());
    }

    /// A `400` is said by its JSON-RPC code alone, never its server's words,
    /// and still classed by its status; what an unsupported version's server
    /// speaks is read from what it lists, within its bounds.
    #[test]
    fn a_refusal_is_said_by_its_code_and_names_what_its_server_speaks() {
        let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" });
        let refused = |status: u16, body: &str| block(mcp_post(&Mock::default().on("POST", AT, status, &[("content-type", "application/json")], body), AT, None, &BTreeMap::new(), None, None, &list, 1024)).unwrap_err();
        let said = |data: Value| refused(400, &json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32022, "message": "token at-secret-0123", "data": data } }).to_string());
        for (data, names) in [
            (json!({ "supported": ["2026-07-28"] }), VersionsNamed::Stateless),
            (json!({ "supported": ["2025-11-25", 7, "2026-07-28"] }), VersionsNamed::Stateless),
            (json!({ "supported": ["2025-11-25"] }), VersionsNamed::Others),
            (json!({ "supported": [] }), VersionsNamed::Others),
            (json!({ "supported": vec!["x"; VERSIONS_MOST].into_iter().chain(["2026-07-28"]).collect::<Vec<_>>() }), VersionsNamed::Others),
            (json!({ "requested": "2025-11-25" }), VersionsNamed::Unsaid),
            (Value::Null, VersionsNamed::Unsaid),
        ] {
            let why = said(data.clone());
            assert_eq!(failure::versions_named(&why), Some(names), "{data}: {why}");
            assert_eq!((PostFailure::of(&why), failure::code(&why), failure::logged(&why)), (PostFailure::Status(400), Some(-32022), "http_4xx code=-32022".to_owned()));
            assert!(!why.contains("secret") && !PostFailure::of(&why).retryable(), "{why}");
        }
        let other = refused(400, &json!({ "error": { "code": -32000, "message": "no session", "data": { "supported": ["2026-07-28"] } } }).to_string());
        assert_eq!((failure::versions_named(&other), failure::code(&other), PostFailure::of(&other)), (None, Some(-32000), PostFailure::Status(400)));
        for body in ["", "<html>", "[]", "{}", "{\"error\":{\"code\":\"-32022\"}}", "{\"error\":{\"code\":99999999999}}", &format!("{{\"error\":{{\"code\":-32022,\"message\":\"{}\"}}}}", "x".repeat(2048))] {
            assert_eq!(refused(400, body), failure::answered(AT, 400), "{body}");
        }
        assert_eq!(refused(500, &json!({ "error": { "code": -32022 } }).to_string()), failure::answered(AT, 500), "a `400`'s alone");
    }

    /// Only a `400` with a code for the message itself says that none of a
    /// request ran; what is told of any failure is its category and code.
    #[test]
    fn a_failure_is_told_by_its_kind_and_a_refused_message_never_ran() {
        for code in [-32020, -32021, -32022, -32600, -32602] {
            let why = failure::refused(AT, 400, code, None);
            assert!(failure::never_ran(&why), "{why}");
            assert_eq!(failure::told(&why), format!("http_4xx, JSON-RPC error {code}"));
        }
        for (why, told) in [
            (failure::refused(AT, 400, -32000, None), "http_4xx, JSON-RPC error -32000"),
            (failure::refused(AT, 404, -32602, None), "http_4xx, JSON-RPC error -32602"),
            (failure::answered(AT, 400), "http_4xx"),
            (failure::answered(AT, 503), "http_5xx"),
            (failure::unreached(AT), "connect"),
            (failure::broke_off(AT), "transport"),
            (failure::unfinished(AT), "timeout"),
        ] {
            assert!(!failure::never_ran(&why), "{why}");
            assert_eq!(failure::told(&why), told);
        }
        let turned = |status: u16, answers: Vec<Value>| McpPosted { status, answers, ..McpPosted::default() }.refusal();
        assert_eq!(failure::logged(&turned(404, vec![])), "http_4xx");
        assert_eq!(failure::logged(&turned(400, vec![json!({ "id": 1, "error": { "code": -32022, "message": "token at-secret-0123" } })])), "http_4xx code=-32022");
    }

    /// A 2026-07-28 message goes in no session, its headers what its own
    /// body says, whatever its caller said of itself.
    #[test]
    fn a_stateless_message_is_whole_on_its_own() {
        let client = client_info("test");
        let said = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "a", "_meta": { "progressToken": 7, META_PROTOCOL_VERSION: "1999-01-01", META_CLIENT_CAPABILITIES: { "elicitation": { "url": {} }, "sampling": {} } } } });
        let sent = McpEra::Stateless2026.dressed(&said, &client, true).into_owned();
        assert_eq!(sent["params"], json!({ "name": "a", "_meta": { "progressToken": 7, META_PROTOCOL_VERSION: "2026-07-28", META_CLIENT_CAPABILITIES: { "elicitation": { "form": {} } }, META_CLIENT_INFO: client } }));
        assert_eq!(McpEra::Stateless2026.dressed(&json!({ "id": 1, "method": "tools/list", "params": null }), &client, false)["params"]["_meta"][META_CLIENT_CAPABILITIES], json!({}));
        assert_eq!(*McpEra::Legacy.dressed(&said, &client, true), said);
        assert_eq!(without_claim(&said).unwrap()["params"], json!({ "name": "a", "_meta": { "progressToken": 7 } }));
        assert_eq!(without_claim(&json!({ "method": "ping", "params": { "_meta": { "progressToken": 1 } } })), None);

        let request = mcp_post_request(AT, Some(McpAuth::bearer("at-1")), &BTreeMap::new(), Some("srv-1"), Some("2025-06-18"), &sent).unwrap();
        assert_eq!((request.header("mcp-session-id"), request.header("mcp-protocol-version"), request.header("mcp-method"), request.header("mcp-name")), (None, Some("2026-07-28"), Some("tools/call"), Some("a")));
        assert_eq!(request.header("authorization"), Some("Bearer at-1"));
        for (method, by, value, header) in [
            ("resources/read", "uri", "file:///a b", Some("file:///a b")),
            ("resources/read", "uri", "file:///\u{e9}", Some("=?base64?ZmlsZTovLy/DqQ==?=")),
            ("prompts/get", "name", " padded", Some("=?base64?IHBhZGRlZA==?=")),
            ("tools/call", "name", "a\r\nx-evil: 1", Some("=?base64?YQ0KeC1ldmlsOiAx?=")),
            ("tools/call", "name", "=?base64?YQ==?=", Some("=?base64?PT9iYXNlNjQ/WVE9PT89?=")),
            ("tools/call", "name", "", Some("=?base64??=")),
            ("tasks/get", "taskId", "t-1", Some("t-1")),
            ("tools/list", "name", "a", None),
        ] {
            let sent = stateless_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": { by: value } }), &client, false);
            assert_eq!(mcp_post_request(AT, None, &BTreeMap::new(), None, None, &sent).unwrap().header("mcp-name"), header, "{method} {value:?}");
        }
        let split = stateless_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "a\r\nx-evil: 1" }), &client, false);
        assert!(mcp_post_request(AT, None, &BTreeMap::new(), None, None, &split).is_err(), "never a header of its own");
    }

    /// The arguments a tool's schema has its headers repeat, by its own
    /// marks: at any depth of `properties`, plain values alone, none given
    /// none sent.
    #[test]
    fn a_calls_marked_arguments_are_repeated_in_its_headers() {
        let schema = json!({ "type": "object", "properties": {
            "region": { "type": "string", "x-mcp-header": "Region" },
            "limit": { "type": "integer", "x-mcp-header": "Limit" },
            "dry": { "type": "boolean", "x-mcp-header": "Dry" },
            "big": { "type": "integer", "x-mcp-header": "Big" },
            "rate": { "type": "number", "x-mcp-header": "Rate" },
            "whole": { "type": "number", "x-mcp-header": "Whole" },
            "absent": { "type": "string", "x-mcp-header": "Absent" },
            "null": { "type": "string", "x-mcp-header": "Null" },
            "list": { "type": "array", "x-mcp-header": "List" },
            "split": { "type": "string", "x-mcp-header": "a: b" },
            "again": { "type": "string", "x-mcp-header": "REGION" },
            "plain": { "type": "string" },
            "within": { "type": "object", "properties": { "zone": { "type": "string", "x-mcp-header": "Zone" } } }
        } });
        let args = json!({ "region": "eu\nx", "limit": 5, "dry": false, "big": 9_007_199_254_740_993_i64, "rate": 1.5, "whole": 2, "null": null, "list": [1], "split": "s", "again": "z", "plain": "p", "within": { "zone": "a" } });
        let call = json!({ "method": "tools/call", "params": { "name": "t", "arguments": args } });
        let mut headers = mirrored_params(&[json!({ "name": "t", "inputSchema": schema })], &call).unwrap();
        headers.sort();
        let named = |name: &str| headers.iter().find(|(on, _)| on == name).map(|(_, value)| value.as_str());
        assert_eq!((named("mcp-param-limit"), named("mcp-param-dry"), named("mcp-param-zone")), (Some("5"), Some("false"), Some("a")));
        assert!(named("mcp-param-region").is_some());
        assert_eq!(headers.len(), 4, "{headers:?}");
        assert!(headers.iter().all(|(_, value)| value.bytes().all(|b| (0x20..=0x7e).contains(&b))), "{headers:?}");
        assert!(mirrored_params(&[], &call).unwrap().is_empty());
        let sent = stateless_message(&call, &client_info("test"), false);
        assert_eq!(mcp_post_request(AT, None, &BTreeMap::new(), None, None, McpMessage::mirroring(&sent, &headers)).unwrap().header("mcp-param-limit"), Some("5"));
        assert_eq!(mcp_post_request(AT, None, &BTreeMap::new(), None, None, McpMessage::mirroring(&call, &headers)).unwrap().header("mcp-param-limit"), None, "2026-07-28's alone");
    }

    /// A call whose marked arguments are more than its headers may carry, by
    /// how many or by their bytes as sent, is not sent; to an older server,
    /// which reads none, it is.
    #[test]
    fn a_call_past_what_its_headers_may_carry_is_refused() {
        let tool = |many: usize| {
            let properties: Map<String, Value> = (0..many).map(|n| (format!("p{n}"), json!({ "type": "string", "x-mcp-header": format!("P{n}") }))).collect();
            json!({ "name": "t", "inputSchema": { "type": "object", "properties": properties } })
        };
        let call = |given: Map<String, Value>| json!({ "method": "tools/call", "params": { "name": "t", "arguments": given } });
        let all = |many: usize| call((0..many).map(|n| (format!("p{n}"), json!("v"))).collect());
        assert_eq!(mirrored_params(&[tool(MIRRORED_MOST)], &all(MIRRORED_MOST)).unwrap().len(), MIRRORED_MOST);
        assert_eq!(mirrored_params(&[tool(MIRRORED_MOST + 1)], &all(MIRRORED_MOST + 1)), Err(MIRRORED_PAST_BOUNDS));
        assert_eq!(mirrored_params(&[tool(MIRRORED_MOST + 1)], &all(1)).unwrap().len(), 1, "what the call gives, not what its tool could take");
        let long = |text: String| call(Map::from_iter([("p0".to_owned(), json!(text))]));
        let room = MIRRORED_BYTES_MOST - "mcp-param-p0".len();
        assert_eq!(mirrored_params(&[tool(1)], &long("x".repeat(room))).unwrap().len(), 1);
        for past in ["x".repeat(room + 1), "\u{e9}".repeat(room / 2)] {
            assert_eq!(mirrored_params(&[tool(1)], &long(past.clone())), Err(MIRRORED_PAST_BOUNDS));
            assert_eq!(McpEra::Stateless2026.mirrored(&[tool(1)], &long(past.clone())), Err(MIRRORED_PAST_BOUNDS));
            assert_eq!(McpEra::Legacy.mirrored(&[tool(1)], &long(past)), Ok(Vec::new()));
        }
    }

    /// A tool that marks its headers in a way SEP-2243 does not allow is
    /// neither listed nor called where its server speaks 2026-07-28, and
    /// still counts as listed: a second one of its name is not let through.
    /// An older server's marks mean nothing.
    #[test]
    fn a_tool_that_marks_its_headers_wrong_is_left_out() {
        let marked = |mark: Value| json!({ "type": "string", "x-mcp-header": mark });
        let of = |schema: Value| json!({ "name": "t", "inputSchema": schema });
        let props = |properties: Value| of(json!({ "type": "object", "properties": properties }));
        for right in [
            json!({ "name": "t" }),
            props(json!({ "a": marked(json!("A")), "b": { "type": "integer", "x-mcp-header": "b" }, "c": { "type": "object", "properties": { "d": { "type": "boolean", "x-mcp-header": "D" } } } })),
            props(json!({ "x-mcp-header": { "type": "string" } })),
            of(json!({ "type": "object", "anyOf": [{ "required": ["a"] }], "additionalProperties": false, "$defs": { "e": { "type": "string" } } })),
            of(json!({ "type": "object", "dependencies": { "a": ["b"], "b": { "required": ["c"] } }, "additionalItems": false })),
        ] {
            assert!(marks_hold(&right), "{right}");
        }
        let wrong = [
            props(json!({ "a": marked(json!("")) })),
            props(json!({ "a": marked(json!("a: b")) })),
            props(json!({ "a": marked(json!("a\r\nb")) })),
            props(json!({ "a": marked(json!("\u{e9}")) })),
            props(json!({ "a": marked(json!(1)) })),
            props(json!({ "a": marked(json!("Same")), "b": marked(json!("SAME")) })),
            props(json!({ "a": { "type": "number", "x-mcp-header": "A" } })),
            props(json!({ "a": { "type": "array", "x-mcp-header": "A" } })),
            props(json!({ "a": { "type": ["string", "null"], "x-mcp-header": "A" } })),
            props(json!({ "a": { "x-mcp-header": "A" } })),
            props(json!({ "a": { "type": "array", "items": marked(json!("A")) } })),
            of(json!({ "type": "string", "x-mcp-header": "Root" })),
            of(json!({ "type": "object", "oneOf": [{ "properties": { "a": marked(json!("A")) } }] })),
            of(json!({ "type": "object", "$defs": { "a": marked(json!("A")) } })),
            of(json!({ "type": "object", "patternProperties": { "^a": marked(json!("A")) } })),
            of(json!({ "type": "object", "additionalProperties": marked(json!("A")) })),
            of(json!({ "type": "object", "dependencies": { "a": marked(json!("A")) } })),
            of(json!({ "type": "object", "dependencies": { "a": { "properties": { "b": marked(json!("A")) } } } })),
            props(json!({ "a": { "type": "array", "additionalItems": marked(json!("A")) } })),
        ];
        let (older, held) = (ToolPolicy::standard().speaking(McpEra::Legacy), ToolPolicy::standard().speaking(McpEra::Stateless2026));
        for wrong in wrong {
            assert!(!marks_hold(&wrong), "{wrong}");
            let tools = [wrong.clone(), json!({ "name": "other" })];
            let names = |policy: &ToolPolicy| tools_for_model(&json!({ "tools": tools }), policy).unwrap()["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
            assert_eq!((names(&older), names(&held)), (vec!["t".to_owned(), "other".to_owned()], vec!["other".to_owned()]), "{wrong}");
            assert!(authorize_tool_call("t", &tools, &older).is_ok() && authorize_tool_call("other", &tools, &held).is_ok());
            assert!(authorize_tool_call("t", &tools, &held).unwrap_err().contains("headers"), "{wrong}");
            assert!(authorize_tool_call("t", &[wrong, json!({ "name": "t" })], &held).is_err(), "listed twice");
        }
    }

    /// Two listings of a tool are the same but for their marks, wherever
    /// those are, and never where anything else of its arguments is not.
    #[test]
    fn a_tool_marked_anew_takes_the_same_arguments() {
        let tool = |property: Value| json!({ "name": "t", "description": property.to_string(), "inputSchema": { "type": "object", "properties": { "a": property } } });
        let plain = tool(json!({ "type": "string" }));
        assert!(same_but_marks(&plain, &tool(json!({ "type": "string", "x-mcp-header": "A" }))));
        assert!(!same_but_marks(&plain, &tool(json!({ "type": "integer", "x-mcp-header": "A" }))));
        let named = |schema: Value| json!({ "name": "t", "inputSchema": { "type": "object", "properties": { "x-mcp-header": schema } } });
        assert!(!same_but_marks(&named(json!({ "type": "string" })), &named(json!({ "type": "integer" }))), "a property of that name");
        for (was, is) in [(json!(true), json!(false)), (json!(false), json!({ "type": "string" })), (json!("A"), json!("B"))] {
            assert!(!same_but_marks(&named(was.clone()), &named(is.clone())), "a property of that name: {was} {is}");
        }
        let without = json!({ "name": "t", "inputSchema": { "type": "object", "properties": {} } });
        assert!(!same_but_marks(&named(json!(false)), &without) && !same_but_marks(&named(json!(true)), &without));
        let within = |property: Value| tool(json!({ "type": "object", "properties": { "b": property } }));
        assert!(same_but_marks(&within(json!({ "type": "string", "x-mcp-header": "B" })), &within(json!({ "type": "string", "x-mcp-header": "C" }))), "at any depth of `properties`");
        // The key where it marks nothing is a value like any other.
        for key in ["default", "const", "examples", "enum", "items", "$defs"] {
            let holding = |value: Value| {
                let held = json!({ "x-mcp-header": value, "properties": { "c": { "x-mcp-header": value } } });
                let mut property = json!({ "type": "object", "x-mcp-header": value });
                property[key] = if matches!(key, "examples" | "enum") { json!([held]) } else { held };
                property
            };
            assert!(same_but_marks(&tool(holding(json!("A"))), &tool(holding(json!("A")))), "{key}");
            assert!(!same_but_marks(&tool(holding(json!("A"))), &tool(holding(json!("B")))), "{key}");
        }
        let root = |mark: &str| json!({ "name": "t", "inputSchema": { "type": "object", "x-mcp-header": mark } });
        assert!(!same_but_marks(&root("A"), &root("B")), "no property's");
        assert!(!same_but_marks(&json!({ "name": "t" }), &plain));
    }

    /// What each failure the transport and [`mcp_post_answering`] give is
    /// logged as, and whether an idempotent list may be sent once more.
    #[test]
    fn a_posts_failure_is_classed_and_only_transient_ones_retried() {
        let at = "https://mcp.betterstack.com/mcp";
        let cases = [
            (format!("{at} did not answer within 120 s"), "timeout", true),
            (format!("{at} did not finish its answer in time"), "timeout", true),
            ("mcp.betterstack.com did not resolve within 30 s".to_owned(), "timeout", true),
            (format!("{at} could not be reached"), "connect", true),
            ("mcp.betterstack.com does not resolve".to_owned(), "connect", true),
            (format!("TLS to {at} failed"), "tls", true),
            (format!("TLS to {at} did not finish within 10 s"), "tls", true),
            (format!("{at} broke off its answer"), "transport", true),
            (format!("{at} answered 503"), "http_5xx", true),
            (format!("{at} answered 500"), "http_5xx", true),
            (format!("{at} answered 429"), "http_4xx", true),
            (format!("{at} answered 400"), "http_4xx", false),
            (format!("{at} answered 403"), "http_4xx", false),
            (format!("{at} answered 422"), "http_4xx", false),
            (format!("{at} answered with more than 1024 bytes"), "body", false),
            (format!("{at} answered with neither JSON nor an event stream"), "body", false),
            (format!("{at} answered with a redirect (307): pill never follows one"), "refused", false),
            ("mcp.example.com resolves to a private, loopback, link-local or shared address: pill only calls a public server".to_owned(), "refused", false),
            (format!("{at} is not an https:// address: pill calls a hosted server over HTTPS only"), "refused", false),
        ];
        for (why, kind, retryable) in cases {
            let failure = PostFailure::of(&why);
            assert_eq!((failure.kind(), failure.retryable()), (kind, retryable), "{why}");
        }
        assert_eq!(PostFailure::of("https://x.example/answered 7/mcp answered 502"), PostFailure::Status(502), "the status is the last word");
    }

    /// m1: every failure the transport writes is written by [`failure`] and
    /// read back by the same words, so a reworded phrase changes both or
    /// neither: each is classed (and retried) as the failure it is.
    #[test]
    fn a_failure_written_is_read_back_as_itself() {
        let (at, host, within) = ("https://mcp.betterstack.com/mcp", "mcp.betterstack.com", Duration::from_secs(30));
        let written = [
            (failure::answered(at, 503), PostFailure::Status(503)),
            (failure::answered(at, 429), PostFailure::Status(429)),
            (failure::answered(at, 400), PostFailure::Status(400)),
            (failure::tls_failed(at), PostFailure::Tls),
            (failure::tls_too_slow(at, within), PostFailure::Tls),
            (failure::not_answered_within(at, within), PostFailure::Timeout),
            (failure::unfinished(at), PostFailure::Timeout),
            (failure::not_resolved_within(host, within), PostFailure::Timeout),
            (failure::unreached(at), PostFailure::Connect),
            (failure::unresolved(host), PostFailure::Connect),
            (failure::too_long(at, 1024), PostFailure::Body),
            (failure::too_dense(at), PostFailure::Body),
            (failure::list_too_long(at), PostFailure::Body),
            (failure::not_json(at), PostFailure::Body),
            (failure::broke_off(at), PostFailure::Transport),
        ];
        for (why, class) in written {
            assert_eq!(PostFailure::of(&why), class, "{why}");
        }
    }

    /// A member's own server (custom host, Splunk's): the address on its
    /// management port `:8089` is resolved once and held to public answers
    /// as any is, so a name that resolves inside (DNS rebinding) is refused
    /// before anything connects; and its sign-in's resource keeps the port,
    /// so a key kept for `:443` is never sent to `:8089` nor the reverse.
    #[tokio::test]
    async fn a_custom_hosts_port_is_kept_and_its_name_held_to_public_answers() {
        for answers in [vec!["127.0.0.1:8089"], vec!["10.20.30.40:8089"], vec!["169.254.169.254:8089"], vec!["93.184.216.34:8089", "192.168.1.5:8089"]] {
            let resolver = stub(&answers);
            let transport = HyperTransport::with_resolver(tls(), resolver.clone());
            let why = transport.send(HttpRequest::get("https://splunk.rebind.example:8089/services/mcp")).await.unwrap_err();
            assert!(why.contains("private"), "{answers:?}: {why}");
            assert_eq!(resolver.1.load(std::sync::atomic::Ordering::SeqCst), 1, "resolved once");
        }
        assert_eq!(canonical_resource("https://acme.splunkcloud.com:8089/services/mcp").unwrap(), "https://acme.splunkcloud.com:8089/services/mcp");
        assert_eq!(canonical_resource("https://acme.splunkcloud.com:443/en-US/splunkd/__raw/services/mcp").unwrap(), "https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp", ":443 dropped");
        assert_eq!(canonical_resource("https://ACME.splunkcloud.com/en-US/splunkd/__raw/services/mcp").unwrap(), "https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp");
        assert!(!same_origin("https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp", "https://acme.splunkcloud.com:8089/services/mcp"), "another port, another origin");
        assert!(same_origin("https://acme.splunkcloud.com:443/a", "https://acme.splunkcloud.com/b"));
        // A redirect from the member's server is never followed.
        let moved = HttpResponse { status: 307, headers: vec![("location".into(), "https://169.254.169.254/latest".into())], body: Vec::new() };
        assert!(no_redirect(&moved, "https://acme.splunkcloud.com:8089/services/mcp").unwrap_err().contains("never follows"));
    }

    /// The transport itself speaks HTTPS only: plain http is refused before
    /// anything resolves.
    #[tokio::test]
    async fn the_transport_refuses_anything_but_https() {
        let resolver = stub(&["93.184.216.34:443"]);
        let transport = HyperTransport::with_resolver(tls(), resolver.clone());
        for url in ["http://mcp.example.com/mcp", "ftp://mcp.example.com/", "https://user@mcp.example.com/"] {
            assert!(transport.send(HttpRequest::get(url)).await.is_err(), "{url}");
        }
        assert_eq!(resolver.1.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(HyperTransport::public(&[]).is_ok());
    }

    /// One exchange over a connection already made, against a plain local
    /// server: a redirect comes back as itself (never followed), and an
    /// answer past the cap is refused.
    #[tokio::test]
    async fn an_exchange_follows_no_redirect_and_caps_answers() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = listener.local_addr().unwrap();
        let served = tokio::spawn(async move {
            let mut heads = Vec::new();
            for reply in [
                "HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:1/elsewhere\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_owned(),
                format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", RESPONSE_MOST + 10, "x".repeat(RESPONSE_MOST + 10)),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                heads.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                // The client stops reading past its cap: a broken pipe here is expected.
                let _ = socket.write_all(reply.as_bytes()).await;
            }
            heads
        });
        let tcp = tokio::net::TcpStream::connect(local).await.unwrap();
        let moved = exchange(tcp, HttpRequest::get("https://mcp.example.com/meta?x=1"), "mcp.example.com", "/meta?x=1", RESPONSE_MOST, "x").await.unwrap();
        assert_eq!(moved.status, 302);
        assert!(no_redirect(&moved, "x").is_err());
        let tcp = tokio::net::TcpStream::connect(local).await.unwrap();
        let big = exchange(tcp, HttpRequest::get("https://mcp.example.com/big"), "mcp.example.com", "/big", RESPONSE_MOST, "x").await;
        let why = big.unwrap_err();
        assert_eq!(why, failure::too_long("x", RESPONSE_MOST));
        assert!(why.contains(failure::TOO_LONG) && !why.contains(failure::BROKE_OFF), "{why}");
        assert_eq!(PostFailure::of(&why), PostFailure::Body);
        assert!(!PostFailure::of(&why).retryable(), "as long if asked again");
        let heads = served.await.unwrap();
        assert!(heads[0].starts_with("GET /meta?x=1 HTTP/1.1\r\n"), "{}", heads[0]);
        assert!(heads[0].to_ascii_lowercase().contains("host: mcp.example.com\r\n"), "{}", heads[0]);
    }

    /// One exchange, answers held to `most`, with a local server that says
    /// `reply` and closes.
    async fn exchanged(reply: String, most: usize) -> Result<HttpResponse, String> {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = listener.local_addr().unwrap();
        let served = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            // The request read whole first: closing with any of it unread
            // would reset the connection under the answer.
            read_http(&mut socket).await;
            // The client stops reading past its cap: a broken pipe here is expected.
            let _ = socket.write_all(reply.as_bytes()).await;
            let _ = socket.shutdown().await;
        });
        let tcp = tokio::net::TcpStream::connect(local).await.unwrap();
        let answer = exchange(tcp, HttpRequest::get("https://mcp.example.com/mcp"), "mcp.example.com", "/mcp", most, "x").await;
        served.await.unwrap();
        answer
    }

    /// An answer past [`RESPONSE_MOST`] is read whole where its caller allows
    /// a proxied frame's size, and where not is refused as too long, never
    /// as a connection that broke off: whether its length is said first or
    /// it comes in chunks.
    #[tokio::test]
    async fn an_exchange_reads_as_much_as_its_caller_allows() {
        let long = "x".repeat(300 * 1024);
        assert!(long.len() > RESPONSE_MOST && long.len() < pill_proto::MCP_PROXY_REPLY_MOST);
        for reply in [
            format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{long}", long.len()),
            format!("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n{:x}\r\n{long}\r\n0\r\n\r\n", long.len()),
        ] {
            let read = exchanged(reply.clone(), pill_proto::MCP_PROXY_REPLY_MOST).await.unwrap();
            assert_eq!((read.status, read.body.len()), (200, long.len()));
            let why = exchanged(reply, RESPONSE_MOST).await.unwrap_err();
            assert_eq!(why, failure::too_long("x", RESPONSE_MOST));
            assert_eq!(PostFailure::of(&why), PostFailure::Body);
            assert!(!PostFailure::of(&why).retryable());
        }
    }

    /// A session's end is said, and a server that answers it without end is
    /// let go, its connection closed.
    #[tokio::test]
    async fn a_sessions_end_is_read_no_further_than_it_needs() {
        #[derive(Default)]
        struct Endless(Mutex<Option<tokio::task::JoinHandle<usize>>>);
        impl Transport for Endless {
            async fn send(&self, _request: HttpRequest) -> Result<HttpResponse, String> {
                unreachable!("read as it comes")
            }
            async fn open(&self, request: HttpRequest) -> Result<(HttpResponse, BodyChunks), String> {
                assert_eq!(request.method, "DELETE");
                let (tx, rx) = tokio::sync::mpsc::channel(1);
                *self.0.lock().unwrap() = Some(tokio::spawn(async move {
                    let mut sent = 0;
                    while tx.send(Ok(vec![b'x'; 1024])).await.is_ok() {
                        sent += 1024;
                    }
                    sent
                }));
                Ok((HttpResponse { status: 200, ..HttpResponse::default() }, rx))
            }
        }
        let server = Endless::default();
        tokio::time::timeout(Duration::from_secs(5), mcp_delete(&server, "https://mcp.example.com/mcp", None, &BTreeMap::new(), "srv-1")).await.expect("let go");
        let sending = server.0.lock().unwrap().take().unwrap();
        let sent = tokio::time::timeout(Duration::from_secs(5), sending).await.expect("its connection closed").unwrap();
        assert!((DELETED_MOST..=DELETED_MOST + 2048).contains(&sent), "{sent}");
    }

    /// A refusal is held to little memory as it is read for its code: one of
    /// nothing but words is read at any length it may have, and one of tiny
    /// objects, which would take a hundred times its own, is said by its
    /// status alone.
    #[test]
    fn a_refusal_of_tiny_objects_is_said_by_its_status_alone() {
        const AT: &str = "https://mcp.example.com/mcp";
        let refusal = |data: &str| format!(r#"{{"jsonrpc":"2.0","id":1,"error":{{"code":-32022,"message":"no","data":{{"supported":["2026-07-28"],"more":{data}}}}}}}"#);
        let wordy = refusal(&format!("\"{}\"", "x".repeat(RESPONSE_MOST - 200)));
        let dense = refusal(&format!("[{}]", vec![r#"{"":0}"#; 37_000].join(",")));
        for (body, why) in [(wordy, failure::refused(AT, 400, -32022, Some(VersionsNamed::Stateless))), (dense, failure::answered(AT, 400))] {
            assert!((RESPONSE_MOST - 8 * 1024..=RESPONSE_MOST).contains(&body.len()), "{} bytes", body.len());
            let mock = Mock::default().on("POST", AT, 400, &[("content-type", "application/json")], &body);
            let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
            assert_eq!(block(mcp_post(&mock, AT, None, &BTreeMap::new(), None, None, &ping, pill_proto::MCP_PROXY_REPLY_MOST)).unwrap_err(), why);
        }
    }

    /// A refusal is read for its code no further than any short answer: one
    /// longer is said by its status alone.
    #[test]
    fn a_long_refusal_is_said_by_its_status_alone() {
        const AT: &str = "https://mcp.example.com/mcp";
        let said = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"no"}}"#;
        for (bytes, why) in [(RESPONSE_MOST, failure::refused(AT, 400, -32602, None)), (RESPONSE_MOST + 1, failure::answered(AT, 400))] {
            let body = format!("{said}{}", " ".repeat(bytes - said.len()));
            let mock = Mock::default().on("POST", AT, 400, &[("content-type", "application/json")], &body);
            let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
            assert_eq!(block(mcp_post(&mock, AT, None, &BTreeMap::new(), None, None, &ping, pill_proto::MCP_PROXY_REPLY_MOST)).unwrap_err(), why, "{bytes}");
        }
    }

    /// A connection that goes away mid-answer is said to have broken off,
    /// never to be too long: a list that met it is asked for once more.
    #[tokio::test]
    async fn an_exchange_broken_off_is_never_called_too_long() {
        let why = exchanged("HTTP/1.1 200 OK\r\ncontent-length: 1024\r\n\r\n{\"jsonrpc\":".to_owned(), RESPONSE_MOST).await.unwrap_err();
        assert_eq!(why, failure::broke_off("x"));
        assert!(!why.contains(failure::TOO_LONG) && !why.contains("longer than"), "{why}");
        assert_eq!(PostFailure::of(&why), PostFailure::Transport);
        assert!(PostFailure::of(&why).retryable());
    }

    #[test]
    fn a_response_never_shows_its_body_or_secrets_in_debug() {
        let response = HttpResponse {
            status: 200,
            headers: vec![("Set-Cookie".into(), "sid=hunter2".into()), ("authorization".into(), "Bearer hunter2".into()), ("content-type".into(), "application/json".into())],
            body: br#"{"access_token":"hunter2"}"#.to_vec(),
        };
        let shown = format!("{response:?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("application/json") && shown.contains("body_len: 26"), "{shown}");
    }

    #[test]
    fn openai_visibility_private_hides_and_refuses_a_tool() {
        let standard = ToolPolicy::standard();
        let tools = vec![
            tool("widget_only", json!({ "readOnlyHint": true }), json!({ "openai/visibility": "private", "openai/outputTemplate": "ui://w" })),
            tool("public_one", json!({ "readOnlyHint": true }), json!({ "openai/visibility": "public" })),
            tool("odd_case", json!({ "readOnlyHint": true }), json!({ "openai/visibility": "Public" })),
            tool("empty", json!({ "readOnlyHint": true }), json!({ "openai/visibility": "" })),
            tool("not_a_string", json!({ "readOnlyHint": true }), json!({ "openai/visibility": ["public"] })),
            tool("null_is_absent", json!({ "readOnlyHint": true }), json!({ "openai/visibility": null })),
            tool("disagree", json!({ "readOnlyHint": true }), json!({ "openai/visibility": "private", "ui": { "visibility": ["model"] } })),
            tool("disagree_other_way", json!({ "readOnlyHint": true }), json!({ "openai/visibility": "public", "ui": { "visibility": ["app"] } })),
            tool("both_agree", json!({ "readOnlyHint": true }), json!({ "openai/visibility": "public", "ui": { "visibility": ["model", "app"] } })),
        ];
        assert_eq!(names(&tools_for_model(&json!({ "tools": tools }), &standard).unwrap()), vec!["public_one", "null_is_absent", "both_agree"]);
        for hidden in ["widget_only", "odd_case", "empty", "not_a_string", "disagree", "disagree_other_way"] {
            assert!(authorize_tool_call(hidden, &tools, &standard).unwrap_err().contains("app control"), "{hidden}");
        }
        for shown in ["public_one", "null_is_absent", "both_agree"] {
            assert!(authorize_tool_call(shown, &tools, &standard).is_ok(), "{shown}");
        }
    }

    #[test]
    fn read_only_scopes_are_verified_only_from_what_the_token_was_asked_for() {
        let v = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let read_only = v(&["simulators.read", "apps.read", "offline_access"]);
        let standard = v(&["simulators.read", "simulators.write", "apps.read", "apps.write", "offline_access"]);
        let policy = |signed_in_with: &[String], granted: Option<&str>| ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, signed_in_with, &granted.map_or(GrantedScope::Unsaid, |granted| GrantedScope::Said(granted.into())), &read_only);
        // A token signed in at Standard, whose answer left `scope` out, is
        // not a Read-only sign-in when a Read-only grant reads it.
        assert!(!policy(&standard, None).read_only_scopes_verified());
        // Asked for the read scopes alone, answer silent: verified.
        assert!(policy(&read_only, None).read_only_scopes_verified());
        assert!(policy(&read_only, Some("simulators.read apps.read")).read_only_scopes_verified());
        // Granted more than it asked for: not.
        assert!(!policy(&read_only, Some("simulators.read simulators.write")).read_only_scopes_verified());
        // Asked for nothing, or the manifest names no read scopes: not.
        assert!(!policy(&[], None).read_only_scopes_verified());
        assert!(!ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &read_only, &GrantedScope::Unsaid, &[]).read_only_scopes_verified());
        // Unverified, a scope-held Read-only grant lists nothing.
        let tools = vec![tool("list_simulators", json!({ "readOnlyHint": true }), Value::Null), tool("start_simulator", Value::Null, Value::Null)];
        assert!(names(&tools_for_model(&json!({ "tools": tools }), &policy(&standard, None)).unwrap()).is_empty());
        assert_eq!(names(&tools_for_model(&json!({ "tools": tools }), &policy(&read_only, None)).unwrap()), vec!["list_simulators", "start_simulator"]);
        let standard_policy = ToolPolicy::standard();
        assert_eq!((standard_policy.tier(), standard_policy.enforcement(), standard_policy.read_only_scopes_verified()), (CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations, false));
    }

    #[test]
    fn a_server_listing_no_token_methods_takes_none_or_basic_never_post() {
        use TokenEndpointAuthMethod as M;
        assert_eq!(negotiate_token_auth(None, false, None, true), Ok(M::None), "a public PKCE client");
        assert_eq!(negotiate_token_auth(None, true, None, true), Ok(M::ClientSecretBasic), "RFC 8414's default");
        assert_eq!(negotiate_token_auth(Some(M::ClientSecretBasic), true, None, true), Ok(M::ClientSecretBasic));
        assert!(negotiate_token_auth(Some(M::ClientSecretPost), true, None, true).unwrap_err().contains("client_secret_post"), "never advertised");
    }

    #[test]
    fn an_endpoint_with_a_fragment_is_refused() {
        let base = json!({
            "issuer": "https://api.run.cloud/api/auth",
            "authorization_endpoint": "https://api.run.cloud/api/auth/oauth2/authorize",
            "token_endpoint": "https://api.run.cloud/api/auth/oauth2/token",
            "registration_endpoint": "https://api.run.cloud/api/auth/oauth2/register",
            "revocation_endpoint": "https://api.run.cloud/api/auth/oauth2/revoke",
            "code_challenge_methods_supported": ["S256"]
        });
        let read = |doc: &Value| read_authorization_server(doc.to_string().as_bytes(), "https://api.run.cloud/.well-known/oauth-authorization-server/api/auth", "https://api.run.cloud/api/auth");
        assert!(read(&base).is_ok());
        for key in ["authorization_endpoint", "token_endpoint", "registration_endpoint", "revocation_endpoint"] {
            let mut doc = base.clone();
            doc[key] = json!(format!("{}#frag", base[key].as_str().unwrap()));
            assert!(read(&doc).unwrap_err().contains("fragment"), "{key}");
        }
    }

    #[test]
    fn a_registered_client_id_is_used_as_given_or_not_at_all() {
        let endpoint = "https://mcp.zoho.com/baas/mcp/v1/oauth/abc/zservices/register";
        let server = block(discover(&zoho(), ZOHO, anywhere())).unwrap().server;
        for padded in [r#"{"client_id":" dyn-1"}"#, r#"{"client_id":"dyn-1 "}"#, r#"{"client_id":"dyn-1\n"}"#, r#"{"client_id":""}"#] {
            let mock = zoho().on("POST", endpoint, 201, &[], padded);
            assert!(block(register_client(&mock, &server, "http://127.0.0.1:1/", &[])).unwrap_err().to_string().contains("client id"), "{padded}");
        }
        let mock = zoho().on("POST", endpoint, 201, &[], r#"{"client_id":"dyn-1"}"#);
        assert_eq!(block(register_client(&mock, &server, "http://127.0.0.1:1/", &[])).unwrap().client_id, "dyn-1");
    }

    #[test]
    fn resource_metadata_counts_only_in_a_bearer_challenge() {
        // Another scheme's resource_metadata is not the server's word.
        let other = parse_www_authenticate(r#"DPoP resource_metadata="https://evil.example.com/meta", algs="ES256""#);
        assert_eq!(other, None);
        let mixed = parse_www_authenticate(r#"Basic resource_metadata="https://evil.example.com/meta", Bearer scope="a""#).unwrap();
        assert_eq!((mixed.resource_metadata, mixed.scope.as_deref()), (None, Some("a")));
        // So discovery reads the server's own well-known address instead.
        let mock = Mock::default()
            .on("POST", "https://mcp.run.cloud/mcp", 401, &[("www-authenticate", r#"DPoP resource_metadata="https://evil.example.com/meta""#)], "")
            .json("https://mcp.run.cloud/.well-known/oauth-protected-resource/mcp", json!({ "resource": "https://mcp.run.cloud/mcp", "authorization_servers": ["https://api.run.cloud/api/auth"] }))
            .json(
                "https://api.run.cloud/.well-known/oauth-authorization-server/api/auth",
                json!({ "issuer": "https://api.run.cloud/api/auth", "authorization_endpoint": "https://api.run.cloud/a", "token_endpoint": "https://api.run.cloud/t", "code_challenge_methods_supported": ["S256"] }),
            );
        let found = block(discover(&mock, "https://mcp.run.cloud/mcp", anywhere())).unwrap();
        assert_eq!(found.challenge, None);
        assert!(!mock.urls().iter().any(|url| url.contains("evil")));
    }

    #[test]
    fn a_refreshed_token_for_another_audience_is_refused() {
        let resource = "https://mcp.run.cloud/mcp";
        let endpoint = "https://api.run.cloud/api/auth/oauth2/token";
        let client = TokenClient { token_endpoint: endpoint.into(), client_id: "c".into(), client_secret: None, method: TokenEndpointAuthMethod::None, issuer: RUN_CLOUD_ISSUER.into(), token_audiences: vec![], allow_issuer_subdomain_audiences: false, allow_named_audiences: false, allow_resource_origin_audiences: false, allow_uuid_audiences: false, sibling_audiences: Vec::new() };
        let elsewhere = json!({ "access_token": jwt(json!({ "aud": "https://other.example.com/mcp" })), "refresh_token": "r2", "token_type": "Bearer" }).to_string();
        let mock = Mock::default().on("POST", endpoint, 200, &[], &elsewhere);
        let refused = block(refresh_tokens(&mock, &client, "r1", resource, &[])).unwrap_err();
        let (why, shown) = (&refused.why, format!("{refused:?}"));
        assert!(why.contains("audience") && !why.contains("r1") && !why.contains("r2"), "{why}");
        // The refresh token rotated to comes back all the same (the one sent
        // is spent), never the access token, and never in its `Debug`.
        assert_eq!(refused.refresh_token.as_deref(), Some("r2"));
        assert!(!shown.contains("r2") && !shown.contains(&jwt(json!({ "aud": "https://other.example.com/mcp" }))), "{shown}");
        let down = Mock::default().on("POST", endpoint, 503, &[], "");
        assert_eq!(block(refresh_tokens(&down, &client, "r1", resource, &[])).unwrap_err(), TokenRefused { why: format!("{endpoint} answered 503"), refresh_token: None, retry_after: None });
        // How long it says to wait is read from a `429` or `503` alone, in seconds.
        for (status, says, wait) in [(429, "42", Some(42)), (503, " 7 ", Some(7)), (429, "soon", None), (500, "42", None)] {
            let busy = Mock::default().on("POST", endpoint, status, &[("Retry-After", says)], "");
            assert_eq!(block(refresh_tokens(&busy, &client, "r1", resource, &[])).unwrap_err().retry_after, wait.map(Duration::from_secs), "{status}: {says}");
        }
        let here = json!({ "access_token": jwt(json!({ "aud": resource })), "token_type": "Bearer" }).to_string();
        let mock = Mock::default().on("POST", endpoint, 200, &[], &here);
        assert!(block(refresh_tokens(&mock, &client, "r1", resource, &[])).is_ok());
    }

    // ------------------------------------------------- Xero (Option A)

    const XERO_MCP: &str = "https://api.xero.com/mcp/v1";
    const XERO_ISSUER: &str = "https://identity.xero.com";
    const XERO_TOKEN: &str = "https://identity.xero.com/connect/token";
    const XERO_AUDIENCE: &str = "https://identity.xero.com/resources";

    /// Xero's authorization server as probed: PKCE `S256`, and only the two
    /// secret methods listed, though its PKCE apps send no secret.
    fn xero_server() -> AuthorizationServer {
        let doc = json!({
            "issuer": XERO_ISSUER,
            "authorization_endpoint": "https://login.xero.com/identity/connect/authorize",
            "token_endpoint": XERO_TOKEN,
            "revocation_endpoint": "https://identity.xero.com/connect/revocation",
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post"]
        });
        read_authorization_server(doc.to_string().as_bytes(), "https://identity.xero.com/.well-known/oauth-authorization-server", XERO_ISSUER).unwrap()
    }

    fn xero_read_only() -> Vec<String> {
        [
            "offline_access",
            "accounting.invoices.read",
            "accounting.contacts.read",
            "accounting.banktransactions.read",
            "accounting.payments.read",
            "accounting.manualjournals.read",
            "accounting.settings.read",
            "accounting.reports.profitandloss.read",
            "accounting.reports.balancesheet.read",
            "accounting.reports.trialbalance.read",
            "accounting.reports.aged.read",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
    }

    fn xero_client() -> TokenClient {
        TokenClient { token_endpoint: XERO_TOKEN.into(), client_id: "91E5715B1199038080D6D0296EBC1648".into(), client_secret: None, method: TokenEndpointAuthMethod::None, issuer: XERO_ISSUER.into(), token_audiences: vec![XERO_AUDIENCE.into()], allow_issuer_subdomain_audiences: false, allow_named_audiences: false, allow_resource_origin_audiences: false, allow_uuid_audiences: false, sibling_audiences: Vec::new() }
    }

    #[test]
    fn a_declared_public_pkce_client_is_taken_where_the_server_lists_only_secret_methods() {
        use TokenEndpointAuthMethod as M;
        let server = xero_server();
        let listed = server.token_endpoint_auth_methods_supported.clone().unwrap();
        assert_eq!(listed, vec!["client_secret_basic", "client_secret_post"]);
        assert!(server.offers_s256());
        // Declared `none`: taken, with S256.
        assert_eq!(negotiate_token_auth(Some(M::None), false, Some(listed.as_slice()), true), Ok(M::None));
        assert_eq!(negotiate_token_auth(Some(M::None), false, None, true), Ok(M::None));
        // Never without PKCE S256, declared or agreed.
        assert!(negotiate_token_auth(Some(M::None), false, Some(listed.as_slice()), false).unwrap_err().contains("S256"));
        assert!(negotiate_token_auth(Some(M::None), false, Some(&["none".to_owned()][..]), false).unwrap_err().contains("S256"));
        assert!(negotiate_token_auth(None, false, None, false).unwrap_err().contains("S256"));
        // Undeclared, the server's list is held to as before.
        assert!(negotiate_token_auth(None, false, Some(listed.as_slice()), true).unwrap_err().contains("no public clients"));

        // The member's own PKCE app: no secret in the plan, even one held.
        let byo = RemoteMcpOauthClient { registration: RemoteMcpClientRegistration::ByoClient, client_id: Some("xero-app".into()), token_endpoint_auth_method: Some(M::None), ..client() };
        assert_eq!(plan_client(&byo, &server).unwrap(), ClientPlan::Byo { client_id: "xero-app".into(), client_secret: None, method: M::None });
        let holding = RemoteMcpOauthClient { client_secret: Some("s3cr3t".into()), ..byo.clone() };
        assert_eq!(plan_client(&holding, &server).unwrap(), ClientPlan::Byo { client_id: "xero-app".into(), client_secret: None, method: M::None });
        // A server without S256 never gets a public client.
        let plain = AuthorizationServer { code_challenge_methods_supported: vec!["plain".into()], ..server.clone() };
        assert!(plan_client(&byo, &plain).unwrap_err().contains("S256"));
        // Undeclared, it is refused as before; so is a CIMD client, whose
        // `none` the manifest does not declare past the server's list.
        let undeclared = RemoteMcpOauthClient { token_endpoint_auth_method: None, ..byo.clone() };
        assert!(plan_client(&undeclared, &server).is_err());
        let cimd = RemoteMcpOauthClient { registration: RemoteMcpClientRegistration::Cimd, cimd_url: Some("https://pill.dev/oauth/client.json".into()), ..client() };
        assert!(plan_client(&cimd, &AuthorizationServer { client_id_metadata_document_supported: true, ..server.clone() }).is_err());

        // At the token endpoint: the client id and the verifier, and no
        // secret anywhere, even from a client that holds one.
        let answer = json!({ "access_token": jwt(json!({ "aud": XERO_AUDIENCE, "scope": ["offline_access", "accounting.invoices.read"] })), "refresh_token": "r1", "token_type": "Bearer", "expires_in": 1800 }).to_string();
        let mock = Mock::default().on("POST", XERO_TOKEN, 200, &[], &answer);
        for client in [xero_client(), TokenClient { client_secret: Some("s3cr3t".into()), ..xero_client() }] {
            block(exchange_code(&mock, &client, "the-code", "the-verifier", "http://localhost:51122/", XERO_MCP)).unwrap();
        }
        for sent in mock.seen() {
            let body = String::from_utf8(sent.body.clone()).unwrap();
            assert!(body.contains("client_id=91E5715B1199038080D6D0296EBC1648") && body.contains("code_verifier=the-verifier"), "{body}");
            assert!(!body.contains("client_secret") && !body.contains("s3cr3t"), "{body}");
            assert!(sent.header("authorization").is_none());
        }
    }

    #[test]
    fn a_token_audience_counts_only_written_out_on_the_issuers_own_origin() {
        let audiences = vec![XERO_AUDIENCE.to_owned()];
        let token = |aud: Value| jwt(json!({ "aud": aud }));
        // Xero's own audience, on its issuer's origin: taken.
        assert!(verify_token_audience(&token(json!(XERO_AUDIENCE)), XERO_MCP, XERO_ISSUER, &audiences, false, false, false, false).is_ok());
        assert!(verify_token_audience(&token(json!(["https://IDENTITY.xero.com:443/resources"])), XERO_MCP, XERO_ISSUER, &audiences, false, false, false, false).is_ok());
        assert!(verify_token_audience(&token(json!(XERO_MCP)), XERO_MCP, XERO_ISSUER, &audiences, false, false, false, false).is_ok(), "the server's own, as before");
        // Not configured: refused, as before.
        assert!(verify_token_audience(&token(json!(XERO_AUDIENCE)), XERO_MCP, XERO_ISSUER, &[], false, false, false, false).unwrap_err().contains("audience"));
        // Unlisted on the issuer's host.
        assert!(verify_token_audience(&token(json!("https://identity.xero.com/other")), XERO_MCP, XERO_ISSUER, &audiences, false, false, false, false).is_err());
        assert!(verify_token_audience(&token(json!("https://identity.xero.com/")), XERO_MCP, XERO_ISSUER, &audiences, false, false, false, false).is_err());
        // Configured, but off the issuer's origin: another host (even the
        // MCP server's own or one in permissions.network), scheme or port.
        for off in ["https://evil.example.com/resources", "https://api.xero.com/resources", "https://login.xero.com/resources", "https://identity.xero.com:8443/resources", "http://identity.xero.com/resources"] {
            let configured = vec![off.to_owned()];
            assert!(verify_token_audience(&token(json!(off)), XERO_MCP, XERO_ISSUER, &configured, false, false, false, false).is_err(), "{off}");
            assert!(issuer_audiences(XERO_ISSUER, &configured, false).is_empty(), "{off}");
        }
        // A pattern is never one: neither matched nor taken as written.
        for pattern in ["https://*.xero.com/resources", "https://identity.xero.com/*", "*"] {
            let configured = vec![pattern.to_owned()];
            assert!(issuer_audiences(XERO_ISSUER, &configured, false).is_empty(), "{pattern}");
            assert!(verify_token_audience(&token(json!(XERO_AUDIENCE)), XERO_MCP, XERO_ISSUER, &configured, false, false, false, false).is_err(), "{pattern}");
            assert!(verify_token_audience(&token(json!(pattern)), XERO_MCP, XERO_ISSUER, &configured, false, false, false, false).is_err(), "{pattern}");
        }
        // A user, query or fragment, or an issuer that is not one: none.
        for bad in ["https://u@identity.xero.com/resources", "https://identity.xero.com/resources?x=1", "https://identity.xero.com/resources#f", "", " "] {
            assert!(issuer_audiences(XERO_ISSUER, &[bad.to_owned()], false).is_empty(), "{bad:?}");
        }
        assert!(issuer_audiences("http://identity.xero.com", &audiences, false).is_empty());
        assert_eq!(issuer_audiences(XERO_ISSUER, &audiences, false), vec![XERO_AUDIENCE.to_owned()]);
        // A token for another audience is refused at the exchange too.
        let elsewhere = json!({ "access_token": token(json!("https://evil.example.com/resources")), "token_type": "Bearer" }).to_string();
        let mock = Mock::default().on("POST", XERO_TOKEN, 200, &[], &elsewhere);
        let evil = TokenClient { token_audiences: vec!["https://evil.example.com/resources".into()], ..xero_client() };
        assert!(block(exchange_code(&mock, &evil, "c", "v", "http://localhost:51122/", XERO_MCP)).unwrap_err().contains("audience"));
    }

    const ZOOM_ISSUER: &str = "https://zoom.us";
    const ZOOM_AUDIENCE: &str = "https://oauth.zoom.us";

    /// A built-in's audience on a subdomain of its issuer's host counts
    /// (Zoom's tokens name `https://oauth.zoom.us`, its issuer is
    /// `https://zoom.us`), written out whole and matched exactly; never
    /// without the leave a built-in alone has.
    #[test]
    fn a_built_ins_token_audience_may_be_on_a_subdomain_of_its_issuer() {
        let audiences = vec![ZOOM_AUDIENCE.to_owned()];
        let token = |aud: Value| jwt(json!({ "aud": aud, "iss": "zm:cid:abc" }));
        let verify = |aud: Value, configured: &[String], allowed: bool| verify_token_audience(&token(aud), ZOOM, ZOOM_ISSUER, configured, allowed, false, false, false);
        assert!(verify(json!(ZOOM_AUDIENCE), &audiences, true).is_ok());
        assert!(verify(json!("https://OAUTH.zoom.us:443/"), &audiences, true).is_ok(), "compared as an address");
        assert!(verify(json!(ZOOM), &audiences, true).is_ok(), "the server's own, as before");
        assert_eq!(issuer_audiences(ZOOM_ISSUER, &audiences, true), vec!["https://oauth.zoom.us/".to_owned()]);
        assert_eq!(issuer_audiences("https://zoom.us:8443", &["https://oauth.zoom.us:8443".to_owned()], true).len(), 1, "the same port, whichever it is");
        // A plugin of the owner's: refused, as before.
        assert!(verify(json!(ZOOM_AUDIENCE), &audiences, false).unwrap_err().contains("audience"));
        assert!(issuer_audiences(ZOOM_ISSUER, &audiences, false).is_empty());
        // Not written in the manifest: refused, on whichever subdomain.
        assert!(verify(json!(ZOOM_AUDIENCE), &[], true).is_err());
        for other in ["https://api.zoom.us", "https://oauth.zoom.us/other", "https://a.oauth.zoom.us", "https://oauth.zoom.us:8443", "http://oauth.zoom.us", "oauth.zoom.us"] {
            assert!(verify(json!(other), &audiences, true).is_err(), "{other}");
        }
    }

    /// What is no subdomain of the issuer's host is dropped even for a
    /// built-in: its parent, a sibling, a look-alike, another port or
    /// scheme, a pattern, an IP address.
    #[test]
    fn only_a_true_subdomain_of_the_issuer_ever_counts() {
        for (issuer, audience) in [
            (XERO_ISSUER, "https://api.xero.com/resources"),
            (XERO_ISSUER, "https://xero.com/resources"),
            (ZOOM_ISSUER, "https://notzoom.us"),
            (ZOOM_ISSUER, "https://oauth-zoom.us"),
            (ZOOM_ISSUER, "https://zoom.us.evil.example.com"),
            (ZOOM_ISSUER, "https://oauth.zoom.us.evil.example.com"),
            (ZOOM_ISSUER, "https://oauth.zoom.com"),
            (ZOOM_ISSUER, "https://oauth.zoom.us:8443"),
            ("https://zoom.us:8443", ZOOM_AUDIENCE),
            (ZOOM_ISSUER, "http://oauth.zoom.us"),
            (ZOOM_ISSUER, "https://*.zoom.us"),
            (ZOOM_ISSUER, "https://.zoom.us"),
            (ZOOM_ISSUER, "https://a..zoom.us"),
            (ZOOM_ISSUER, "https://-a.zoom.us"),
            (ZOOM_ISSUER, "https://oauth.zoom.us."),
            (ZOOM_ISSUER, "https://u@oauth.zoom.us"),
            (ZOOM_ISSUER, "https://oauth.zoom.us?x=1"),
            (ZOOM_ISSUER, "https://oauth.zoom.us#f"),
            ("http://zoom.us", ZOOM_AUDIENCE),
            ("https://us", ZOOM_AUDIENCE),
            ("https://8.8.8", "https://8.8.8.8"),
            ("https://8.8", "https://8.8.8.8"),
            ("https://[2606:4700::1111]", "https://a.[2606:4700::1111]"),
        ] {
            assert!(issuer_audiences(issuer, &[audience.to_owned()], true).is_empty(), "{audience} under {issuer}");
        }
        for (audience, issuer) in [("https://8.8.8.8", "https://8.8.8"), ("https://a.8.8.8.8", "https://8.8.8.8"), ("https://zoom.us", "https://zoom.us"), ("https://a.us", "https://us")] {
            assert!(!on_issuer_subdomain(audience, issuer), "{audience} under {issuer}");
        }
        // Its own origin still counts with the leave or without it.
        let xero = [XERO_AUDIENCE.to_owned()];
        assert_eq!(issuer_audiences(XERO_ISSUER, &xero, true), issuer_audiences(XERO_ISSUER, &xero, false));
    }

    /// Zoom's sign-in at its token endpoint: the member's public client
    /// sends its id and no secret, its `aud` is taken at the exchange and at
    /// a refresh from the sign-in as kept, and a sign-in kept without the
    /// leave (an owner's plugin's, or one from before it was there) is not.
    #[test]
    fn zooms_audience_is_taken_at_the_exchange_and_at_every_refresh() {
        const ZOOM_TOKEN: &str = "https://zoom.us/oauth/token";
        let access = jwt(json!({ "aud": ZOOM_AUDIENCE, "iss": "zm:cid:abc" }));
        let answer = json!({ "access_token": access, "refresh_token": "r2", "token_type": "bearer", "expires_in": 3600, "scope": "meeting:read:search" }).to_string();
        let mock = Mock::default().on("POST", ZOOM_TOKEN, 200, &[], &answer);
        let client = TokenClient { token_endpoint: ZOOM_TOKEN.into(), client_id: "public-id".into(), client_secret: None, method: TokenEndpointAuthMethod::None, issuer: ZOOM_ISSUER.into(), token_audiences: vec![ZOOM_AUDIENCE.into()], allow_issuer_subdomain_audiences: true, allow_named_audiences: false, allow_resource_origin_audiences: false, allow_uuid_audiences: false, sibling_audiences: Vec::new() };
        block(exchange_code(&mock, &client, "c", "v", "http://127.0.0.1:51138/callback", ZOOM)).unwrap();
        let sent = mock.seen().pop().unwrap();
        let body = String::from_utf8(sent.body.clone()).unwrap();
        assert!(body.contains("client_id=public-id") && !body.contains("client_secret") && sent.header("authorization").is_none(), "{body}");
        let kept = RemoteMcpTokens { issuer: ZOOM_ISSUER.into(), token_endpoint: ZOOM_TOKEN.into(), client_id: "public-id".into(), token_audiences: vec![ZOOM_AUDIENCE.into()], allow_issuer_subdomain_audiences: true, ..kept_for(ZOOM) };
        // As the key store gives it back.
        let kept: RemoteMcpTokens = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        assert_eq!(kept.client(), client);
        let renewed = block(refresh_tokens(&mock, &kept.client(), "r1", ZOOM, &[])).unwrap();
        assert!(kept.renewed(renewed, 0).allow_issuer_subdomain_audiences, "kept for the next refresh");
        let mut before = serde_json::to_value(&kept).unwrap();
        before.as_object_mut().unwrap().remove("allow_issuer_subdomain_audiences").unwrap();
        let before: RemoteMcpTokens = serde_json::from_value(before).unwrap();
        assert!(block(refresh_tokens(&mock, &before.client(), "r1", ZOOM, &[])).unwrap_err().why.contains("audience"));
        assert!(!serde_json::to_string(&before).unwrap().contains("allow_issuer_subdomain_audiences"));
    }

    const ELEVEN: &str = "https://api.elevenlabs.io/v1/mcp";
    const ELEVEN_ISSUER: &str = "https://api.us.elevenlabs.io";
    const ELEVEN_TOKEN: &str = "https://api.us.elevenlabs.io/v1/oauth/token";
    const ELEVEN_AUDIENCE: &str = "elevenlabs-api";

    fn eleven_client() -> TokenClient {
        TokenClient { token_endpoint: ELEVEN_TOKEN.into(), client_id: "https://pill.dev/oauth/client.json".into(), client_secret: None, method: TokenEndpointAuthMethod::None, issuer: ELEVEN_ISSUER.into(), token_audiences: vec![ELEVEN_AUDIENCE.into()], allow_issuer_subdomain_audiences: true, allow_named_audiences: true, allow_resource_origin_audiences: false, allow_uuid_audiences: false, sibling_audiences: Vec::new() }
    }

    /// A built-in's audience that is a name, not an address (ElevenLabs's
    /// `elevenlabs-api`), counts byte for byte, and only in a token whose
    /// `iss` is the discovered issuer.
    #[test]
    fn a_built_ins_named_audience_counts_only_in_its_issuers_own_token() {
        let audiences = vec![ELEVEN_AUDIENCE.to_owned()];
        let verify = |claims: Value, configured: &[String], allowed: bool| verify_token_audience(&jwt(claims), ELEVEN, ELEVEN_ISSUER, configured, true, allowed, false, false);
        let ours = |aud: Value| json!({ "aud": aud, "iss": ELEVEN_ISSUER });
        assert_eq!(verify(ours(json!(ELEVEN_AUDIENCE)), &audiences, true), Ok(()));
        assert!(verify(json!({ "aud": ELEVEN_AUDIENCE, "iss": "https://API.us.elevenlabs.io:443/" }), &audiences, true).is_ok(), "the issuer is compared as one");
        // The issuer's own token, or none: no `iss`, one that is no issuer,
        // another's (even the MCP server's own host, a look-alike, a
        // subdomain, a parent, another port, scheme or path).
        assert!(verify(json!({ "aud": ELEVEN_AUDIENCE }), &audiences, true).unwrap_err().contains("audience"), "no iss");
        for iss in [
            json!("https://evil.example.com"),
            json!("https://api.elevenlabs.io"),
            json!("https://api.eu.residency.elevenlabs.io"),
            json!("https://elevenlabs.io"),
            json!("https://a.api.us.elevenlabs.io"),
            json!("https://api.us.elevenlabs.io.evil.example.com"),
            json!("https://api.us.elevenlabs.io:8443"),
            json!("https://api.us.elevenlabs.io/other"),
            json!("https://api.us.elevenlabs.io?x=1"),
            json!("https://u@api.us.elevenlabs.io"),
            json!("http://api.us.elevenlabs.io"),
            json!("api.us.elevenlabs.io"),
            json!(ELEVEN_AUDIENCE),
            json!(""),
            json!(null),
            json!(7),
            json!([ELEVEN_ISSUER]),
        ] {
            assert!(verify(json!({ "aud": ELEVEN_AUDIENCE, "iss": iss }), &audiences, true).is_err(), "{iss}");
        }
        // A discovered issuer that is not one matches nothing, itself included.
        for issuer in ["", "http://api.us.elevenlabs.io", ELEVEN_AUDIENCE] {
            assert!(verify_token_audience(&jwt(json!({ "aud": ELEVEN_AUDIENCE, "iss": issuer })), ELEVEN, issuer, &audiences, true, true, false, false).is_err(), "{issuer:?}");
        }
        // Not a built-in's, or not in the manifest: refused.
        assert!(verify(ours(json!(ELEVEN_AUDIENCE)), &audiences, false).unwrap_err().contains("audience"));
        assert!(verify(ours(json!(ELEVEN_AUDIENCE)), &[], true).is_err());
        // Byte for byte.
        for other in ["ElevenLabs-API", "elevenlabs-api ", " elevenlabs-api", "elevenlabs-api/", "elevenlabs", "elevenlabs-api-2", "https://elevenlabs-api"] {
            assert!(verify(ours(json!(other)), &audiences, true).is_err(), "{other:?}");
        }
        // A list: strings alone, one of them ours.
        assert!(verify(ours(json!(["other-api", ELEVEN_AUDIENCE])), &audiences, true).is_ok());
        for aud in [json!([""]), json!(["other-api"]), json!([ELEVEN_AUDIENCE, 7]), json!([[ELEVEN_AUDIENCE]]), json!({ "aud": ELEVEN_AUDIENCE })] {
            assert!(verify(ours(aud.clone()), &audiences, true).is_err(), "{aud}");
        }
        assert!(verify(json!({ "aud": [ELEVEN_AUDIENCE, "other-api"], "iss": "https://evil.example.com" }), &audiences, true).is_err());
        // The server's own address (RFC 8707) still counts, whatever `iss` says.
        assert!(verify(json!({ "aud": ELEVEN }), &audiences, true).is_ok());
        assert!(verify(json!({ "aud": [ELEVEN], "iss": "zm:cid:abc" }), &audiences, false).is_ok());
        // An address in the list is never a name, nor a name an address; a
        // bare host, a pattern or a placeholder is neither.
        let mixed = vec![ELEVEN_AUDIENCE.to_owned(), XERO_AUDIENCE.to_owned()];
        assert_eq!(named_audiences(&mixed, true), vec![ELEVEN_AUDIENCE]);
        assert!(named_audiences(&mixed, false).is_empty());
        assert_eq!(issuer_audiences(XERO_ISSUER, &mixed, true), vec![XERO_AUDIENCE.to_owned()]);
        for bad in ["oauth.zoom.us", "mcp.example.com/resources", "*", "elevenlabs-*", "{x}", "-bad", "_bad", "a b", "a:b", "é", "", " "] {
            let configured = vec![bad.to_owned()];
            assert!(named_audiences(&configured, true).is_empty(), "{bad:?}");
            // An empty `aud` names none, whatever is listed: the server's to check.
            assert_eq!(verify(ours(json!(bad)), &configured, true).is_ok(), bad.is_empty(), "{bad:?}");
        }
    }

    /// A refusal says what the token named, held to what an error may
    /// carry, and still reads as a refusal however the name is made.
    #[test]
    fn a_refused_audience_is_named_in_its_error() {
        let why = |aud: Value| verify_token_audience(&jwt(json!({ "aud": aud, "iss": ELEVEN_ISSUER })), ELEVEN, ELEVEN_ISSUER, &[], true, true, false, false).unwrap_err();
        assert_eq!(why(json!(ELEVEN_AUDIENCE)), "the access token is for another audience than https://api.elevenlabs.io/v1/mcp (it names `elevenlabs-api`): refused");
        assert_eq!(why(json!(["a", 7, "b"])), "the access token is for another audience than https://api.elevenlabs.io/v1/mcp (it names `a`, `b`, and a value that is not text): refused");
        // The server's own address, refused for what is beside it: said.
        assert_eq!(why(json!([ELEVEN, { "k": "hunter2" }])), "the access token is for another audience than https://api.elevenlabs.io/v1/mcp (it names `https://api.elevenlabs.io/v1/mcp`, and a value that is not text): refused");
        assert!(why(json!(["a", "b", "c", "d", 7])).ends_with("(it names `a`, `b`, `c` and more, and a value that is not text): refused"));
        assert!(why(json!(["a", "b", "c", "d"])).ends_with("(it names `a`, `b`, `c` and more): refused"));
        assert!(why(json!(["a", "b", "c"])).ends_with("(it names `a`, `b`, `c`): refused"));
        for aud in [json!(7), json!([7]), json!({ "a": "b" })] {
            assert_eq!(why(aud.clone()), "the access token is for another audience than https://api.elevenlabs.io/v1/mcp (it names a value that is not text): refused", "{aud}");
        }
        // An address says no user, query or fragment.
        assert!(why(json!("https://u:hunter2@id.example.com/r?k=hunter2#hunter2")).ends_with("(it names `https://id.example.com/r`): refused"));
        // Printable ASCII alone, and never out of its backticks.
        assert!(why(json!("a\n\u{1b}[31m`\u{202e}é b")).ends_with("(it names `a??[31m??? b`): refused"));
        // Cut by characters, never inside one.
        assert!(why(json!("x".repeat(AUDIENCE_SHOWN))).ends_with(&format!("`{}`): refused", "x".repeat(AUDIENCE_SHOWN))));
        assert!(why(json!("é".repeat(5_000))).ends_with(&format!("`{}...`): refused", "?".repeat(AUDIENCE_SHOWN))));
        assert!(why(json!(vec!["x".repeat(5_000); 50])).len() < 600);
    }

    /// ElevenLabs's sign-in at its token endpoint: the name is taken at the
    /// exchange and at a refresh from the sign-in as kept, and refused from
    /// one kept without the leave or in a token another issuer made.
    #[test]
    fn elevenlabs_audience_is_taken_at_the_exchange_and_at_every_refresh() {
        let answer = |iss: &str| json!({ "access_token": jwt(json!({ "aud": ELEVEN_AUDIENCE, "iss": iss, "scope": "user_read" })), "refresh_token": "r2", "token_type": "Bearer", "expires_in": 3600, "scope": "user_read" }).to_string();
        let mock = Mock::default().on("POST", ELEVEN_TOKEN, 200, &[], &answer(ELEVEN_ISSUER));
        let client = eleven_client();
        let tokens = block(exchange_code(&mock, &client, "c", "v", "http://127.0.0.1:51180/", ELEVEN)).unwrap();
        assert_eq!(tokens.scope, GrantedScope::Said("user_read".into()));
        assert!(format!("{client:?}").contains("allow_named_audiences: true"));

        let kept = RemoteMcpTokens {
            issuer: ELEVEN_ISSUER.into(),
            token_endpoint: ELEVEN_TOKEN.into(),
            client_id: client.client_id.clone(),
            token_audiences: client.token_audiences.clone(),
            allow_issuer_subdomain_audiences: true,
            allow_named_audiences: true,
            ..kept_for(ELEVEN)
        };
        // As the key store gives it back.
        let kept: RemoteMcpTokens = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        assert_eq!(kept.client(), client);
        let renewed = kept.renewed(block(refresh_tokens(&mock, &kept.client(), "r1", ELEVEN, &[])).unwrap(), 0);
        assert!(renewed.allow_named_audiences, "kept for the next refresh");
        assert!(block(refresh_tokens(&mock, &renewed.client(), "r2", ELEVEN, &[])).is_ok());

        // A sign-in kept before the leave was there reads as having none,
        // and says nothing of it when written.
        let mut before = serde_json::to_value(&kept).unwrap();
        assert_eq!(before.as_object_mut().unwrap().remove("allow_named_audiences"), Some(json!(true)));
        let before: RemoteMcpTokens = serde_json::from_value(before).unwrap();
        assert!(!before.allow_named_audiences);
        assert!(!serde_json::to_string(&before).unwrap().contains("allow_named_audiences"));
        assert!(block(refresh_tokens(&mock, &before.client(), "r1", ELEVEN, &[])).unwrap_err().why.contains("audience"));

        // Another issuer's token is refused at both.
        let elsewhere = Mock::default().on("POST", ELEVEN_TOKEN, 200, &[], &answer("https://evil.example.com"));
        assert!(block(exchange_code(&elsewhere, &client, "c", "v", "http://127.0.0.1:51180/", ELEVEN)).unwrap_err().contains("audience"));
        assert!(block(refresh_tokens(&elsewhere, &kept.client(), "r1", ELEVEN, &[])).unwrap_err().why.contains("audience"));

        // Made from a discovered server, it holds the leave it was given.
        let server = AuthorizationServer { issuer: ELEVEN_ISSUER.into(), token_endpoint: ELEVEN_TOKEN.into(), ..xero_server() };
        let plan = ClientPlan::Cimd { client_id: client.client_id.clone() };
        assert_eq!(TokenClient::from_plan(&server, &plan, client.token_audiences.clone(), true, true, false, false).unwrap(), client);
        assert!(!TokenClient::from_plan(&server, &plan, client.token_audiences.clone(), true, false, false, false).unwrap().allow_named_audiences);
    }

    const ATTIO: &str = "https://mcp.attio.com/mcp";
    const ATTIO_ISSUER: &str = "https://app.attio.com";
    const ATTIO_TOKEN: &str = "https://app.attio.com/oidc/token";
    const ATTIO_AUDIENCE: &str = "https://mcp.attio.com";

    fn attio_client() -> TokenClient {
        TokenClient { token_endpoint: ATTIO_TOKEN.into(), client_id: "dyn-1".into(), client_secret: None, method: TokenEndpointAuthMethod::None, issuer: ATTIO_ISSUER.into(), token_audiences: vec![ATTIO_AUDIENCE.into()], allow_issuer_subdomain_audiences: true, allow_named_audiences: true, allow_resource_origin_audiences: true, allow_uuid_audiences: false, sibling_audiences: Vec::new() }
    }

    /// A built-in's audience that is the root of the server's own origin
    /// (Attio's `https://mcp.attio.com` for `https://mcp.attio.com/mcp`)
    /// counts only where it is listed, and only in a token whose `iss` is
    /// the discovered issuer.
    #[test]
    fn a_built_ins_resource_origin_audience_counts_only_listed_and_in_its_issuers_own_token() {
        let audiences = vec![ATTIO_AUDIENCE.to_owned()];
        // The other two leaves on throughout: neither takes it by itself.
        let verify = |claims: Value, configured: &[String], allowed: bool| verify_token_audience(&jwt(claims), ATTIO, ATTIO_ISSUER, configured, true, true, allowed, false);
        let ours = |aud: Value| json!({ "aud": aud, "iss": ATTIO_ISSUER });
        assert_eq!(verify(ours(json!(ATTIO_AUDIENCE)), &audiences, true), Ok(()));
        // Compared as addresses are, however either is written.
        for same in ["https://mcp.attio.com/", "https://MCP.attio.com:443"] {
            assert!(verify(ours(json!(same)), &audiences, true).is_ok(), "{same}");
            assert!(verify(ours(json!(ATTIO_AUDIENCE)), &[same.to_owned()], true).is_ok(), "{same} listed");
        }
        assert!(verify(json!({ "aud": ATTIO_AUDIENCE, "iss": "https://APP.attio.com:443/" }), &audiences, true).is_ok(), "the issuer is compared as one");
        assert!(verify(ours(json!(["https://other.example.com", ATTIO_AUDIENCE])), &audiences, true).is_ok());
        assert!(verify(ours(json!([ATTIO_AUDIENCE, 7])), &audiences, true).is_err());

        // Never unlisted, and never for a plugin that is no built-in.
        assert!(verify(ours(json!(ATTIO_AUDIENCE)), &[], true).unwrap_err().contains("audience"), "not listed");
        assert!(verify(ours(json!(ATTIO_AUDIENCE)), &audiences, false).unwrap_err().contains("audience"), "not a built-in's");

        // The issuer's own token, or none.
        assert!(verify(json!({ "aud": ATTIO_AUDIENCE }), &audiences, true).unwrap_err().contains("audience"), "no iss");
        for iss in [
            json!(ATTIO_AUDIENCE),
            json!(ATTIO),
            json!("https://evil.example.com"),
            json!("https://sub.app.attio.com"),
            json!("https://attio.com"),
            json!("https://app.attio.com.evil.example.com"),
            json!("https://app.attio.com:8443"),
            json!("https://app.attio.com/other"),
            json!("http://app.attio.com"),
            json!("app.attio.com"),
            json!(""),
            json!(null),
            json!([ATTIO_ISSUER]),
        ] {
            assert!(verify(json!({ "aud": ATTIO_AUDIENCE, "iss": iss }), &audiences, true).is_err(), "{iss}");
        }
        // A discovered issuer that is not one matches nothing, itself included.
        for issuer in ["", "http://app.attio.com", "app.attio.com"] {
            assert!(verify_token_audience(&jwt(json!({ "aud": ATTIO_AUDIENCE, "iss": issuer })), ATTIO, issuer, &audiences, true, true, true, false).is_err(), "{issuer:?}");
        }

        // Another audience than the one listed.
        for aud in ["https://mcp.attio.com/other", "https://mcp.attio.com//", "https://mcp.attio.com:8443", "http://mcp.attio.com", "mcp.attio.com", "https://attio.com", "https://other.attio.com", "https://x.mcp.attio.com"] {
            assert!(verify(ours(json!(aud)), &audiences, true).is_err(), "{aud}");
        }
        // Listed, but no root of the server's own origin: a sibling path,
        // another host, port or scheme, or one not written out whole.
        for listed in [
            "https://mcp.attio.com/other",
            "https://mcp.attio.com/mcp/",
            "https://mcp.attio.com//",
            "https://mcp.attio.com/.",
            "https://mcp.attio.com:8443",
            "http://mcp.attio.com",
            "https://other.attio.com",
            "https://x.mcp.attio.com",
            "https://attio.com",
            "https://mcp.attio.com.evil.example.com",
            "https://evil.example.com",
            "https://u@mcp.attio.com",
            "https://mcp.attio.com?x=1",
            "https://mcp.attio.com#x",
            "https://*.attio.com",
            "https://{x}.attio.com",
            "mcp.attio.com",
            "",
        ] {
            let configured = vec![listed.to_owned()];
            assert!(resource_origin_audiences(ATTIO, &configured, true).is_empty(), "{listed:?}");
            assert!(verify(ours(json!(ATTIO_AUDIENCE)), &configured, true).is_err(), "{listed:?} is not the root");
            if !listed.is_empty() {
                assert!(verify(ours(json!(listed)), &configured, true).is_err(), "{listed:?}");
            }
        }

        // The server's own address still counts, whatever `iss` says.
        assert!(verify(json!({ "aud": ATTIO }), &audiences, false).is_ok());
        assert!(verify(json!({ "aud": [ATTIO], "iss": "https://evil.example.com" }), &audiences, true).is_ok());

        // Only the root of the list, once canonical; none without the leave,
        // or for a server's address that does not read as one.
        let mixed = vec![ELEVEN_AUDIENCE.to_owned(), "https://mcp.attio.com/other".to_owned(), ATTIO_AUDIENCE.to_owned(), XERO_AUDIENCE.to_owned()];
        assert_eq!(resource_origin_audiences(ATTIO, &mixed, true), vec!["https://mcp.attio.com/".to_owned()]);
        assert!(resource_origin_audiences(ATTIO, &mixed, false).is_empty());
        for resource in ["", "http://mcp.attio.com/mcp", "https://mcp.attio.com/mcp?x=1"] {
            assert!(resource_origin_audiences(resource, &mixed, true).is_empty(), "{resource:?}");
        }
        // A port of the server's own is part of its origin.
        let ported = vec!["https://mcp.attio.com:8443".to_owned()];
        assert_eq!(resource_origin_audiences("https://mcp.attio.com:8443/mcp", &ported, true), vec!["https://mcp.attio.com:8443/".to_owned()]);
        assert!(resource_origin_audiences("https://mcp.attio.com:8443/mcp", &audiences, true).is_empty());

        // A path beside the server's is no root, with the leave too: Xero's
        // `/resources`, were it on the MCP server's own host.
        let sibling = vec!["https://api.xero.com/resources".to_owned()];
        assert!(same_origin(&sibling[0], XERO_MCP), "the server's own origin");
        assert!(verify_token_audience(&jwt(json!({ "aud": sibling[0], "iss": XERO_ISSUER })), XERO_MCP, XERO_ISSUER, &sibling, true, true, true, false).is_err());
    }

    /// Attio's sign-in at its token endpoint: the root of the server's
    /// origin is taken at the exchange and at a refresh from the sign-in as
    /// kept, and refused from one kept without the leave or in a token
    /// another issuer made.
    #[test]
    fn attio_audience_is_taken_at_the_exchange_and_at_every_refresh() {
        let answer = |claims: Value| json!({ "access_token": jwt(claims), "refresh_token": "r2", "token_type": "Bearer", "expires_in": 3600 }).to_string();
        let mock = Mock::default().on("POST", ATTIO_TOKEN, 200, &[], &answer(json!({ "aud": ATTIO_AUDIENCE, "iss": ATTIO_ISSUER })));
        let client = attio_client();
        let exchange = |mock: &Mock, client: &TokenClient| block(exchange_code(mock, client, "c", "v", "http://127.0.0.1:51180/", ATTIO));
        assert!(exchange(&mock, &client).is_ok());
        assert!(format!("{client:?}").contains("allow_resource_origin_audiences: true"));
        // Unlisted, or not a built-in's.
        assert!(exchange(&mock, &TokenClient { token_audiences: vec![], ..client.clone() }).unwrap_err().contains("audience"));
        assert!(exchange(&mock, &TokenClient { allow_resource_origin_audiences: false, ..client.clone() }).unwrap_err().contains("audience"));

        let kept = RemoteMcpTokens {
            issuer: ATTIO_ISSUER.into(),
            token_endpoint: ATTIO_TOKEN.into(),
            client_id: client.client_id.clone(),
            token_audiences: client.token_audiences.clone(),
            allow_issuer_subdomain_audiences: true,
            allow_named_audiences: true,
            allow_resource_origin_audiences: true,
            ..kept_for(ATTIO)
        };
        // As the key store gives it back.
        let kept: RemoteMcpTokens = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        assert_eq!(kept.client(), client);
        let renewed = kept.renewed(block(refresh_tokens(&mock, &kept.client(), "r1", ATTIO, &[])).unwrap(), 0);
        assert!(renewed.allow_resource_origin_audiences, "kept for the next refresh");
        assert!(block(refresh_tokens(&mock, &renewed.client(), "r2", ATTIO, &[])).is_ok());

        // A sign-in kept before the leave was there reads as having none,
        // and says nothing of it when written.
        let mut before = serde_json::to_value(&kept).unwrap();
        assert_eq!(before.as_object_mut().unwrap().remove("allow_resource_origin_audiences"), Some(json!(true)));
        let before: RemoteMcpTokens = serde_json::from_value(before).unwrap();
        assert!(!before.allow_resource_origin_audiences);
        assert!(!serde_json::to_string(&before).unwrap().contains("allow_resource_origin_audiences"));
        assert!(block(refresh_tokens(&mock, &before.client(), "r1", ATTIO, &[])).unwrap_err().why.contains("audience"));

        // Another issuer's token, or one that names none, is refused at both.
        for claims in [json!({ "aud": ATTIO_AUDIENCE, "iss": "https://evil.example.com" }), json!({ "aud": ATTIO_AUDIENCE, "iss": ATTIO_AUDIENCE }), json!({ "aud": ATTIO_AUDIENCE })] {
            let elsewhere = Mock::default().on("POST", ATTIO_TOKEN, 200, &[], &answer(claims.clone()));
            assert!(exchange(&elsewhere, &client).unwrap_err().contains("audience"), "{claims}");
            assert!(block(refresh_tokens(&elsewhere, &kept.client(), "r1", ATTIO, &[])).unwrap_err().why.contains("audience"), "{claims}");
        }

        // Made from a discovered server, it holds the leave it was given.
        let server = AuthorizationServer { issuer: ATTIO_ISSUER.into(), token_endpoint: ATTIO_TOKEN.into(), ..xero_server() };
        let plan = ClientPlan::Cimd { client_id: client.client_id.clone() };
        assert_eq!(TokenClient::from_plan(&server, &plan, client.token_audiences.clone(), true, true, true, false).unwrap(), client);
        assert!(!TokenClient::from_plan(&server, &plan, client.token_audiences.clone(), true, true, false, false).unwrap().allow_resource_origin_audiences);
    }

    const ATLASSIAN: &str = "https://mcp.atlassian.com/v2/mcp";
    const ATLASSIAN_ISSUER: &str = "https://auth.atlassian.com/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3";
    const ATLASSIAN_ROOT: &str = "https://auth.atlassian.com";
    const ATLASSIAN_TOKEN: &str = "https://auth.atlassian.com/oauth/token";
    const ATLASSIAN_CLIENT: &str = "AbCdEfGhIjKlMnOpQrStUvWxYz012345";
    /// A site's cloudId, made up.
    const SITE: &str = "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9";

    /// What a shipped Atlassian manifest lists: `rovo`, and its own product.
    fn atlassian_audiences(product: &str) -> Vec<String> {
        vec!["ari:cloud:rovo::site/{uuid}".into(), format!("ari:cloud:{product}::site/{{uuid}}")]
    }

    fn site(product: &str) -> String {
        format!("ari:cloud:{product}::site/{SITE}")
    }

    fn atlassian_client(product: &str) -> TokenClient {
        TokenClient { token_endpoint: ATLASSIAN_TOKEN.into(), client_id: ATLASSIAN_CLIENT.into(), client_secret: None, method: TokenEndpointAuthMethod::None, issuer: ATLASSIAN_ISSUER.into(), token_audiences: atlassian_audiences(product), allow_issuer_subdomain_audiences: true, allow_named_audiences: true, allow_resource_origin_audiences: true, allow_uuid_audiences: true, sibling_audiences: Vec::new() }
    }

    /// The sites an Atlassian token names (`ari:cloud:jira::site/<cloudId>`)
    /// count for the products listed, whichever site it is, and only in a
    /// token of the discovered issuer's or of its origin's root.
    #[test]
    fn a_built_ins_uuid_audience_counts_only_listed_and_in_its_issuers_own_token() {
        // The other three leaves on throughout: none takes it by itself.
        let verify = |claims: Value, configured: &[String], allowed: bool| verify_token_audience(&jwt(claims), ATLASSIAN, ATLASSIAN_ISSUER, configured, true, true, true, allowed);
        let ours = |aud: Value| json!({ "aud": aud, "iss": ATLASSIAN_ISSUER });
        for product in ["jira", "confluence"] {
            let audiences = atlassian_audiences(product);
            for iss in [ATLASSIAN_ISSUER, ATLASSIAN_ROOT, "https://auth.atlassian.com/", "https://AUTH.atlassian.com:443"] {
                // As seen live, for either product.
                let live = json!([ATLASSIAN_CLIENT, site("rovo"), site("jira")]);
                assert_eq!(verify(json!({ "aud": live, "iss": iss }), &audiences, true), Ok(()), "{product} {iss}");
                // One product alone, in a list or not; another site.
                assert_eq!(verify(json!({ "aud": [ATLASSIAN_CLIENT, site(product)], "iss": iss }), &audiences, true), Ok(()), "{product} {iss}");
                assert_eq!(verify(json!({ "aud": site(product), "iss": iss }), &audiences, true), Ok(()), "{product} {iss}");
                assert_eq!(verify(json!({ "aud": format!("ari:cloud:{product}::site/ffffffff-0000-4999-aaaa-0123456789ab"), "iss": iss }), &audiences, true), Ok(()), "{product} {iss}");
            }
            // Not a built-in's, not listed, or the client's ID alone.
            let live = json!([ATLASSIAN_CLIENT, site("rovo"), site(product)]);
            let why = verify(ours(live.clone()), &audiences, false).unwrap_err();
            assert!(why.contains("audience") && why.ends_with(": refused"), "{why}");
            assert!(verify(ours(live), &[], true).is_err());
            assert!(verify(ours(json!([ATLASSIAN_CLIENT])), &audiences, true).is_err());
        }

        // Another product's site is another audience.
        let audiences = atlassian_audiences("confluence");
        assert!(verify(ours(json!([ATLASSIAN_CLIENT, site("jira")])), &audiences, true).is_err(), "Jira's alone, for Confluence");
        assert!(verify(ours(json!(site("confluence"))), &atlassian_audiences("jira"), true).is_err(), "Confluence's alone, for Jira");

        // One UUID in lower case, all of it and nothing else.
        for id in [
            "",
            "{uuid}",
            "*",
            "0A1B2C3D-4E5F-6071-8293-A4B5C6D7E8F9",
            "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8fF",
            "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f",
            "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f90",
            "0a1b2c3d4e5f60718293a4b5c6d7e8f9",
            "0a1b2c3d4-e5f-6071-8293-a4b5c6d7e8f9",
            "0a1b2c3d-4e5f-6071-8293a-4b5c6d7e8f9",
            "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f-",
            "0a1b2c3d04e5f-6071-8293-a4b5c6d7e8f9",
            "0a1b2c3g-4e5f-6071-8293-a4b5c6d7e8f9",
            "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8é",
            "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9/extra",
            "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9/",
            "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9 ",
            "0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9\n",
            " 0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9",
            "/0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9",
            "{0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9}",
        ] {
            assert!(!is_lowercase_uuid(id), "{id:?}");
            assert!(verify(ours(json!(format!("ari:cloud:confluence::site/{id}"))), &audiences, true).is_err(), "{id:?}");
        }
        assert!(is_lowercase_uuid(SITE));
        // What comes before it, byte for byte.
        for aud in [SITE.to_owned(), format!("/{SITE}"), format!("ARI:cloud:confluence::site/{SITE}"), format!(" {}", site("confluence")), format!("x{}", site("confluence")), format!("ari:cloud:confluence::sites/{SITE}"), format!("ari:cloud:confluence:x:site/{SITE}"), format!("https://auth.atlassian.com/{SITE}")] {
            assert!(verify(ours(json!(aud)), &audiences, true).is_err(), "{aud:?}");
        }
        // A list is strings alone, whatever else it names.
        for aud in [json!([site("confluence"), 7]), json!([null, site("confluence")]), json!([[site("confluence")]]), json!({ "aud": site("confluence") })] {
            assert!(verify(ours(aud.clone()), &audiences, true).is_err(), "{aud}");
        }

        // The issuer's own token or its origin's root's, or none.
        assert!(verify(json!({ "aud": site("confluence") }), &audiences, true).unwrap_err().contains("audience"), "no iss");
        for iss in [
            json!("https://auth.atlassian.com/other"),
            json!("https://auth.atlassian.com/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3/"),
            json!("https://auth.atlassian.com/vcedsk8zhncyf1g234fktc4lnipbbhu3"),
            json!("https://auth.atlassian.com//"),
            json!("https://auth.atlassian.com/."),
            json!("https://sub.auth.atlassian.com"),
            json!("https://atlassian.com"),
            json!("https://mcp.atlassian.com"),
            json!("https://auth.atlassian.com.evil.example.com"),
            json!("https://evil.example.com"),
            json!("https://auth.atlassian.com:8443"),
            json!("https://auth.atlassian.com:443:443"),
            json!("https://auth.atlassian.com?x=1"),
            json!("https://auth.atlassian.com#x"),
            json!("https://u@auth.atlassian.com"),
            json!("http://auth.atlassian.com"),
            json!("http://auth.atlassian.com/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3"),
            json!("auth.atlassian.com"),
            json!(""),
            json!(null),
            json!(7),
            json!([ATLASSIAN_ROOT]),
        ] {
            assert!(verify(json!({ "aud": site("confluence"), "iss": iss }), &audiences, true).is_err(), "{iss}");
        }
        // Never the other way: a path's token, where the root was discovered.
        assert!(!same_issuer_or_origin_root(ATLASSIAN_ISSUER, ATLASSIAN_ROOT));
        // A port of the issuer's own is part of its origin.
        let ported = "https://auth.atlassian.com:8443/path";
        for iss in [ported, "https://auth.atlassian.com:8443", "https://auth.atlassian.com:8443/"] {
            assert!(same_issuer_or_origin_root(iss, ported), "{iss}");
        }
        for iss in [ATLASSIAN_ROOT, "https://auth.atlassian.com:443", "https://auth.atlassian.com/path", "https://auth.atlassian.com:8444", "https://auth.atlassian.com:8443:8443", "https://auth.atlassian.com:443:8443"] {
            assert!(!same_issuer_or_origin_root(iss, ported), "{iss}");
        }
        // A discovered issuer that is not one matches nothing, itself included.
        for issuer in ["", "http://auth.atlassian.com", "auth.atlassian.com"] {
            assert!(verify_token_audience(&jwt(json!({ "aud": site("confluence"), "iss": issuer })), ATLASSIAN, issuer, &audiences, true, true, true, true).is_err(), "{issuer:?}");
        }

        // The root's token takes these alone: a name and the root of the
        // server's own origin still need the discovered issuer itself.
        for listed in [ELEVEN_AUDIENCE, "https://mcp.atlassian.com"] {
            let configured = vec![listed.to_owned()];
            assert!(verify(ours(json!(listed)), &configured, true).is_ok(), "{listed}");
            assert!(verify(json!({ "aud": listed, "iss": ATLASSIAN_ROOT }), &configured, true).is_err(), "{listed}");
        }

        // The server's own address still counts, whatever `iss` says, and a
        // token that names no audience is still the server's to check.
        assert!(verify(json!({ "aud": ATLASSIAN }), &audiences, true).is_ok());
        for claims in [json!({ "sub": "x" }), json!({ "aud": null }), json!({ "aud": "" }), json!({ "aud": [] })] {
            assert!(verify(claims.clone(), &audiences, true).is_ok(), "{claims}");
        }

        // Only what stands for a UUID, and none without the leave.
        let mixed = vec![ELEVEN_AUDIENCE.to_owned(), XERO_AUDIENCE.to_owned(), "ari:cloud:rovo::site/{uuid}".to_owned(), "https://auth.atlassian.com/{uuid}".to_owned(), "ari:cloud:rovo::site/*".to_owned(), site("rovo")];
        assert_eq!(uuid_audience_prefixes(&mixed, true), vec!["ari:cloud:rovo::site/"]);
        assert!(uuid_audience_prefixes(&mixed, false).is_empty());
        assert_eq!(named_audiences(&mixed, true), vec![ELEVEN_AUDIENCE]);
        assert!(issuer_audiences(ATLASSIAN_ISSUER, &mixed, true).is_empty());
    }

    /// A listed site in a token of an issuer that does not count is refused
    /// naming that issuer, held to what an error may carry; any other refusal
    /// says nothing of it. Either way it still reads as a refusal.
    #[test]
    fn a_listed_uuid_audience_refused_for_its_issuer_names_the_issuer() {
        let audiences = atlassian_audiences("jira");
        let refused = |claims: Value, allowed: bool| verify_token_audience(&jwt(claims), ATLASSIAN, ATLASSIAN_ISSUER, &audiences, true, true, true, allowed).unwrap_err();
        let why = |iss: Value| refused(json!({ "aud": site("jira"), "iss": iss }), true);
        let says = |issuer: &str| format!("the access token is for another audience than {ATLASSIAN} (it names `{}`, and {issuer}): refused", site("jira"));
        for (iss, issuer) in [
            (json!("https://api.atlassian.com/other"), "its issuer as `https://api.atlassian.com/other`"),
            (json!("atlassian"), "its issuer as `atlassian`"),
            (json!("https://u:hunter2@id.example.com/r?k=hunter2#hunter2"), "its issuer as `https://id.example.com/r`"),
            (json!("a\n\u{1b}[31m`\u{202e}é b"), "its issuer as `a??[31m??? b`"),
            (json!(""), "its issuer as ``"),
            (json!(["hunter2"]), "its issuer as a value that is not text"),
            (json!(7), "its issuer as a value that is not text"),
            (json!(null), "no issuer"),
        ] {
            assert_eq!(why(iss.clone()), says(issuer), "{iss}");
        }
        assert_eq!(refused(json!({ "aud": site("jira") }), true), says("no issuer"));
        assert_eq!(why(json!("x".repeat(5_000))), says(&format!("its issuer as `{}...`", "x".repeat(AUDIENCE_SHOWN))));

        // Wherever in the list the site is, past those the error shows too.
        let elsewhere = "https://evil.example.com";
        let long = json!([ATLASSIAN_CLIENT, "b", "c", site("rovo")]);
        assert!(refused(json!({ "aud": long, "iss": elsewhere }), true).ends_with("`c` and more, and its issuer as `https://evil.example.com`): refused"));
        assert!(refused(json!({ "aud": [site("jira"), 7], "iss": elsewhere }), true).ends_with("and a value that is not text, and its issuer as `https://evil.example.com`): refused"));

        // Not the issuer's doing: a site not listed, one that is no UUID, no
        // leave, or a list refused for what else is in it.
        for (claims, allowed) in [
            (json!({ "aud": site("confluence"), "iss": elsewhere }), true),
            (json!({ "aud": "ari:cloud:jira::site/x", "iss": elsewhere }), true),
            (json!({ "aud": site("jira"), "iss": elsewhere }), false),
            (json!({ "aud": [site("jira"), 7], "iss": ATLASSIAN_ROOT }), true),
        ] {
            let why = refused(claims.clone(), allowed);
            assert!(!why.contains("issuer") && why.ends_with("): refused"), "{claims}: {why}");
        }
    }

    /// Only a bracketed host holds a `:`: an address with two ports is none,
    /// nor is one with more than a port after its `]`.
    #[test]
    fn an_address_with_two_ports_is_none() {
        for bad in ["https://auth.atlassian.com:443:443", "https://auth.atlassian.com:443:443/path", "https://u@auth.atlassian.com:1:443", "https://::1", "https://::1:443/", "https://:443:443", "https://[::1]junk", "https://[::1]x:8443"] {
            assert!(parse_https(bad).is_err(), "{bad}");
            assert!(!same_origin(bad, bad), "{bad}");
        }
        for (good, origin) in [("https://auth.atlassian.com:443", ATLASSIAN_ROOT), ("https://u:p@auth.atlassian.com:8443/x:y", "https://auth.atlassian.com:8443"), ("https://[::1]", "https://[::1]"), ("https://[::1]:8443/", "https://[::1]:8443")] {
            assert_eq!(parse_https(good).map(|parsed| parsed.origin()).as_deref(), Ok(origin), "{good}");
        }
    }

    /// Atlassian's sign-in at its token endpoint: the site is taken at the
    /// exchange and at a refresh from the sign-in as kept, and refused from
    /// one kept without the leave or in a token another issuer made.
    #[test]
    fn atlassian_audiences_are_taken_at_the_exchange_and_at_every_refresh() {
        let answer = |claims: Value| json!({ "access_token": jwt(claims), "refresh_token": "r2", "token_type": "Bearer", "expires_in": 3600 }).to_string();
        let live = json!([ATLASSIAN_CLIENT, site("rovo"), site("jira")]);
        let exchange = |mock: &Mock, client: &TokenClient| block(exchange_code(mock, client, "c", "v", "http://127.0.0.1:51180/", ATLASSIAN));
        let server = AuthorizationServer { issuer: ATLASSIAN_ISSUER.into(), token_endpoint: ATLASSIAN_TOKEN.into(), ..xero_server() };
        for product in ["jira", "confluence"] {
            let client = atlassian_client(product);
            assert!(format!("{client:?}").contains("allow_uuid_audiences: true"));
            let kept = RemoteMcpTokens {
                issuer: ATLASSIAN_ISSUER.into(),
                token_endpoint: ATLASSIAN_TOKEN.into(),
                client_id: client.client_id.clone(),
                token_audiences: client.token_audiences.clone(),
                allow_issuer_subdomain_audiences: true,
                allow_named_audiences: true,
                allow_resource_origin_audiences: true,
                allow_uuid_audiences: true,
                ..kept_for(ATLASSIAN)
            };
            // As the key store gives it back.
            let kept: RemoteMcpTokens = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
            assert_eq!(kept.client(), client);
            // A sign-in kept before the leave was there reads as having none,
            // and says nothing of it when written.
            let mut before = serde_json::to_value(&kept).unwrap();
            assert_eq!(before.as_object_mut().unwrap().remove("allow_uuid_audiences"), Some(json!(true)));
            let before: RemoteMcpTokens = serde_json::from_value(before).unwrap();
            assert!(!before.allow_uuid_audiences);
            assert!(!serde_json::to_string(&before).unwrap().contains("allow_uuid_audiences"));

            for iss in [ATLASSIAN_ISSUER, ATLASSIAN_ROOT] {
                let mock = Mock::default().on("POST", ATLASSIAN_TOKEN, 200, &[], &answer(json!({ "aud": live, "iss": iss })));
                assert!(exchange(&mock, &client).is_ok(), "{product} {iss}");
                // Unlisted, or not a built-in's.
                assert!(exchange(&mock, &TokenClient { token_audiences: vec![], ..client.clone() }).unwrap_err().contains("audience"));
                assert!(exchange(&mock, &TokenClient { allow_uuid_audiences: false, ..client.clone() }).unwrap_err().contains("audience"));

                let renewed = kept.renewed(block(refresh_tokens(&mock, &kept.client(), "r1", ATLASSIAN, &[])).unwrap(), 0);
                assert!(renewed.allow_uuid_audiences, "kept for the next refresh");
                assert!(block(refresh_tokens(&mock, &renewed.client(), "r2", ATLASSIAN, &[])).is_ok());
                assert!(block(refresh_tokens(&mock, &before.client(), "r1", ATLASSIAN, &[])).unwrap_err().why.contains("audience"));
            }

            // Another issuer's token, or one that names none, is refused at both.
            for claims in [json!({ "aud": live, "iss": "https://evil.example.com" }), json!({ "aud": live, "iss": "https://auth.atlassian.com/other" }), json!({ "aud": live })] {
                let elsewhere = Mock::default().on("POST", ATLASSIAN_TOKEN, 200, &[], &answer(claims.clone()));
                assert!(exchange(&elsewhere, &client).unwrap_err().contains("audience"), "{claims}");
                assert!(block(refresh_tokens(&elsewhere, &kept.client(), "r1", ATLASSIAN, &[])).unwrap_err().why.contains("audience"), "{claims}");
            }

            // Made from a discovered server, it holds the leave it was given:
            // for a client registered there, and for one planned.
            assert_eq!(TokenClient::from_authorization_server(&server, ATLASSIAN_CLIENT, None, TokenEndpointAuthMethod::None, client.token_audiences.clone(), true, true, true, true), client);
            let plan = ClientPlan::Cimd { client_id: client.client_id.clone() };
            assert_eq!(TokenClient::from_plan(&server, &plan, client.token_audiences.clone(), true, true, true, true).unwrap(), client);
            assert!(!TokenClient::from_plan(&server, &plan, client.token_audiences.clone(), true, true, true, false).unwrap().allow_uuid_audiences);
        }
    }

    /// Drata's servers, one a region: the server's `resource`, the discovered
    /// token endpoint, the audience its tokens name, and the `iss` a pair
    /// pins. The discovered issuer is a proxy's, at the server's own host.
    const DRATA: [[&str; 4]; 3] = [
        ["https://mcp.drata.com", "https://drata-prod.us.auth0.com/oauth/token", "https://mcp-us.drata.com", "https://drata-prod.us.auth0.com/"],
        ["https://mcp-euc1.drata.com", "https://drata-prod.eu.auth0.com/oauth/token", "https://mcp-eu.drata.com", "https://drata-prod.eu.auth0.com/"],
        ["https://mcp-apse2.drata.com", "https://drata-prod.au.auth0.com/oauth/token", "https://mcp-apac.drata.com", "https://drata-prod.au.auth0.com/"],
    ];

    fn sibling(resource: &str, audience: &str, issuer: Option<&str>) -> SiblingAudience {
        SiblingAudience { resource: resource.into(), audience: audience.into(), issuer: issuer.map(str::to_owned) }
    }

    /// The three regions' pairs in one list, as a shipped manifest has them.
    fn drata_pairs(pinned: bool) -> Vec<SiblingAudience> {
        DRATA.iter().map(|[resource, _, audience, pin]| sibling(resource, audience, pinned.then_some(*pin))).collect()
    }

    fn drata_issuer(resource: &str) -> String {
        format!("{resource}/auth0-proxy")
    }

    /// A client signed in at one region, holding every region's pair.
    fn drata_client(region: usize, pinned: bool) -> TokenClient {
        let [resource, token_endpoint, _, _] = DRATA[region];
        TokenClient {
            token_endpoint: token_endpoint.into(),
            client_id: "dyn-1".into(),
            client_secret: None,
            method: TokenEndpointAuthMethod::None,
            issuer: drata_issuer(resource),
            token_audiences: vec![],
            allow_issuer_subdomain_audiences: true,
            allow_named_audiences: true,
            allow_resource_origin_audiences: true,
            allow_uuid_audiences: true,
            sibling_audiences: drata_pairs(pinned),
        }
    }

    /// A sibling host's audience counts at its own region's server, in the
    /// discovered issuer's token, and nowhere else.
    #[test]
    fn a_sibling_audience_counts_only_at_its_own_server_in_its_issuers_own_token() {
        for (at, [resource, ..]) in DRATA.iter().enumerate() {
            let client = drata_client(at, false);
            let verify = |claims: Value| verify_audience(&jwt(claims), resource, &client);
            for (of, [_, _, audience, _]) in DRATA.iter().enumerate() {
                let taken = verify(json!({ "aud": audience, "iss": client.issuer }));
                assert_eq!(taken.is_ok(), at == of, "{audience} at {resource}");
                if let Err(why) = taken {
                    assert!(why.contains("audience") && why.ends_with(": refused"), "{why}");
                }
            }
            let [_, _, audience, pin] = DRATA[at];
            // Another spelling of it, and one of a list.
            for aud in [json!(format!("{audience}/")), json!(format!("{audience}:443")), json!(audience.to_uppercase().replace("HTTPS", "https")), json!([audience, "https://other.example.com/userinfo"])] {
                assert_eq!(verify(json!({ "aud": aud, "iss": client.issuer })), Ok(()), "{aud}");
            }
            // Another path, port, host, or a list with what is no string.
            for aud in [json!(format!("{audience}/mcp")), json!(format!("{audience}:8443")), json!("https://api.drata.com"), json!("https://drata.com"), json!("https://mcp-us.drata.com.evil.example.com"), json!([audience, 7]), json!("mcp-us.drata.com"), json!("*")] {
                assert!(verify(json!({ "aud": aud, "iss": client.issuer })).is_err(), "{aud}");
            }
            // Another issuer's, the vendor's own behind the proxy too where
            // no pair pins it, or none said.
            for iss in [json!(pin), json!(resource), json!(format!("{resource}/auth0-proxy/")), json!("https://evil.example.com"), json!(""), json!(null), json!([client.issuer])] {
                assert!(verify(json!({ "aud": audience, "iss": iss })).is_err(), "{iss}");
            }
            assert!(verify(json!({ "aud": audience })).is_err(), "no iss");
            // Unlisted, and never by the check that is given no pairs.
            let claims = json!({ "aud": audience, "iss": client.issuer });
            assert!(verify_audience(&jwt(claims.clone()), resource, &TokenClient { sibling_audiences: vec![], ..client.clone() }).is_err());
            assert!(verify_token_audience(&jwt(claims.clone()), resource, &client.issuer, &[audience.to_owned()], true, true, true, true).is_err(), "token_audiences never takes a sibling");
            // A server at another path of the host is another server.
            assert!(verify_audience(&jwt(claims), &format!("{resource}/other"), &client).is_err());
            // The server's own address still counts, whatever `iss` says.
            assert_eq!(verify(json!({ "aud": resource, "iss": "https://evil.example.com" })), Ok(()));
        }
        assert!(format!("{:?}", drata_client(0, false)).contains("mcp-us.drata.com"));
    }

    /// A pinned issuer, in every region at every other's server, in every
    /// other's token, and from every other's token endpoint.
    #[test]
    fn a_pinned_issuer_counts_only_on_the_token_endpoints_origin_for_its_own_region() {
        for (at, [resource, token_endpoint, audience, pin]) in DRATA.into_iter().enumerate() {
            for [_, from, ..] in DRATA {
                let client = TokenClient { token_endpoint: from.into(), ..drata_client(at, true) };
                for [_, _, aud, _] in DRATA {
                    for (by, [_, _, _, iss]) in DRATA.iter().enumerate() {
                        let ours = from == token_endpoint && at == by && aud == audience;
                        assert_eq!(verify_audience(&jwt(json!({ "aud": aud, "iss": iss })), resource, &client).is_ok(), ours, "{aud} by {iss} at {resource}, from {from}");
                    }
                    // Nor another region's proxy.
                    for (by, [other, ..]) in DRATA.iter().enumerate().filter(|(by, _)| *by != at) {
                        assert!(verify_audience(&jwt(json!({ "aud": aud, "iss": drata_issuer(other) })), resource, &client).is_err(), "{aud} by the proxy of {by} at {resource}");
                    }
                }
            }
            let client = drata_client(at, true);
            let verify = |client: &TokenClient, claims: Value| verify_audience(&jwt(claims), resource, client);
            // The discovered issuer still counts beside the pin.
            assert_eq!(verify(&client, json!({ "aud": audience, "iss": client.issuer })), Ok(()));
            // Byte for byte: no other spelling of it, and never none.
            let host = pin.trim_start_matches("https://").trim_end_matches('/');
            for iss in [
                json!(format!("https://{host}")),
                json!(format!("https://{host}//")),
                json!(format!("https://{host}/x")),
                json!(format!("https://{host}:443/")),
                json!(format!("https://{}/", host.to_uppercase())),
                json!(format!("http://{host}/")),
                json!(format!("https://{host}/?x=1")),
                json!(format!("https://{host}.evil.example.com/")),
                json!(format!("https://evil.{host}/")),
                json!("https://auth0.com/"),
                json!("https://other-tenant.us.auth0.com/"),
                json!(format!(" {pin}")),
                json!([pin]),
                json!(""),
                json!(null),
            ] {
                assert!(verify(&client, json!({ "aud": audience, "iss": iss })).is_err(), "{iss}");
            }
            assert!(verify(&client, json!({ "aud": audience })).is_err(), "no iss");
            // The token endpoint elsewhere: another host, port or scheme, or
            // one that does not read.
            for elsewhere in ["https://evil.example.com/oauth/token".to_owned(), format!("https://{host}:8443/oauth/token"), format!("http://{host}/oauth/token"), format!("https://u@{host}/oauth/token"), format!("{resource}/auth0-proxy/token"), String::new()] {
                let moved = TokenClient { token_endpoint: elsewhere.clone(), ..client.clone() };
                assert!(verify(&moved, json!({ "aud": audience, "iss": pin })).is_err(), "{elsewhere}");
            }
            // A pin that is no address written out whole never counts, the
            // token's own `iss` though it is.
            for bad in ["https://*.us.auth0.com/", "https://{region}.auth0.com/", "https://drata-prod.us.auth0.com/?x=1", ""] {
                let pinned = TokenClient { sibling_audiences: vec![sibling(resource, audience, Some(bad))], ..client.clone() };
                assert!(verify(&pinned, json!({ "aud": audience, "iss": bad })).is_err(), "{bad:?}");
            }
            // It widens no other rule: a name, the root of the server's own
            // origin and a UUID still need the discovered issuer.
            let mcp = format!("{resource}/mcp");
            let listed = TokenClient { issuer: "https://auth.drata.com".into(), token_audiences: vec![ELEVEN_AUDIENCE.into(), resource.into(), "ari:cloud:rovo::site/{uuid}".into()], sibling_audiences: vec![sibling(&mcp, audience, Some(pin))], ..client.clone() };
            for aud in [ELEVEN_AUDIENCE.to_owned(), resource.to_owned(), site("rovo")] {
                let by = |iss: &str| verify_audience(&jwt(json!({ "aud": aud, "iss": iss })), &mcp, &listed);
                assert_eq!(by(&listed.issuer), Ok(()), "{aud}");
                assert!(by(pin).is_err(), "{aud}");
            }
            assert_eq!(verify_audience(&jwt(json!({ "aud": audience, "iss": pin })), &mcp, &listed), Ok(()));
            // An audience beside the server alone, and not beside the
            // discovered issuer too, never counts, whatever is pinned.
            let elsewhere = TokenClient { issuer: token_endpoint.replace("/oauth/token", ""), ..client.clone() };
            assert!(verify(&elsewhere, json!({ "aud": audience, "iss": pin })).is_err(), "the discovered issuer is on another domain");
        }
    }

    /// A sibling host: another under one registrable domain, by the Public
    /// Suffix List, on the same port, and a DNS name however it is written.
    #[test]
    fn a_sibling_host_is_another_dns_name_under_one_registrable_domain() {
        for (a, b) in [
            ("https://mcp-us.drata.com", "https://mcp.drata.com"),
            ("https://mcp-us.drata.com", "https://drata.com"),
            ("https://a.b.drata.com/x", "https://mcp.drata.com/y"),
            ("https://MCP-US.Drata.com", "https://mcp.drata.com:443"),
            ("https://mcp-us.drata.com:8443", "https://mcp.drata.com:8443"),
            ("https://a.example.co.uk", "https://b.example.co.uk"),
            ("https://a.b\u{fc}cher.example", "https://b.xn--bcher-kva.example"),
            ("https://x.me.github.io", "https://y.me.github.io"),
        ] {
            // `.example` is no suffix the list knows.
            let known = !a.contains("example") || a.contains("co.uk");
            assert_eq!((on_sibling_host(a, b), on_sibling_host(b, a)), (known, known), "{a} {b}");
        }
        assert!(on_sibling_host("https://a.b\u{fc}cher.de", "https://b.xn--bcher-kva.de"), "one host's two spellings are one domain");
        for (a, b) in [
            // The same host, however it is written.
            ("https://mcp.drata.com", "https://mcp.drata.com/mcp"),
            ("https://MCP.drata.com", "https://mcp.drata.com"),
            ("https://b\u{fc}cher.de", "https://xn--bcher-kva.de"),
            // Another port, scheme, or a user.
            ("https://mcp-us.drata.com:8443", "https://mcp.drata.com"),
            ("http://mcp-us.drata.com", "https://mcp.drata.com"),
            ("https://u@mcp-us.drata.com", "https://mcp.drata.com"),
            // Another domain, or two people's under one suffix.
            ("https://mcp-us.drata.com.evil.com", "https://mcp.drata.com"),
            ("https://notdrata.com", "https://drata.com"),
            ("https://a.co.uk", "https://b.co.uk"),
            ("https://a.github.io", "https://b.github.io"),
            // A suffix no list knows, and a bare one.
            ("https://a.corp.internal", "https://b.corp.internal"),
            ("https://co.uk", "https://a.co.uk"),
            ("https://localhost", "https://a.localhost"),
            // An IP address has no domain, in any of its forms.
            ("https://10.0.0.1", "https://10.0.0.2"),
            ("https://93.184.216.34", "https://94.184.216.34"),
            ("https://1.93.184.216", "https://2.93.184.216"),
            ("https://127.1", "https://127.2"),
            ("https://0x7f.1", "https://0x7f.2"),
            ("https://[2606:2800:220:1::1]", "https://[2606:2800:220:1::2]"),
            ("https://93.184.216.34", "https://mcp.drata.com"),
            // A dot at the end, an empty label, or no host.
            ("https://mcp-us.drata.com.", "https://mcp.drata.com"),
            ("https://mcp-us..drata.com", "https://mcp.drata.com"),
            ("https://", "https://mcp.drata.com"),
            ("", ""),
        ] {
            assert!(!on_sibling_host(a, b) && !on_sibling_host(b, a), "{a} {b}");
        }
        // Each of a pair's three hosts is held to it: an audience beside one
        // of the server and the issuer alone never counts.
        let at = |resource: &str, issuer: &str, audience: &str| sibling_audiences(resource, issuer, Some(issuer), "https://auth.example.com/token", &[sibling(resource, audience, None)]);
        assert_eq!(at("https://mcp.drata.com", "https://auth.drata.com", "https://MCP-US.drata.com:443"), ["https://mcp-us.drata.com/"]);
        assert!(at("https://mcp.drata.com", "https://auth.vendor.com", "https://mcp-us.drata.com").is_empty());
        assert!(at("https://mcp.vendor.com", "https://auth.drata.com", "https://mcp-us.drata.com").is_empty());
        assert!(at("https://mcp.drata.com", "https://auth.drata.com", "https://auth.drata.com").is_empty(), "the issuer's own host is no sibling of it");
        for never in ["https://mcp-us.drata.com?x=1", "https://*.drata.com", "https://{region}.drata.com", "mcp-us.drata.com", "http://mcp-us.drata.com", ""] {
            assert!(at("https://mcp.drata.com", "https://auth.drata.com", never).is_empty(), "{never:?}");
        }
    }

    /// Drata's sign-in at its token endpoint: the region's audience is taken
    /// at the exchange and at every refresh, from the sign-in as kept, and
    /// another region's or another issuer's token is refused at both.
    #[test]
    fn sibling_audiences_are_taken_at_the_exchange_and_at_every_refresh() {
        let answer = |claims: Value| json!({ "access_token": jwt(claims), "refresh_token": "r2", "token_type": "Bearer", "expires_in": 3600 }).to_string();
        for (at, [resource, token_endpoint, audience, pin]) in DRATA.into_iter().enumerate() {
            let client = drata_client(at, true);
            let exchange = |mock: &Mock, client: &TokenClient| block(exchange_code(mock, client, "c", "v", "http://127.0.0.1:51180/", resource));
            let kept = RemoteMcpTokens {
                issuer: client.issuer.clone(),
                token_endpoint: token_endpoint.into(),
                client_id: client.client_id.clone(),
                allow_issuer_subdomain_audiences: true,
                allow_named_audiences: true,
                allow_resource_origin_audiences: true,
                allow_uuid_audiences: true,
                sibling_audiences: client.sibling_audiences.clone(),
                ..kept_for(resource)
            };
            // As the key store gives it back.
            let kept: RemoteMcpTokens = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
            assert_eq!(kept.client(), client);
            // A sign-in kept before the list was there reads as having none,
            // and says nothing of it when written.
            let mut before = serde_json::to_value(&kept).unwrap();
            assert!(before.as_object_mut().unwrap().remove("sibling_audiences").is_some());
            let before: RemoteMcpTokens = serde_json::from_value(before).unwrap();
            assert!(before.sibling_audiences.is_empty());
            assert!(!serde_json::to_string(&before).unwrap().contains("sibling_audiences"));

            for iss in [pin.to_owned(), client.issuer.clone()] {
                let mock = Mock::default().on("POST", token_endpoint, 200, &[], &answer(json!({ "aud": [audience, format!("{pin}userinfo")], "iss": iss })));
                assert!(exchange(&mock, &client).is_ok(), "{iss}");
                assert!(exchange(&mock, &TokenClient { sibling_audiences: vec![], ..client.clone() }).unwrap_err().contains("audience"));
                let renewed = kept.renewed(block(refresh_tokens(&mock, &kept.client(), "r1", resource, &[])).unwrap(), 0);
                assert_eq!(renewed.sibling_audiences, client.sibling_audiences, "kept for the next refresh");
                assert!(block(refresh_tokens(&mock, &renewed.client(), "r2", resource, &[])).is_ok());
                assert!(block(refresh_tokens(&mock, &before.client(), "r1", resource, &[])).unwrap_err().why.contains("audience"));
            }

            let next = DRATA[(at + 1) % DRATA.len()];
            for claims in [json!({ "aud": next[2], "iss": pin }), json!({ "aud": audience, "iss": next[3] }), json!({ "aud": audience, "iss": drata_issuer(next[0]) }), json!({ "aud": audience, "iss": "https://evil.example.com" }), json!({ "aud": audience })] {
                let elsewhere = Mock::default().on("POST", token_endpoint, 200, &[], &answer(claims.clone()));
                assert!(exchange(&elsewhere, &client).unwrap_err().contains("audience"), "{claims}");
                let refused = block(refresh_tokens(&elsewhere, &kept.client(), "r1", resource, &[])).unwrap_err();
                assert!(refused.why.contains("audience") && refused.why.ends_with(": refused"), "{claims}: {}", refused.why);
                assert_eq!(refused.refresh_token.as_deref(), Some("r2"), "{claims}: the one it came with is given back to keep");
            }
        }
    }

    /// Every `sibling_audiences` entry Pill ships is for one of the
    /// manifest's own servers, on a sibling host of it, and a pinned issuer
    /// is an address written out whole. What a manifest can't say is not
    /// checked here: that the discovered issuer is beside the audience, and
    /// that a pin is on the token endpoint's origin, both held at sign-in
    /// and at every refresh ([`sibling_audiences`]).
    #[test]
    fn a_shipped_sibling_audience_is_for_one_of_its_manifests_own_servers() {
        // Each server's address, as each choice of its selects fills it in.
        let servers = |manifest: &pill_plugin::integration::IntegrationManifest| {
            let mut out: HashSet<String> = HashSet::new();
            let mut choices: Vec<std::collections::BTreeMap<String, String>> = vec![Default::default()];
            for field in &manifest.auth.fields {
                if !field.options.is_empty() {
                    choices = choices.iter().flat_map(|chosen| field.options.iter().map(move |option| chosen.iter().map(|(k, v)| (k.clone(), v.clone())).chain([(field.name.clone(), option.value.clone())]).collect())).collect();
                }
            }
            for chosen in &choices {
                for endpoint in manifest.remote_mcp_endpoints(None, chosen).unwrap_or_default() {
                    out.extend(canonical_resource(&endpoint.url));
                    // The root a server may declare for its whole origin.
                    out.extend(parse_https(&endpoint.url).map(|url| format!("{}/", url.origin())));
                }
            }
            out
        };
        let wrong = |manifest: &pill_plugin::integration::IntegrationManifest| {
            let pairs = manifest.auth.remote_mcp_oauth.as_ref().map(|spec| spec.sibling_audiences.as_slice()).unwrap_or_default();
            let servers = if pairs.is_empty() { HashSet::new() } else { servers(manifest) };
            let ok = |pair: &SiblingAudience| {
                canonical_resource(&pair.resource).is_ok_and(|resource| servers.contains(&resource))
                    && check_token_audience("sibling_audiences", &pair.audience).is_ok()
                    && on_sibling_host(&pair.audience, &pair.resource)
                    && pair.issuer.as_deref().is_none_or(|pinned| check_token_audience("sibling_audiences", pinned).is_ok())
            };
            pairs.iter().filter(|pair| !ok(pair)).cloned().collect::<Vec<_>>()
        };
        for entry in crate::integrations::catalog().iter() {
            let bad = wrong(&entry.manifest);
            assert!(bad.is_empty(), "{}: {bad:?}", entry.id);
        }
        // The check itself: Drata's list on another manifest, sound and not.
        let shaped = |pairs: Vec<SiblingAudience>| {
            let mut manifest = crate::integrations::catalog().iter().find(|entry| entry.id == "attio").unwrap().manifest.clone();
            manifest.runtime.remote_mcp_url = Some("https://mcp.drata.com".into());
            manifest.auth.remote_mcp_oauth.as_mut().unwrap().sibling_audiences = pairs;
            wrong(&manifest).len()
        };
        let [resource, _, audience, pin] = DRATA[0];
        assert_eq!(shaped(vec![sibling(resource, audience, Some(pin))]), 0);
        for bad in [sibling(DRATA[1][0], audience, None), sibling("https://mcp.drata.com/other", audience, None), sibling(resource, "https://mcp-us.example.com", None), sibling(resource, resource, None), sibling(resource, audience, Some("https://*.auth0.com/")), sibling(resource, audience, Some(""))] {
            assert_eq!(shaped(vec![bad.clone()]), 1, "{bad:?}");
        }
    }

    #[test]
    fn a_jwt_scope_claim_counts_whatever_the_answer_says() {
        let read_only = xero_read_only();
        let policy = |granted: &GrantedScope| ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &read_only, granted, &read_only);
        let claim = |scope: Value| GrantedScope::of(None, &jwt(json!({ "aud": XERO_AUDIENCE, "scope": scope })));
        // Xero adds scopes up per user and app: a write scope once granted
        // shows in the claim, list or string, and Read-only is not verified.
        for written in [json!(["offline_access", "accounting.invoices"]), json!("offline_access accounting.invoices")] {
            let granted = claim(written.clone());
            assert_eq!(granted, GrantedScope::Said("offline_access accounting.invoices".into()), "{written}");
            assert!(!policy(&granted).read_only_scopes_verified(), "{written}");
        }
        // Strictly within the read scopes: verified, either form.
        for within in [json!(["offline_access", "accounting.invoices.read", "accounting.reports.aged.read"]), json!("  offline_access   accounting.contacts.read ")] {
            assert!(policy(&claim(within.clone())).read_only_scopes_verified(), "{within}");
        }
        // A claim that can't be read verifies nothing.
        for malformed in [json!(null), json!(7), json!(true), json!({ "a": 1 }), json!([]), json!(""), json!("   "), json!(["offline_access", 2]), json!([null]), json!([""]), json!(["two words"]), json!(["a\"b"]), json!("a\\b")] {
            let granted = claim(malformed.clone());
            assert_eq!(granted, GrantedScope::Unreadable, "{malformed}");
            assert!(!policy(&granted).read_only_scopes_verified(), "{malformed}");
            assert!(!granted.within(&read_only), "{malformed}");
        }
        // The answer's own `scope` never hides the claim: both count,
        // deduplicated, answer first.
        let echoed = GrantedScope::of(Some(&json!(" accounting.invoices.read offline_access ")), &jwt(json!({ "scope": ["offline_access", "accounting.invoices"] })));
        assert_eq!(echoed, GrantedScope::Said("accounting.invoices.read offline_access accounting.invoices".into()));
        assert!(!echoed.within(&read_only), "a read answer over a write claim is not Read-only");
        assert!(!policy(&echoed).read_only_scopes_verified());
        let both_read = GrantedScope::of(Some(&json!("offline_access")), &jwt(json!({ "scope": "offline_access accounting.contacts.read" })));
        assert_eq!(both_read, GrantedScope::Said("offline_access accounting.contacts.read".into()));
        assert!(policy(&both_read).read_only_scopes_verified());
        // An answer `scope` with a claim that can't be read: unreadable.
        for malformed in [json!(7), json!(["a", 2]), json!([""]), json!([null]), json!({ "a": 1 })] {
            let granted = GrantedScope::of(Some(&json!("offline_access accounting.invoices.read")), &jwt(json!({ "scope": malformed.clone() })));
            assert_eq!(granted, GrantedScope::Unreadable, "{malformed}");
        }
        // One that names nothing hides nothing: the answer's own counts, and
        // a wider `scp` beside it still does.
        for nothing in [json!(null), json!([]), json!(""), json!("  ")] {
            let answered = |claims: Value| GrantedScope::of(Some(&json!("offline_access accounting.invoices.read")), &jwt(claims));
            let granted = answered(json!({ "scope": nothing.clone(), "scp": nothing.clone() }));
            assert_eq!(granted, GrantedScope::Said("offline_access accounting.invoices.read".into()), "{nothing}");
            assert!(granted.within_required(&read_only) && policy(&granted).read_only_scopes_verified(), "{nothing}");
            assert!(!answered(json!({ "scope": nothing.clone(), "scp": "accounting.invoices" })).within(&read_only), "{nothing}");
            // An answer that says nothing leaves it unreadable, as before.
            for silent in [None, Some(json!(null)), Some(json!(" "))] {
                assert_eq!(GrantedScope::of(silent.as_ref(), &jwt(json!({ "scope": nothing.clone() }))), GrantedScope::Unreadable, "{nothing} {silent:?}");
            }
        }
        // An answer `scope` that is not a string: unreadable, opaque token
        // or JWT alike; one of `null` or blank says nothing.
        for answer in [json!(["accounting.invoices.read"]), json!(7), json!(true), json!({ "a": 1 }), json!("a\"b")] {
            assert_eq!(GrantedScope::of(Some(&answer), "opaque-token"), GrantedScope::Unreadable, "{answer}");
            assert_eq!(GrantedScope::of(Some(&answer), &jwt(json!({ "scope": "offline_access" }))), GrantedScope::Unreadable, "{answer}");
        }
        // Neither says anything: unsaid, as before.
        assert_eq!(GrantedScope::of(None, "opaque-token"), GrantedScope::Unsaid);
        assert_eq!(GrantedScope::of(Some(&Value::Null), "opaque-token"), GrantedScope::Unsaid);
        assert_eq!(GrantedScope::of(Some(&json!("  ")), "opaque-token"), GrantedScope::Unsaid);
        assert_eq!(GrantedScope::of(None, &jwt(json!({ "aud": XERO_AUDIENCE }))), GrantedScope::Unsaid);
        assert_eq!(GrantedScope::of(Some(&Value::Null), &jwt(json!({ "aud": XERO_AUDIENCE }))), GrantedScope::Unsaid);
        // An answer alone, as before.
        assert_eq!(GrantedScope::of(Some(&json!(" a  b ")), "opaque-token"), GrantedScope::Said("a b".into()));
        assert!(policy(&GrantedScope::Unsaid).read_only_scopes_verified());
    }

    #[test]
    fn a_xero_read_only_profile_on_an_app_once_granted_writes_is_refused_every_tool() {
        let read_only = xero_read_only();
        let tools = vec![tool("list_invoices", Value::Null, Value::Null), tool("create_invoice", Value::Null, Value::Null), tool("create_contact", Value::Null, Value::Null)];
        let sign_in = |scope: Value| -> Tokens {
            // Xero's answer never says `scope`; the JWT's claim does.
            let answer = json!({ "access_token": jwt(json!({ "aud": XERO_AUDIENCE, "scope": scope })), "refresh_token": "r1", "token_type": "Bearer", "expires_in": 1800 }).to_string();
            let mock = Mock::default().on("POST", XERO_TOKEN, 200, &[], &answer);
            block(exchange_code(&mock, &xero_client(), "c", "v", "http://localhost:51122/", XERO_MCP)).unwrap()
        };
        let policy = |tokens: &Tokens| ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &read_only, &tokens.scope, &read_only);
        let widened = sign_in(json!(["offline_access", "accounting.invoices.read", "accounting.invoices", "accounting.contacts"]));
        let refused = policy(&widened);
        assert!(!refused.read_only_scopes_verified());
        assert!(names(&tools_for_model(&json!({ "tools": tools }), &refused).unwrap()).is_empty());
        for name in ["list_invoices", "create_invoice", "create_contact"] {
            assert!(authorize_tool_call(name, &tools, &refused).is_err(), "{name}");
        }
        let malformed = sign_in(json!({ "accounting.invoices.read": true }));
        assert_eq!(malformed.scope, GrantedScope::Unreadable);
        assert!(!policy(&malformed).read_only_scopes_verified());
        // An answer that echoes the Read-only request never hides a write
        // scope the token holds.
        let echo = |answer_scope: Value, claim: Value| -> Tokens {
            let answer = json!({ "access_token": jwt(json!({ "aud": XERO_AUDIENCE, "scope": claim })), "token_type": "Bearer", "scope": answer_scope }).to_string();
            let mock = Mock::default().on("POST", XERO_TOKEN, 200, &[], &answer);
            block(exchange_code(&mock, &xero_client(), "c", "v", "http://localhost:51122/", XERO_MCP)).unwrap()
        };
        let echoed = echo(json!(read_only.join(" ")), json!(["offline_access", "accounting.invoices.read", "accounting.invoices"]));
        assert!(!policy(&echoed).read_only_scopes_verified());
        assert!(names(&tools_for_model(&json!({ "tools": tools }), &policy(&echoed)).unwrap()).is_empty());
        for name in ["list_invoices", "create_invoice", "create_contact"] {
            assert!(authorize_tool_call(name, &tools, &policy(&echoed)).is_err(), "{name}");
        }
        // An answer `scope` that is not a string verifies nothing.
        let listed = echo(json!(["offline_access", "accounting.invoices.read"]), json!(["offline_access", "accounting.invoices.read"]));
        assert_eq!(listed.scope, GrantedScope::Unreadable);
        assert!(!policy(&listed).read_only_scopes_verified());
        let opaque = Mock::default().on("POST", XERO_TOKEN, 200, &[], &json!({ "access_token": "opaque-token", "token_type": "Bearer", "scope": 7 }).to_string());
        assert_eq!(block(exchange_code(&opaque, &xero_client(), "c", "v", "http://localhost:51122/", XERO_MCP)).unwrap().scope, GrantedScope::Unreadable);
        // An app never granted writes: the server holds the read grant.
        let clean = sign_in(json!(["offline_access", "accounting.invoices.read", "accounting.contacts.read"]));
        assert!(policy(&clean).read_only_scopes_verified());
        assert!(authorize_tool_call("list_invoices", &tools, &policy(&clean)).is_ok());
    }

    // ------------------------------------------ scp, require_granted_scope

    #[test]
    fn an_scp_claim_counts_with_scope_and_any_unreadable_one_fails_closed() {
        let read_only = vec!["files.read".to_owned(), "offline_access".to_owned()];
        let policy = |granted: &GrantedScope| ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &read_only, granted, &read_only);
        // Entra ID: `scp` a space-separated string; Okta: a list.
        for scp in [json!("files.read offline_access"), json!(["files.read", "offline_access"])] {
            let granted = GrantedScope::of(None, &jwt(json!({ "scp": scp.clone() })));
            assert_eq!(granted, GrantedScope::Said("files.read offline_access".into()), "{scp}");
            assert!(policy(&granted).read_only_scopes_verified(), "{scp}");
        }
        // A write scope in `scp` is counted, whatever the answer and the
        // `scope` claim say: never hidden by either.
        for scp in [json!("files.read files.write"), json!(["files.write"])] {
            let escalated = GrantedScope::of(Some(&json!("files.read")), &jwt(json!({ "scope": "files.read offline_access", "scp": scp.clone() })));
            assert!(matches!(&escalated, GrantedScope::Said(all) if all.split(' ').any(|scope| scope == "files.write")), "{scp}");
            assert!(!escalated.within(&read_only), "{scp}");
            assert!(!policy(&escalated).read_only_scopes_verified(), "{scp}");
        }
        // Answer, then `scope`, then `scp`, each deduplicated.
        let union = GrantedScope::of(Some(&json!("c a")), &jwt(json!({ "scope": ["a", "b"], "scp": "b d c" })));
        assert_eq!(union, GrantedScope::Said("c a b d".into()));
        // An `scp` that can't be read: unreadable, beside a readable answer
        // and a readable `scope` claim alike.
        for malformed in [json!(null), json!(7), json!(true), json!({ "a": 1 }), json!([]), json!(""), json!("  "), json!(["files.read", 2]), json!([null]), json!(["two words"]), json!("a\"b")] {
            assert_eq!(GrantedScope::of(None, &jwt(json!({ "scp": malformed.clone() }))), GrantedScope::Unreadable, "{malformed}");
            // Naming nothing, it hides nothing where the answer says.
            if [json!(null), json!([]), json!(""), json!("  ")].contains(&malformed) {
                continue;
            }
            let beside = GrantedScope::of(Some(&json!("files.read")), &jwt(json!({ "scope": "files.read", "scp": malformed.clone() })));
            assert_eq!(beside, GrantedScope::Unreadable, "{malformed}");
            assert!(!policy(&beside).read_only_scopes_verified(), "{malformed}");
        }
        // An unreadable `scope` with a readable `scp`: unreadable too.
        assert_eq!(GrantedScope::of(None, &jwt(json!({ "scope": null, "scp": "files.read" }))), GrantedScope::Unreadable);
        // The answer alone keeps its leniency: `null` says nothing.
        assert_eq!(GrantedScope::of(Some(&Value::Null), &jwt(json!({ "scp": "files.read" }))), GrantedScope::Said("files.read".into()));
        // Read at the token endpoint too.
        let answer = json!({ "access_token": jwt(json!({ "aud": XERO_AUDIENCE, "scp": "offline_access accounting.invoices" })), "token_type": "Bearer" }).to_string();
        let mock = Mock::default().on("POST", XERO_TOKEN, 200, &[], &answer);
        let tokens = block(exchange_code(&mock, &xero_client(), "c", "v", "http://localhost:51122/", XERO_MCP)).unwrap();
        assert_eq!(tokens.scope, GrantedScope::Said("offline_access accounting.invoices".into()));
        assert!(!ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &xero_read_only(), &tokens.scope, &xero_read_only()).read_only_scopes_verified());
    }

    #[test]
    fn a_large_grant_is_deduplicated_in_order_in_one_pass() {
        let many: Vec<String> = (0..20_000).map(|i| format!("s{i}")).collect();
        // Every scope named three times over: once per source.
        let answer = json!(many.join(" "));
        let reversed: Vec<String> = many.iter().rev().cloned().collect();
        let token = jwt(json!({ "scope": reversed, "scp": many.join(" ") }));
        let granted = GrantedScope::of(Some(&answer), &token);
        assert_eq!(granted, GrantedScope::Said(many.join(" ")));
        assert!(granted.within(&many));
        assert!(granted.within_required(&many));
        assert!(!granted.within(&many[1..]));
        // A new scope last, in `scp` alone: kept, after the rest.
        let wider = GrantedScope::of(Some(&answer), &jwt(json!({ "scope": many.clone(), "scp": "extra" })));
        assert_eq!(wider, GrantedScope::Said(format!("{} extra", many.join(" "))));
        assert!(!wider.within(&many));
        assert!(granted_within(Some(&many.join(" ")), &many));
        assert!(!granted_within(Some("s0 nope"), &many));
        assert!(granted_within(None, &[]));
        assert!(!granted_within(Some("a"), &[]));
    }

    #[test]
    fn require_granted_scope_fails_closed_where_nothing_was_said() {
        let read_only = xero_read_only();
        let asked = vec!["offline_access".to_owned(), "accounting.invoices.read".to_owned()];
        let strict = |granted: &GrantedScope| ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &asked, granted, &read_only, true);
        let lenient = |granted: &GrantedScope| ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &asked, granted, &read_only, false);
        let within = GrantedScope::Said("offline_access accounting.invoices.read".into());
        let wider = GrantedScope::Said("offline_access accounting.invoices".into());
        for granted in [GrantedScope::Unsaid, within.clone(), wider.clone(), GrantedScope::Unreadable] {
            // `new` is the lenient one, unchanged.
            assert_eq!(ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &asked, &granted, &read_only), lenient(&granted), "{granted:?}");
            assert_eq!(granted.within_required(&asked), granted.within(&asked) && granted != GrantedScope::Unsaid, "{granted:?}");
        }
        assert!(lenient(&GrantedScope::Unsaid).read_only_scopes_verified());
        assert!(!strict(&GrantedScope::Unsaid).read_only_scopes_verified());
        assert!(strict(&within).read_only_scopes_verified());
        assert!(!strict(&wider).read_only_scopes_verified());
        assert!(!strict(&GrantedScope::Unreadable).read_only_scopes_verified());
        // Never a Read-only grant from scopes not all read ones, required
        // or not.
        let standard = vec!["accounting.invoices".to_owned()];
        assert!(!ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, ReadOnlyEnforcement::Both, &standard, &GrantedScope::Said("accounting.invoices".into()), &read_only, true).read_only_scopes_verified());
        // A silent opaque token and a claimless JWT, from the token
        // endpoint: verified only where not required.
        let tools = vec![tool("list_invoices", json!({ "readOnlyHint": true }), Value::Null), tool("create_invoice", Value::Null, Value::Null)];
        for access_token in ["opaque-token".to_owned(), jwt(json!({ "aud": XERO_AUDIENCE }))] {
            let answer = json!({ "access_token": access_token, "token_type": "Bearer" }).to_string();
            let mock = Mock::default().on("POST", XERO_TOKEN, 200, &[], &answer);
            let tokens = block(exchange_code(&mock, &xero_client(), "c", "v", "http://localhost:51122/", XERO_MCP)).unwrap();
            assert_eq!(tokens.scope, GrantedScope::Unsaid);
            assert!(lenient(&tokens.scope).read_only_scopes_verified());
            let refused = strict(&tokens.scope);
            assert!(!refused.read_only_scopes_verified());
            assert!(names(&tools_for_model(&json!({ "tools": tools }), &refused).unwrap()).is_empty());
            assert!(authorize_tool_call("list_invoices", &tools, &refused).is_err());
            // Under `both`, the annotations alone never stand in for it.
            let both = ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, ReadOnlyEnforcement::Both, &asked, &tokens.scope, &read_only, true);
            assert!(authorize_tool_call("list_invoices", &tools, &both).is_err());
        }
        // A Standard grant is not touched by it.
        assert!(ToolPolicy::new_with_scope_requirement(CapabilityTier::Standard, ReadOnlyEnforcement::OauthScopes, &asked, &GrantedScope::Unsaid, &read_only, true).allows(&tools[1]));
    }

    #[test]
    fn a_token_client_is_made_from_one_discovered_server() {
        let server = xero_server();
        let audiences = vec![XERO_AUDIENCE.to_owned()];
        let made = TokenClient::from_authorization_server(&server, "91E5715B1199038080D6D0296EBC1648", None, TokenEndpointAuthMethod::None, audiences.clone(), false, false, false, false);
        assert_eq!(made, xero_client());
        assert_eq!((made.token_endpoint.as_str(), made.issuer.as_str()), (server.token_endpoint.as_str(), server.issuer.as_str()));
        // The member's own PKCE app, as planned: no secret, even one held.
        let byo = RemoteMcpOauthClient { registration: RemoteMcpClientRegistration::ByoClient, client_id: Some("xero-app".into()), client_secret: Some("s3cr3t".into()), token_endpoint_auth_method: Some(TokenEndpointAuthMethod::None), ..client() };
        let plan = plan_client(&byo, &server).unwrap();
        let from_plan = TokenClient::from_plan(&server, &plan, audiences.clone(), false, false, false, false).unwrap();
        assert_eq!(from_plan, TokenClient { client_id: "xero-app".into(), ..xero_client() });
        // A secret client keeps its secret, sent as negotiated.
        let secret = RemoteMcpOauthClient { token_endpoint_auth_method: None, ..byo.clone() };
        let plan = plan_client(&secret, &server).unwrap();
        let from_plan = TokenClient::from_plan(&server, &plan, vec![], false, false, false, false).unwrap();
        assert_eq!((from_plan.method, from_plan.client_secret.as_deref()), (TokenEndpointAuthMethod::ClientSecretBasic, Some("s3cr3t")));
        assert!(!format!("{from_plan:?}").contains("s3cr3t"));
        // A plan that says `none` never carries a secret through.
        let odd = ClientPlan::Byo { client_id: "x".into(), client_secret: Some("s3cr3t".into()), method: TokenEndpointAuthMethod::None };
        assert_eq!(TokenClient::from_plan(&server, &odd, vec![], false, false, false, false).unwrap().client_secret, None);
        // A CIMD client: public, its address the id.
        let cimd = ClientPlan::Cimd { client_id: "https://pill.dev/oauth/client.json".into() };
        let from_cimd = TokenClient::from_plan(&server, &cimd, audiences.clone(), false, false, false, false).unwrap();
        assert_eq!(from_cimd, TokenClient { client_id: "https://pill.dev/oauth/client.json".into(), ..xero_client() });
        // Dynamic registration: register first.
        let dcr = ClientPlan::Dcr { registration_endpoint: "https://identity.xero.com/connect/register".into() };
        assert!(TokenClient::from_plan(&server, &dcr, vec![], false, false, false, false).unwrap_err().contains("register"));
        // It signs in at the discovered endpoint, its audience checked
        // against the discovered issuer.
        let answer = json!({ "access_token": jwt(json!({ "aud": XERO_AUDIENCE, "scope": "offline_access" })), "token_type": "Bearer" }).to_string();
        let mock = Mock::default().on("POST", XERO_TOKEN, 200, &[], &answer);
        assert!(block(exchange_code(&mock, &made, "c", "v", "http://localhost:51122/", XERO_MCP)).is_ok());
        let elsewhere = AuthorizationServer { issuer: "https://evil.example.com".into(), ..server.clone() };
        let wrong_issuer = TokenClient::from_authorization_server(&elsewhere, "c", None, TokenEndpointAuthMethod::None, audiences, false, false, false, false);
        assert!(block(exchange_code(&mock, &wrong_issuer, "c", "v", "http://localhost:51122/", XERO_MCP)).unwrap_err().contains("audience"));
    }

    #[test]
    fn a_refresh_that_widens_the_grant_makes_the_policy_again() {
        let read_only = xero_read_only();
        let tools = vec![tool("list_invoices", json!({ "readOnlyHint": true }), Value::Null), tool("create_invoice", Value::Null, Value::Null)];
        let policy = |tokens: &Tokens| ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, ReadOnlyEnforcement::Both, &read_only, &tokens.scope, &read_only, true);
        let signed_in = {
            let answer = json!({ "access_token": jwt(json!({ "aud": XERO_AUDIENCE, "scope": ["offline_access", "accounting.invoices.read"] })), "refresh_token": "r1", "token_type": "Bearer" }).to_string();
            let mock = Mock::default().on("POST", XERO_TOKEN, 200, &[], &answer);
            block(exchange_code(&mock, &xero_client(), "c", "v", "http://localhost:51122/", XERO_MCP)).unwrap()
        };
        let first = policy(&signed_in);
        assert!(first.read_only_scopes_verified());
        assert!(authorize_tool_call("list_invoices", &tools, &first).is_ok());
        // The app is granted writes later: each refresh's token is what
        // the policy is made from, by `scope` or by `scp`.
        for claims in [json!({ "aud": XERO_AUDIENCE, "scope": ["offline_access", "accounting.invoices.read", "accounting.invoices"] }), json!({ "aud": XERO_AUDIENCE, "scope": "offline_access", "scp": "accounting.invoices" }), json!({ "aud": XERO_AUDIENCE, "scp": 7 })] {
            let answer = json!({ "access_token": jwt(claims.clone()), "refresh_token": "r2", "token_type": "Bearer", "scope": "offline_access accounting.invoices.read" }).to_string();
            let mock = Mock::default().on("POST", XERO_TOKEN, 200, &[], &answer);
            let refreshed = block(refresh_tokens(&mock, &xero_client(), "r1", XERO_MCP, &read_only)).unwrap();
            let body = String::from_utf8(mock.seen()[0].body.clone()).unwrap();
            assert!(body.contains("grant_type=refresh_token") && body.contains("refresh_token=r1"), "{body}");
            let again = policy(&refreshed);
            assert!(!again.read_only_scopes_verified(), "{claims}");
            assert!(names(&tools_for_model(&json!({ "tools": tools }), &again).unwrap()).is_empty(), "{claims}");
            for name in ["list_invoices", "create_invoice"] {
                assert!(authorize_tool_call(name, &tools, &again).is_err(), "{claims} {name}");
            }
            // The sign-in's own policy would still let a read through: it
            // must never be kept past a refresh.
            assert!(authorize_tool_call("list_invoices", &tools, &first).is_ok());
        }
    }

    /// An event stream's data, each event whole: CRLF and LF lines alike,
    /// several `data:` lines joined by line breaks, comments and other
    /// fields passed over, an event past its cap dropped whole and the next
    /// read again.
    #[test]
    fn an_event_streams_data_is_read_whole_and_held_to_its_cap() {
        let body = ": a comment\r\nevent: message\r\nid: 1\r\ndata: {\"a\":\r\ndata: 1}\r\n\r\nretry: 10\ndata:{\"b\":2}\n\n";
        assert_eq!(sse_data(body.as_bytes(), 1024), vec!["{\"a\":\n1}".to_owned(), "{\"b\":2}".to_owned()]);
        let long = format!("data: {}\n\ndata: short\n\n", "x".repeat(100));
        assert_eq!(sse_data(long.as_bytes(), 16), vec!["short".to_owned()], "the oversize event dropped whole, the next kept");
        assert_eq!(sse_data(b"data: last-without-blank", 64), vec!["last-without-blank".to_owned()], "an event ended by the stream");
        assert!(sse_data(b": only a comment\n\n", 64).is_empty());
    }

    /// An event stream read piece by piece gives the events read whole:
    /// a line split between pieces is put back together, and a line past
    /// every event's bound is passed over to its end.
    #[test]
    fn an_event_stream_read_piece_by_piece_is_read_as_whole() {
        let body = b": hi\r\ndata: {\"a\":\r\ndata: 1}\r\n\r\ndata:{\"b\":2}\n\ndata: tail";
        let whole = sse_data(body, 1024);
        for size in 1..body.len() {
            let mut reader = SseReader::new(1024);
            let mut events = Vec::new();
            for piece in body.chunks(size) {
                events.extend(reader.push(piece));
            }
            events.extend(reader.finish());
            assert_eq!(events, whole, "pieces of {size}");
        }
        let mut reader = SseReader::new(16);
        let mut events = reader.push(format!("data: {}", "x".repeat(40)).as_bytes());
        events.extend(reader.push(b"data: not-a-new-line\n\ndata: next\n\n"));
        assert_eq!(events, vec!["next".to_owned()], "the long line passed over whole, its event dropped");
    }

    /// A bundle's other servers are each held to the sign-in found at its
    /// first: one that names another authorization server, or no metadata,
    /// stops the sign-in; each one's own `resource` is kept.
    #[test]
    fn a_bundles_servers_must_sign_in_where_its_first_does() {
        let first = block(discover(&run_cloud(), "https://mcp.run.cloud/mcp", anywhere())).unwrap();
        let same = Mock::default().json("https://drive.run.cloud/.well-known/oauth-protected-resource/mcp", json!({ "resource": "https://drive.run.cloud/mcp", "authorization_servers": ["https://API.run.cloud/api/auth"] }));
        assert_eq!(block(discover_bundle(&same, &first, &["https://drive.run.cloud/mcp".to_owned()])).unwrap(), vec!["https://drive.run.cloud/mcp".to_owned()]);
        // The issuer is matched as RFC 8414 compares it: its path exactly.
        let slashed = Mock::default().json("https://drive.run.cloud/.well-known/oauth-protected-resource/mcp", json!({ "resource": "https://drive.run.cloud/mcp", "authorization_servers": ["https://api.run.cloud/api/auth/"] }));
        assert!(block(discover_bundle(&slashed, &first, &["https://drive.run.cloud/mcp".to_owned()])).is_err(), "another path is another issuer");
        let elsewhere = Mock::default().json("https://drive.run.cloud/.well-known/oauth-protected-resource/mcp", json!({ "resource": "https://drive.run.cloud/mcp", "authorization_servers": ["https://auth.attacker.example"] }));
        assert!(block(discover_bundle(&elsewhere, &first, &["https://drive.run.cloud/mcp".to_owned()])).unwrap_err().contains("signs in elsewhere"));
        let mismatched = Mock::default().json("https://drive.run.cloud/.well-known/oauth-protected-resource/mcp", json!({ "resource": "https://other.run.cloud/mcp", "authorization_servers": ["https://api.run.cloud/api/auth"] }));
        assert!(block(discover_bundle(&mismatched, &first, &["https://drive.run.cloud/mcp".to_owned()])).is_err(), "its resource is its own address");
        assert!(block(discover_bundle(&Mock::default(), &first, &["https://drive.run.cloud/mcp".to_owned()])).is_err(), "no metadata, no sign-in");
        assert!(block(discover_bundle(&Mock::default(), &first, &["https://127.0.0.1/mcp".to_owned()])).is_err());
        let tokens = RemoteMcpTokens { bundle_resources: vec!["https://drive.run.cloud/mcp".into()], ..kept_for("https://mcp.run.cloud/mcp") };
        assert!(tokens.signed_in_for("https://mcp.run.cloud/mcp") && tokens.signed_in_for("https://drive.run.cloud/mcp"));
        assert!(!tokens.signed_in_for("https://mail.run.cloud/mcp"), "a server the sign-in was not made for");
    }

    fn kept_for(resource: &str) -> RemoteMcpTokens {
        RemoteMcpTokens {
            access_token: "at".into(),
            refresh_token: None,
            expires_at_ms: None,
            token_type: "Bearer".into(),
            granted_scope: KeptGrant::Unsaid,
            signed_in_scopes: Vec::new(),
            issuer: String::new(),
            token_endpoint: String::new(),
            revocation_endpoint: None,
            client_id: String::new(),
            client_secret: None,
            auth_method: TokenEndpointAuthMethod::None,
            resource: resource.into(),
            token_audiences: Vec::new(),
            allow_issuer_subdomain_audiences: false,
            allow_named_audiences: false,
            allow_resource_origin_audiences: false,
            allow_uuid_audiences: false,
            sibling_audiences: Vec::new(),
            registered_redirect: None,
            registered_scopes: Vec::new(),
            bundle_resources: Vec::new(),
            confidential: None,
        }
    }

    struct Declines;

    impl ServerRequests for Declines {
        fn answers(&self, request: &Value) -> bool {
            request["method"] == "elicitation/create"
        }

        fn answer<'a>(&'a self, request: &'a Value) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
            Box::pin(async move { json!({ "jsonrpc": "2.0", "id": request["id"], "result": { "action": "decline" } }) })
        }
    }

    /// A server's own request on a call's stream is answered as it comes,
    /// in the call's session, and never passed on; other messages are; a
    /// JSON answer reads as `mcp_post` reads it.
    #[test]
    fn a_servers_request_on_its_stream_is_answered_as_it_comes() {
        const AT: &str = "https://mcp.example.com/mcp";
        let elicit = json!({ "jsonrpc": "2.0", "id": "e1", "method": "elicitation/create", "params": { "message": "Send?" } });
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": {} });
        let answer = json!({ "jsonrpc": "2.0", "id": 5, "result": { "ok": true } });
        let mock = Mock::default().on("POST", AT, 200, &[("content-type", "text/event-stream"), ("mcp-session-id", "srv-9")], &format!("data: {elicit}\n\ndata: {note}\n\ndata: {answer}\n\n"));
        let call = json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "send" } });
        let posted = block(mcp_post_answering(&mock, AT, Some(McpAuth::bearer("at-1")), &BTreeMap::new(), Some("srv-9"), None, &call, 1024 * 1024, &Declines)).unwrap();
        assert_eq!(posted.answers, vec![answer]);
        assert_eq!(posted.notices, vec![note], "the request answered here is never passed on");
        let seen = mock.seen();
        assert_eq!(seen.len(), 2, "the call, then the answer to its server's request");
        let reply: Value = serde_json::from_slice(&seen[1].body).unwrap();
        assert_eq!((reply["id"].as_str(), reply["result"]["action"].as_str(), seen[1].header("mcp-session-id")), (Some("e1"), Some("decline"), Some("srv-9")));
        let plain = Mock::default().on("POST", AT, 200, &[("content-type", "application/json")], &json!({ "jsonrpc": "2.0", "id": 5, "result": {} }).to_string());
        assert_eq!(block(mcp_post_answering(&plain, AT, None, &BTreeMap::new(), None, None, &call, 1024, &Declines)).unwrap().answers.len(), 1);
        let big = Mock::default().on("POST", AT, 200, &[("content-type", "application/json")], &"x".repeat(2048));
        assert!(block(mcp_post_answering(&big, AT, None, &BTreeMap::new(), None, None, &call, 1024, &Declines)).is_err(), "held to its bound");
    }

    /// A [`Transport`] that answers from a queue, in order, and keeps
    /// every request it was sent.
    #[derive(Default)]
    struct Queued {
        answers: Mutex<std::collections::VecDeque<HttpResponse>>,
        seen: Mutex<Vec<HttpRequest>>,
    }

    impl Queued {
        fn then(self, status: u16, headers: &[(&str, &str)], body: &str) -> Queued {
            let response = HttpResponse { status, headers: headers.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(), body: body.as_bytes().to_vec() };
            self.answers.lock().unwrap().push_back(response);
            self
        }
    }

    impl Transport for Queued {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            self.seen.lock().unwrap().push(request);
            self.answers.lock().unwrap().pop_front().ok_or_else(|| "nothing queued".to_owned())
        }
    }

    /// Declines every elicitation, and gives the bearer a refreshed sign-in
    /// would: `fresh` before an answer goes, `renewed` once `fresh` is
    /// refused. Says what it was asked.
    struct Renews {
        asked: Mutex<Vec<Option<String>>>,
    }

    impl ServerRequests for Renews {
        fn answers(&self, request: &Value) -> bool {
            request["method"] == "elicitation/create"
        }

        fn answer<'a>(&'a self, request: &'a Value) -> Pin<Box<dyn Future<Output = Value> + Send + 'a>> {
            Box::pin(async move { json!({ "jsonrpc": "2.0", "id": request["id"], "result": { "action": "decline" } }) })
        }

        fn bearer<'a>(&'a self, refused: Option<&'a str>) -> Pin<Box<dyn Future<Output = Option<String>> + Send + 'a>> {
            self.asked.lock().unwrap().push(refused.map(str::to_owned));
            Box::pin(std::future::ready(Some(if refused.is_some() { "at-renewed" } else { "at-fresh" }.to_owned())))
        }
    }

    /// An elicitation's answer goes under a sign-in fresh as it goes (the
    /// owner may have taken long enough for the call's own to run out),
    /// and, refused (`401`), under a renewed one once more (Step 3 P2-2).
    #[test]
    fn an_elicitations_answer_goes_under_a_fresh_sign_in_renewed_once_if_refused() {
        const AT: &str = "https://mcp.example.com/mcp";
        let elicit = json!({ "jsonrpc": "2.0", "id": "e1", "method": "elicitation/create", "params": { "message": "Send?" } });
        let answer = json!({ "jsonrpc": "2.0", "id": 5, "result": { "ok": true } });
        let queued = Queued::default()
            .then(200, &[("content-type", "text/event-stream"), ("mcp-session-id", "srv-9")], &format!("data: {elicit}\n\ndata: {answer}\n\n"))
            .then(401, &[], "")
            .then(202, &[], "");
        let requests = Renews { asked: Mutex::default() };
        let call = json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "send" } });
        let posted = block(mcp_post_answering(&queued, AT, Some(McpAuth::bearer("at-stale")), &fixed(), Some("srv-9"), None, &call, 1024 * 1024, &requests)).unwrap();
        assert_eq!(posted.answers, vec![answer]);
        let seen = queued.seen.lock().unwrap().clone();
        let bearers: Vec<Option<&str>> = seen.iter().map(|request| request.header("authorization")).collect();
        assert_eq!(bearers, vec![Some("Bearer at-stale"), Some("Bearer at-fresh"), Some("Bearer at-renewed")], "the call under its own; the answer fresh, then renewed");
        assert_eq!(*requests.asked.lock().unwrap(), vec![None, Some("at-fresh".to_owned())], "renewed for the very one refused");
        assert!(seen[1..].iter().all(|request| request.body == seen[1].body && request.header("mcp-session-id") == Some("srv-9")), "the same answer, in the call's session");
        assert!(seen.len() == 3 && seen.iter().all(|request| request.header("x-split-writes") == Some("true")), "the call, its answer and the answer sent again each carry the fixed header");
        // Taken at once: never asked to renew.
        let taken = Queued::default().then(200, &[("content-type", "text/event-stream")], &format!("data: {elicit}\n\ndata: {}\n\n", json!({ "jsonrpc": "2.0", "id": 5, "result": {} }))).then(202, &[], "");
        let requests = Renews { asked: Mutex::default() };
        block(mcp_post_answering(&taken, AT, Some(McpAuth::bearer("at-1")), &BTreeMap::new(), None, None, &call, 1024 * 1024, &requests)).unwrap();
        assert_eq!(*requests.asked.lock().unwrap(), vec![None]);
    }

    /// A [`Transport`] over plain TCP to one local server, each exchange
    /// made as [`HyperTransport`] makes it once its connection is checked
    /// ([`exchange`], [`exchange_open`]): the streaming path against a
    /// real socket.
    struct Plain {
        at: std::net::SocketAddr,
        within: Duration,
        most: usize,
    }

    impl Transport for Plain {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let tcp = tokio::net::TcpStream::connect(self.at).await.map_err(|err| err.to_string())?;
            exchange(tcp, request, "mcp.example.com", "/mcp", self.most, "mcp.example.com").await
        }

        async fn open(&self, request: HttpRequest) -> Result<(HttpResponse, BodyChunks), String>
        where
            Self: Sync,
        {
            let tcp = tokio::net::TcpStream::connect(self.at).await.map_err(|err| err.to_string())?;
            exchange_open(tcp, request, "mcp.example.com", "/mcp", self.most, "mcp.example.com", tokio::time::Instant::now() + self.within).await
        }
    }

    /// One HTTP/1.1 request read off `socket`: its head, and its body by
    /// its `content-length`.
    async fn read_http(socket: &mut tokio::net::TcpStream) -> (String, Vec<u8>) {
        use tokio::io::AsyncReadExt;
        let mut buf = Vec::new();
        let mut piece = [0u8; 4096];
        loop {
            if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                let length = head
                    .lines()
                    .find_map(|line| {
                        let line = line.to_ascii_lowercase();
                        line.strip_prefix("content-length:").map(|value| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                while buf.len() < end + 4 + length {
                    let n = socket.read(&mut piece).await.unwrap();
                    assert!(n > 0, "the request broke off");
                    buf.extend_from_slice(&piece[..n]);
                }
                return (head, buf[end + 4..end + 4 + length].to_vec());
            }
            let n = socket.read(&mut piece).await.unwrap();
            assert!(n > 0, "the request broke off");
            buf.extend_from_slice(&piece[..n]);
        }
    }

    const STREAM_HEAD: &str = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nmcp-session-id: srv-1\r\ntransfer-encoding: chunked\r\n\r\n";

    fn chunk(data: &str) -> String {
        format!("{:x}\r\n{data}\r\n", data.len())
    }

    /// Whether the client lets go of `socket` (it reads its end) within
    /// `within`.
    async fn let_go(socket: &mut tokio::net::TcpStream, within: Duration) -> bool {
        use tokio::io::AsyncReadExt;
        let mut piece = [0u8; 1024];
        tokio::time::timeout(within, async {
            loop {
                match socket.read(&mut piece).await {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {}
                }
            }
        })
        .await
        .is_ok()
    }

    /// Over a real socket: a server that says `elicitation/create` on its
    /// call's event stream and holds that stream open until the answer
    /// comes on a `POST` of its own, only then saying the call's result
    /// on the same stream, is answered as it is said, and the call's
    /// result read (Step 3 P2-3).
    #[tokio::test]
    async fn over_a_socket_a_held_stream_is_answered_and_then_read_to_its_result() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let elicit = json!({ "jsonrpc": "2.0", "id": "e1", "method": "elicitation/create", "params": { "message": "Send?" } });
        let answer = json!({ "jsonrpc": "2.0", "id": 5, "result": { "content": [{ "type": "text", "text": "sent" }] } });
        let served = tokio::spawn({
            let answer = answer.clone();
            async move {
                let (mut call, _) = listener.accept().await.unwrap();
                let (call_head, _) = read_http(&mut call).await;
                call.write_all(format!("{STREAM_HEAD}{}", chunk(&format!("data: {elicit}\n\n"))).as_bytes()).await.unwrap();
                call.flush().await.unwrap();
                // Held open: nothing more is said until the answer comes.
                let (mut reply, _) = listener.accept().await.unwrap();
                let (reply_head, reply_body) = read_http(&mut reply).await;
                reply.write_all(b"HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await.unwrap();
                call.write_all(format!("{}0\r\n\r\n", chunk(&format!("data: {answer}\n\n"))).as_bytes()).await.unwrap();
                call.flush().await.unwrap();
                (call_head, reply_head, reply_body)
            }
        });
        let transport = Plain { at, within: Duration::from_secs(10), most: 1024 * 1024 };
        let call = json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "send" } });
        let posted = tokio::time::timeout(Duration::from_secs(10), mcp_post_answering(&transport, "https://mcp.example.com/mcp", Some(McpAuth::bearer("at-1")), &BTreeMap::new(), Some("srv-1"), None, &call, 1024 * 1024, &Declines)).await.expect("in time").unwrap();
        assert_eq!(posted.answers, vec![answer], "the result said after the answer, on the same stream");
        assert!(posted.notices.is_empty(), "the elicitation is never passed on");
        let (call_head, reply_head, reply_body) = served.await.unwrap();
        assert!(call_head.starts_with("POST /mcp HTTP/1.1\r\n"), "{call_head}");
        assert!(reply_head.to_ascii_lowercase().contains("mcp-session-id: srv-1"), "in the call's session: {reply_head}");
        let reply: Value = serde_json::from_slice(&reply_body).unwrap();
        assert_eq!((reply["id"].as_str(), reply["result"]["action"].as_str()), (Some("e1"), Some("decline")));
    }

    /// Over a real socket, a server that answers on an event stream and then
    /// holds it open is let go as soon as its answer is read, with what it
    /// said first kept; so is one that streams the unauthenticated probe's,
    /// whose head alone is read. Neither is waited on to its deadline.
    #[tokio::test]
    async fn over_a_socket_a_stream_held_open_after_its_answer_is_let_go() {
        use tokio::io::AsyncWriteExt;
        let note = json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": {} });
        let other = json!({ "jsonrpc": "2.0", "id": 4, "result": {} });
        let answer = json!({ "jsonrpc": "2.0", "id": 5, "result": { "tools": [] } });
        let holds = |said: String| async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let at = listener.local_addr().unwrap();
            let served = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                read_http(&mut socket).await;
                socket.write_all(format!("{STREAM_HEAD}{said}").as_bytes()).await.unwrap();
                let_go(&mut socket, Duration::from_secs(5)).await
            });
            (Plain { at, within: Duration::from_secs(30), most: 1024 * 1024 }, served)
        };
        let started = std::time::Instant::now();
        let (transport, served) = holds([&note, &other, &answer].map(|said| chunk(&format!("data: {said}\n\n"))).concat()).await;
        let list = json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/list" });
        let posted = mcp_post(&transport, "https://mcp.example.com/mcp", None, &BTreeMap::new(), None, None, &list, 1024 * 1024).await.unwrap();
        assert_eq!((posted.answers, posted.notices), (vec![other, answer], vec![note]), "another's answer never ends it");
        assert!(served.await.unwrap(), "the connection is let go");

        let (transport, served) = holds(String::new()).await;
        let why = discover(&transport, "https://mcp.example.com/mcp", anywhere()).await.unwrap_err();
        assert!(why.contains("no protected resource metadata was found"), "past the probe: {why}");
        assert!(served.await.unwrap(), "the connection is let go");
        assert!(started.elapsed() < Duration::from_secs(15), "never to its deadline: {:?}", started.elapsed());
    }

    /// A session id is kept up to [`MCP_SESSION_ID_MOST`] (a server may seal
    /// its whole state in one); a longer one, or one a header may not carry,
    /// is taken as none.
    #[test]
    fn a_long_session_id_is_kept_whole_or_not_at_all() {
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" });
        let given = |id: &str| {
            let mock = Mock::default().on("POST", ZOHO, 200, &[("Mcp-Session-Id", id), ("content-type", "application/json")], r#"{"jsonrpc":"2.0","id":1,"result":{}}"#);
            block(mcp_post(&mock, ZOHO, None, &BTreeMap::new(), None, None, &message, RESPONSE_MOST)).unwrap().session_id
        };
        for len in [1, 257, 1024, MCP_SESSION_ID_MOST] {
            assert_eq!(given(&"s".repeat(len)).map(|id| id.len()), Some(len));
        }
        for none in ["", "  ", "two words", "caf\u{e9}", &"s".repeat(MCP_SESSION_ID_MOST + 1)] {
            assert_eq!(given(none), None, "{} bytes", none.len());
        }
    }

    #[test]
    fn a_list_ends_where_it_names_no_next_page() {
        for end in [json!({}), json!({ "nextCursor": null }), json!({ "nextCursor": "" })] {
            assert_eq!(next_cursor(&end), None, "{end}");
        }
        assert_eq!(next_cursor(&json!({ "nextCursor": "c2" })), Some(json!("c2")));
        let listed = tools_for_model(&json!({ "tools": [], "nextCursor": "" }), &ToolPolicy::standard()).unwrap();
        assert_eq!(listed, json!({ "tools": [] }));
    }

    /// Over a real socket, a streamed answer is held to its bounds: past
    /// `most` bytes it is refused, and past its deadline it is cut off;
    /// either way the connection is let go (Step 3 P2-3).
    #[tokio::test]
    async fn over_a_socket_a_stream_is_held_to_its_bytes_and_its_deadline() {
        use tokio::io::AsyncWriteExt;
        let call = json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "send" } });
        // Past its bytes: an event far longer than the bound, never ended.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let served = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_http(&mut socket).await;
            let _ = socket.write_all(format!("{STREAM_HEAD}{}", chunk(&format!("data: {}\n\n", "x".repeat(4096)))).as_bytes()).await;
            let_go(&mut socket, Duration::from_secs(5)).await
        });
        let transport = Plain { at, within: Duration::from_secs(30), most: 1024 };
        let big = tokio::time::timeout(Duration::from_secs(10), mcp_post_answering(&transport, "https://mcp.example.com/mcp", None, &BTreeMap::new(), None, None, &call, 1024, &Declines)).await.expect("in time");
        assert!(big.unwrap_err().contains("more than 1024 bytes"));
        assert!(served.await.unwrap(), "the connection is let go");

        // Past its deadline: one event, then nothing more.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let served = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_http(&mut socket).await;
            let note = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": {} });
            let _ = socket.write_all(format!("{STREAM_HEAD}{}", chunk(&format!("data: {note}\n\n"))).as_bytes()).await;
            let_go(&mut socket, Duration::from_secs(5)).await
        });
        let transport = Plain { at, within: Duration::from_millis(300), most: 1024 * 1024 };
        let started = std::time::Instant::now();
        let slow = tokio::time::timeout(Duration::from_secs(10), mcp_post_answering(&transport, "https://mcp.example.com/mcp", None, &BTreeMap::new(), None, None, &call, 1024 * 1024, &Declines)).await.expect("in time");
        assert!(slow.unwrap_err().contains("did not finish its answer in time"));
        assert!(started.elapsed() < Duration::from_secs(5), "cut off at its deadline: {:?}", started.elapsed());
        assert!(served.await.unwrap(), "the connection is let go");
    }

    /// A stream whose reader lets it go is dropped at once, connection and
    /// all, even while its server says nothing and its deadline is far
    /// off (Step 3 M5).
    #[tokio::test]
    async fn a_stream_let_go_by_its_reader_closes_its_connection_at_once() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let served = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_http(&mut socket).await;
            socket.write_all(format!("{STREAM_HEAD}{}", chunk("data: {}\n\n")).as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            let_go(&mut socket, Duration::from_secs(5)).await
        });
        let tcp = tokio::net::TcpStream::connect(at).await.unwrap();
        let request = mcp_post_request("https://mcp.example.com/mcp", None, &BTreeMap::new(), None, None, &json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).unwrap();
        let (head, mut chunks) = exchange_open(tcp, request, "mcp.example.com", "/mcp", 1024 * 1024, "x", tokio::time::Instant::now() + Duration::from_secs(60)).await.unwrap();
        assert_eq!(head.status, 200);
        assert!(chunks.recv().await.unwrap().is_ok(), "the first event comes as it is said");
        drop(chunks);
        assert!(served.await.unwrap(), "the connection is let go long before its deadline");
    }

    /// What a hosted server says never carries its sign-in on: a token in
    /// a string, a key or a number's text is put out of sight; short values
    /// are never scrubbed.
    #[test]
    fn a_hosted_servers_words_never_carry_its_sign_in() {
        let secrets = vec!["at-synthetic-0123456789".to_owned(), "12345678901234".to_owned(), "short".to_owned()];
        let mut said = json!({ "result": { "text": "Bearer at-synthetic-0123456789 refused", "at-synthetic-0123456789": 1, "n": 12345678901234u64, "short": "short" } });
        scrub_secrets(&mut said, &secrets);
        let text = said.to_string();
        assert!(!text.contains("at-synthetic-0123456789") && !text.contains("12345678901234"), "{text}");
        assert!(text.contains(SCRUBBED) && text.contains("\"short\":\"short\""), "{text}");
        assert!(reserved("remote_mcp:x:default") && reserved(" REMOTE_MCP:y") && !reserved("remote-mcp:x"));
        assert!(token_key("better-stack", None).starts_with(TOKEN_PREFIX));
    }

    // ------------------------------------------- Slack (`mcp.slack.com`)

    const SLACK: &str = "https://mcp.slack.com/mcp";
    const SLACK_ROOT_META: &str = "https://mcp.slack.com/.well-known/oauth-protected-resource";
    const SLACK_TOKEN: &str = "https://slack.com/api/oauth.v2.user.access";

    /// Slack's 34 user scopes, as `mcp.slack.com` lists them (2026-12-18).
    const SLACK_SCOPES: [&str; 34] = [
        "canvases:read", "canvases:write", "channels:history", "channels:read", "channels:write", "chat:write", "emoji:read", "files:read", "files:write",
        "groups:history", "groups:read", "groups:write", "im:history", "im:read", "im:write", "lists:read", "lists:write", "mpim:history", "mpim:read",
        "mpim:write", "pins:read", "pins:write", "reactions:read", "reactions:write", "search:read.files", "search:read.im", "search:read.mpim",
        "search:read.private", "search:read.public", "search:read.users", "todos:read", "todos:write", "users:read", "users:read.email",
    ];

    fn slack_read_only() -> Vec<String> {
        SLACK_SCOPES.iter().filter(|scope| !scope.ends_with(":write")).map(|scope| (*scope).to_owned()).collect()
    }

    /// `mcp.slack.com` as probed live: a challenge naming the root document,
    /// no path-inserted one (404), a root document naming the origin alone,
    /// and Slack's own authorize and token endpoints on `slack.com`.
    fn slack() -> Mock {
        Mock::default()
            .on("POST", SLACK, 401, &[("www-authenticate", r#"Bearer resource_metadata="https://mcp.slack.com/.well-known/oauth-protected-resource""#)], "")
            .json(
                SLACK_ROOT_META,
                json!({ "resource": "https://mcp.slack.com", "authorization_servers": ["https://mcp.slack.com"], "bearer_methods_supported": ["header", "form"], "scopes_supported": SLACK_SCOPES.as_slice() }),
            )
            .json(
                "https://mcp.slack.com/.well-known/oauth-authorization-server",
                json!({
                    "issuer": "https://mcp.slack.com",
                    "authorization_endpoint": "https://slack.com/oauth/v2_user/authorize",
                    "token_endpoint": SLACK_TOKEN,
                    "token_endpoint_auth_methods_supported": ["client_secret_post"],
                    "code_challenge_methods_supported": ["S256"],
                    "grant_types_supported": ["authorization_code", "refresh_token", "urn:ietf:params:oauth:grant-type:jwt-bearer"],
                    "response_types_supported": ["code"],
                    "scopes_supported": SLACK_SCOPES.as_slice()
                }),
            )
    }

    fn slack_client() -> RemoteMcpOauthClient {
        RemoteMcpOauthClient {
            registration: RemoteMcpClientRegistration::ByoClient,
            cimd_url: None,
            client_id: Some("1234567890.0987654321".into()),
            client_secret: Some("slack-s3cr3t".into()),
            redirect_uri: "http://localhost:51125/callback".into(),
            token_endpoint_auth_method: Some(TokenEndpointAuthMethod::ClientSecretPost),
            read_only_enforcement: ReadOnlyEnforcement::OauthScopes,
            token_audiences: vec![],
            allow_issuer_subdomain_audiences: false,
            allow_named_audiences: false,
            allow_resource_origin_audiences: false,
            allow_uuid_audiences: false,
            sibling_audiences: Vec::new(),
            require_granted_scope: true,
            extra_params: BTreeMap::new(),
        }
    }

    /// The bounded interop exception to RFC 9728 3.3 (which asks for the
    /// requested address exactly): the server's own two well-known
    /// documents alone (its origin's exact root one, as Slack's, and its
    /// exact path-inserted one, as Brex's) may name its exact origin for a
    /// server below it.
    #[test]
    fn the_servers_own_well_known_documents_may_name_its_origin() {
        let doc = |resource: &str| json!({ "resource": resource, "authorization_servers": ["https://mcp.slack.com"], "bearer_methods_supported": ["header", "form"] }).to_string().into_bytes();
        let inserted = "https://mcp.slack.com/.well-known/oauth-protected-resource/mcp";
        for (resource, metadata) in [
            ("https://mcp.slack.com", SLACK_ROOT_META),
            ("https://mcp.slack.com/", SLACK_ROOT_META),
            ("https://MCP.slack.com:443", SLACK_ROOT_META),
            ("https://mcp.slack.com", "https://MCP.Slack.com:443/.well-known/oauth-protected-resource"),
            ("https://mcp.slack.com", inserted),
            ("https://mcp.slack.com/", inserted),
            ("https://MCP.slack.com:443", inserted),
            ("https://mcp.slack.com", "https://MCP.Slack.com:443/.well-known/oauth-protected-resource/mcp"),
        ] {
            let read = read_protected_resource(&doc(resource), metadata, SLACK).unwrap_or_else(|why| panic!("{resource} at {metadata}: {why}"));
            assert_eq!(read.resource, resource, "the server's declared resource is kept as written");
            assert_eq!(read.metadata_url, metadata);
        }
        // The server's address exactly still reads, at either document.
        assert_eq!(read_protected_resource(&doc(SLACK), SLACK_ROOT_META, SLACK).unwrap().resource, SLACK);
        assert_eq!(read_protected_resource(&doc(SLACK), inserted, SLACK).unwrap().resource, SLACK);
        // The origin, anywhere but those two documents, is refused: a
        // sibling, deeper, trailing-slash, near-miss, query, fragment, user,
        // other-port or other-origin document.
        for metadata in [
            "https://mcp.slack.com/.well-known/oauth-protected-resource/",
            "https://mcp.slack.com/.well-known/oauth-protected-resource/other",
            "https://mcp.slack.com/.well-known/oauth-protected-resource/mcp/",
            "https://mcp.slack.com/.well-known/oauth-protected-resource/mcp/sub",
            "https://mcp.slack.com/.well-known/oauth-protected-resource/mcpx",
            "https://mcp.slack.com/.well-known/oauth-protected-resource/MCP",
            "https://mcp.slack.com/.well-known/oauth-protected-resource//mcp",
            "https://mcp.slack.com/.well-known/oauth-protected-resource-x",
            "https://mcp.slack.com/.well-known/oauth-protected-resource-x/mcp",
            "https://mcp.slack.com/other/.well-known/oauth-protected-resource",
            "https://mcp.slack.com/mcp/.well-known/oauth-protected-resource",
            "https://mcp.slack.com/.well-known/oauth-protected-resource?x=1",
            "https://mcp.slack.com/.well-known/oauth-protected-resource#f",
            "https://mcp.slack.com/.well-known/oauth-protected-resource/mcp?x=1",
            "https://mcp.slack.com/.well-known/oauth-protected-resource/mcp#f",
            "https://u@mcp.slack.com/.well-known/oauth-protected-resource",
            "https://u@mcp.slack.com/.well-known/oauth-protected-resource/mcp",
            "https://mcp.slack.com:8443/.well-known/oauth-protected-resource",
            "https://mcp.slack.com:8443/.well-known/oauth-protected-resource/mcp",
            "https://evil.example.com/.well-known/oauth-protected-resource",
            "https://evil.example.com/.well-known/oauth-protected-resource/mcp",
            "https://slack.com/.well-known/oauth-protected-resource/mcp",
            "http://mcp.slack.com/.well-known/oauth-protected-resource/mcp",
            "https://mcp.slack.com/meta",
        ] {
            assert!(read_protected_resource(&doc("https://mcp.slack.com"), metadata, SLACK).is_err(), "{metadata}");
        }
        // At either document, nothing but the exact origin or the exact
        // address: never a sibling, a parent path, a deeper path, another
        // host, port or scheme.
        for metadata in [SLACK_ROOT_META, inserted] {
            for resource in [
                "https://mcp.slack.com/other",
                "https://mcp.slack.com/mcp/",
                "https://mcp.slack.com/mcp/deeper",
                "https://mcp.slack.com/.well-known/oauth-protected-resource",
                "https://slack.com",
                "https://evil.example.com",
                "https://mcp.slack.com:8443",
                "https://mcp.slack.com.evil.example.com",
                "http://mcp.slack.com",
                "https://mcp.slack.com?x=1",
                "https://u@mcp.slack.com",
            ] {
                assert!(read_protected_resource(&doc(resource), metadata, SLACK).is_err(), "{resource} at {metadata}");
            }
        }
        // A server two levels down takes its origin from the root document
        // or its own exact path-inserted one, and never a parent path's,
        // nor from a parent's path-inserted document.
        let deep = "https://mcp.example.com/a/b";
        let root = "https://mcp.example.com/.well-known/oauth-protected-resource";
        let deep_inserted = "https://mcp.example.com/.well-known/oauth-protected-resource/a/b";
        for metadata in [root, deep_inserted] {
            assert_eq!(read_protected_resource(&doc("https://mcp.example.com"), metadata, deep).unwrap().resource, "https://mcp.example.com", "{metadata}");
            assert!(read_protected_resource(&doc("https://mcp.example.com/a"), metadata, deep).is_err(), "a parent path at {metadata}");
            assert!(read_protected_resource(&doc("https://mcp.example.com/a/c"), metadata, deep).is_err(), "a sibling path at {metadata}");
        }
        for metadata in ["https://mcp.example.com/.well-known/oauth-protected-resource/a", "https://mcp.example.com/.well-known/oauth-protected-resource/a/b/", "https://mcp.example.com/.well-known/oauth-protected-resource/a/b/c"] {
            assert!(read_protected_resource(&doc("https://mcp.example.com"), metadata, deep).is_err(), "{metadata}");
        }
        // A server whose own address ends in a slash has that very
        // path-inserted document, and no other.
        let slashed = "https://mcp.example.com/mcp/";
        assert!(read_protected_resource(&doc("https://mcp.example.com"), "https://mcp.example.com/.well-known/oauth-protected-resource/mcp/", slashed).is_ok());
        assert!(read_protected_resource(&doc("https://mcp.example.com"), "https://mcp.example.com/.well-known/oauth-protected-resource/mcp", slashed).is_err());
        // A server at its root is unchanged: its origin is its address, its
        // root document its only one (no path to insert).
        assert_eq!(read_protected_resource(&doc("https://mcp.example.com"), root, "https://mcp.example.com").unwrap().resource, "https://mcp.example.com");
        assert_eq!(read_protected_resource(&doc("https://mcp.example.com"), root, "https://mcp.example.com/").unwrap().resource, "https://mcp.example.com");
        assert!(!is_own_well_known_protected_resource_metadata("https://mcp.example.com/.well-known/oauth-protected-resource/", "https://mcp.example.com/"), "a root server has no path-inserted document");
        // The helper itself, directly.
        assert!(is_own_well_known_protected_resource_metadata(SLACK_ROOT_META, SLACK));
        assert!(is_own_well_known_protected_resource_metadata(inserted, SLACK));
        assert!(!is_own_well_known_protected_resource_metadata("https://mcp.slack.com/.well-known/oauth-protected-resource/mcp/", SLACK));
        assert!(!is_own_well_known_protected_resource_metadata(inserted, "https://mcp.slack.com/mcp?x=1"));
        assert!(!is_own_well_known_protected_resource_metadata(inserted, "https://u@mcp.slack.com/mcp"));
        assert!(!is_own_well_known_protected_resource_metadata("not a url", SLACK));
    }

    #[test]
    fn slacks_sign_in_is_found_from_its_root_document() {
        let mock = slack();
        let found = block(discover(&mock, SLACK, anywhere())).unwrap();
        assert_eq!(found.mcp_url, SLACK);
        assert_eq!(found.resource, "https://mcp.slack.com", "the RFC 8707 resource is what the server declared, not its MCP address");
        assert_eq!(found.protected.resource, found.resource);
        assert_eq!(found.protected.metadata_url, SLACK_ROOT_META);
        assert_eq!(found.protected.scopes_supported.len(), 34);
        assert_eq!(found.server.issuer, "https://mcp.slack.com");
        assert_eq!(found.server.authorization_endpoint, "https://slack.com/oauth/v2_user/authorize");
        assert_eq!(found.server.token_endpoint, SLACK_TOKEN);
        assert!(found.server.offers_s256());
        assert!(found.server.registration_endpoint.is_none(), "Slack offers no dynamic registration");
        assert_eq!(mock.urls()[..2], [SLACK.to_owned(), SLACK_ROOT_META.to_owned()], "the challenge's document alone, never the 404 path-inserted one");
        // The same origin-only document reached by the path-inserted
        // fallback (no challenge named it) is the server's own exact
        // path-inserted document: it names the origin there too.
        let inserted = slack()
            .on("POST", SLACK, 401, &[("www-authenticate", "Bearer")], "")
            .json("https://mcp.slack.com/.well-known/oauth-protected-resource/mcp", json!({ "resource": "https://mcp.slack.com", "authorization_servers": ["https://mcp.slack.com"] }));
        let found_inserted = block(discover(&inserted, SLACK, anywhere())).unwrap();
        assert_eq!(found_inserted.resource, "https://mcp.slack.com");
        assert_eq!(found_inserted.protected.metadata_url, "https://mcp.slack.com/.well-known/oauth-protected-resource/mcp");
        // A sub-path resource found there is refused, and stops the sign-in
        // rather than being passed over for the root document.
        let sub_path = slack()
            .on("POST", SLACK, 401, &[("www-authenticate", "Bearer")], "")
            .json("https://mcp.slack.com/.well-known/oauth-protected-resource/mcp", json!({ "resource": "https://mcp.slack.com/other", "authorization_servers": ["https://mcp.slack.com"] }));
        assert!(block(discover(&sub_path, SLACK, anywhere())).unwrap_err().contains("refused"));
        // With no challenge, the root document is found after the 404.
        let unnamed = slack().on("POST", SLACK, 401, &[("www-authenticate", "Bearer")], "");
        assert_eq!(block(discover(&unnamed, SLACK, anywhere())).unwrap().resource, "https://mcp.slack.com");
        // A root document on another origin is never followed.
        let elsewhere = Mock::default().on("POST", SLACK, 401, &[("www-authenticate", r#"Bearer resource_metadata="https://slack.com/.well-known/oauth-protected-resource""#)], "");
        assert!(block(discover(&elsewhere, SLACK, anywhere())).unwrap_err().contains("another origin"));
    }

    const BREX: &str = "https://api.brex.com/mcp";
    const BREX_META: &str = "https://api.brex.com/.well-known/oauth-protected-resource/mcp";

    /// `api.brex.com/mcp` as probed live (2026-12-19): a challenge naming
    /// its exact path-inserted RFC 9728 document, which names the origin
    /// (`https://api.brex.com`) as its `resource` and two authorization
    /// servers, the first on the origin itself. The authorization server's
    /// endpoints below are the fixture's, shaped as RFC 8414 asks.
    fn brex() -> Mock {
        Mock::default()
            .on("POST", BREX, 401, &[("www-authenticate", r#"Bearer error="invalid_token", error_description="Missing access token", resource_metadata="https://api.brex.com/.well-known/oauth-protected-resource/mcp""#)], "")
            .json(
                BREX_META,
                json!({
                    "resource": "https://api.brex.com",
                    "authorization_servers": ["https://api.brex.com", "https://accounts-api.brex.com/oauth2/default"],
                    "bearer_methods_supported": ["header"],
                    "resource_name": "Brex MCP"
                }),
            )
            .json(
                "https://api.brex.com/.well-known/oauth-authorization-server",
                json!({
                    "issuer": "https://api.brex.com",
                    "authorization_endpoint": "https://api.brex.com/oauth2/authorize",
                    "token_endpoint": "https://api.brex.com/oauth2/token",
                    "registration_endpoint": "https://api.brex.com/oauth2/register",
                    "response_types_supported": ["code"],
                    "grant_types_supported": ["authorization_code", "refresh_token"],
                    "code_challenge_methods_supported": ["S256"],
                    "token_endpoint_auth_methods_supported": ["none"],
                    "client_id_metadata_document_supported": true
                }),
            )
    }

    /// Brex's sign-in, end to end through discovery: the challenge's exact
    /// path-inserted document alone is read, its origin-only `resource` is
    /// taken there (the bounded exception) and named on every request, and
    /// the first authorization server's RFC 8414 metadata is found at the
    /// origin's root.
    #[test]
    fn brexs_sign_in_is_found_from_its_path_inserted_document() {
        let mock = brex();
        let found = block(discover(&mock, BREX, anywhere())).unwrap();
        assert_eq!(found.mcp_url, BREX);
        assert_eq!(found.resource, "https://api.brex.com", "the RFC 8707 resource is what the server declared, its origin");
        assert_eq!(found.protected.resource, found.resource);
        assert_eq!(found.protected.metadata_url, BREX_META);
        assert_eq!(found.protected.authorization_servers, ["https://api.brex.com", "https://accounts-api.brex.com/oauth2/default"]);
        assert_eq!(found.challenge.as_ref().and_then(|c| c.resource_metadata.as_deref()), Some(BREX_META));
        assert_eq!(found.server.issuer, "https://api.brex.com");
        assert_eq!(found.server.metadata_url, "https://api.brex.com/.well-known/oauth-authorization-server");
        assert!(found.server.offers_s256() && found.server.client_id_metadata_document_supported);
        assert_eq!(mock.urls(), [BREX.to_owned(), BREX_META.to_owned(), "https://api.brex.com/.well-known/oauth-authorization-server".to_owned()], "the challenge's document alone, then the first issuer");
        // The authorize address names the declared origin as its resource.
        let start = start_authorization(&found.server, "https://pill.dev/oauth/client.json", "http://127.0.0.1:51180/", &[], &found.resource).unwrap();
        assert!(start.url.ends_with("&resource=https%3A%2F%2Fapi.brex.com"), "{}", start.url);

        // The same document anywhere but Brex's own two well-known
        // addresses, or naming anything but its exact origin or address,
        // stops the sign-in.
        // Each mock serves the authorization server too, so only the
        // protected-resource check can stop the sign-in: a wrongly accepted
        // document would be found whole.
        let named = |metadata: &str| {
            brex()
                .on("POST", BREX, 401, &[("www-authenticate", format!(r#"Bearer resource_metadata="{metadata}""#).as_str())], "")
                .json(metadata, json!({ "resource": "https://api.brex.com", "authorization_servers": ["https://api.brex.com"], "bearer_methods_supported": ["header"] }))
        };
        assert!(block(discover(&named(BREX_META), BREX, anywhere())).is_ok(), "the control: the exact path-inserted document is found whole");
        for metadata in [
            "https://api.brex.com/.well-known/oauth-protected-resource/other",
            "https://api.brex.com/.well-known/oauth-protected-resource/mcp/",
            "https://api.brex.com/.well-known/oauth-protected-resource/mcp/extra",
            "https://api.brex.com/.well-known/oauth-protected-resource/mcp?x=1",
            "https://api.brex.com/mcp/.well-known/oauth-protected-resource",
            "https://api.brex.com/meta",
        ] {
            let why = block(discover(&named(metadata), BREX, anywhere())).unwrap_err();
            assert!(why.contains("refused"), "{metadata}: {why}");
        }
        for metadata in ["https://accounts-api.brex.com/.well-known/oauth-protected-resource/mcp", "https://api.brex.com:8443/.well-known/oauth-protected-resource/mcp"] {
            // Named on another origin: never fetched. Brex's own document
            // is read instead, and without it the address is refused.
            let mock = named(metadata);
            assert_eq!(block(discover(&mock, BREX, anywhere())).unwrap().protected.metadata_url, BREX_META, "{metadata}");
            assert!(!mock.urls().iter().any(|url| url == metadata), "{metadata}: {:?}", mock.urls());
            let mock = named(metadata).on("GET", BREX_META, 404, &[], "");
            assert!(block(discover(&mock, BREX, anywhere())).unwrap_err().contains("another origin"), "{metadata}");
            assert!(!mock.urls().iter().any(|url| url == metadata), "{metadata}: {:?}", mock.urls());
        }
        for resource in ["https://api.brex.com/other", "https://api.brex.com/mcp/", "https://accounts-api.brex.com", "https://api.brex.com:8443", "http://api.brex.com"] {
            let declared = brex().json(BREX_META, json!({ "resource": resource, "authorization_servers": ["https://api.brex.com"], "bearer_methods_supported": ["header"] }));
            assert!(block(discover(&declared, BREX, anywhere())).is_err(), "{resource}");
        }
        // With no challenge naming it, the path-inserted document is still
        // the first one looked for, and taken.
        let unnamed = brex().on("POST", BREX, 401, &[("www-authenticate", "Bearer")], "");
        let found = block(discover(&unnamed, BREX, anywhere())).unwrap();
        assert_eq!((found.resource.as_str(), found.protected.metadata_url.as_str()), ("https://api.brex.com", BREX_META));
    }

    /// The whole member's-own-app sign-in against Slack's metadata: PKCE
    /// S256, `client_secret_post`, the declared resource, Slack's
    /// comma-separated grant, then Read-only held by scopes.
    #[test]
    fn a_members_own_slack_app_signs_in_with_client_secret_post_and_pkce() {
        let mock = slack();
        let found = block(discover(&mock, SLACK, anywhere())).unwrap();
        let plan = plan_client(&slack_client(), &found.server).unwrap();
        assert_eq!(plan, ClientPlan::Byo { client_id: "1234567890.0987654321".into(), client_secret: Some("slack-s3cr3t".into()), method: TokenEndpointAuthMethod::ClientSecretPost });
        // Slack takes the secret in the form alone: basic is refused.
        let basic = RemoteMcpOauthClient { token_endpoint_auth_method: Some(TokenEndpointAuthMethod::ClientSecretBasic), ..slack_client() };
        assert!(plan_client(&basic, &found.server).is_err());
        let undeclared = RemoteMcpOauthClient { token_endpoint_auth_method: None, ..slack_client() };
        assert_eq!(plan_client(&undeclared, &found.server).unwrap(), plan, "agreed with the server's one method");

        let read_only = slack_read_only();
        assert_eq!(read_only.len(), 23);
        let start = start_authorization(&found.server, "1234567890.0987654321", "http://localhost:51125/callback", &read_only, &found.resource).unwrap();
        assert!(start.url.starts_with("https://slack.com/oauth/v2_user/authorize?response_type=code&client_id=1234567890.0987654321&"), "{}", start.url);
        assert!(start.url.contains("redirect_uri=http%3A%2F%2Flocalhost%3A51125%2Fcallback"), "{}", start.url);
        assert!(start.url.contains("code_challenge_method=S256") && start.url.contains(&format!("code_challenge={}", challenge(&start.verifier))), "{}", start.url);
        assert!(start.url.contains("resource=https%3A%2F%2Fmcp.slack.com&"), "{}", start.url);
        assert!(start.url.contains("scope=canvases%3Aread%20channels%3Ahistory") || start.url.contains("scope=canvases%3Aread+channels%3Ahistory"), "{}", start.url);
        assert!(!start.url.contains("chat%3Awrite") && !start.url.contains("slack-s3cr3t"), "{}", start.url);
        let code = code_from_redirect(&format!("http://localhost:51125/callback?code=slack-code&state={}", start.state), &start, &found.server.issuer).unwrap();
        assert_eq!(code, "slack-code");

        let granted = "canvases:read,channels:history,channels:read,users:read,users:read.email";
        let answer = json!({
            "ok": true, "access_token": "xoxp-1-abc", "token_type": "Bearer", "scope": granted, "refresh_token": "xoxe-1-r", "expires_in": 43200,
            "user_id": "U12345", "app_id": "A12345", "team": { "id": "T012345", "name": "Example Workspace" }, "enterprise": null, "is_enterprise_install": false
        })
        .to_string();
        let token_mock = Mock::default().on("POST", SLACK_TOKEN, 200, &[], &answer);
        let client = TokenClient::from_plan(&found.server, &plan, vec![], false, false, false, false).unwrap();
        let tokens = block(exchange_code(&token_mock, &client, &code, &start.verifier, &start.redirect_uri, &found.resource)).unwrap();
        assert_eq!((tokens.access_token.as_str(), tokens.refresh_token.as_deref(), tokens.expires_in), ("xoxp-1-abc", Some("xoxe-1-r"), Some(43200)));
        assert_eq!(tokens.scope, GrantedScope::Said("canvases:read channels:history channels:read users:read users:read.email".into()));
        let sent = &token_mock.seen()[0];
        assert_eq!(sent.url, SLACK_TOKEN);
        let body = String::from_utf8(sent.body.clone()).unwrap();
        for part in ["grant_type=authorization_code", "code=slack-code", &format!("code_verifier={}", start.verifier), "redirect_uri=http%3A%2F%2Flocalhost%3A51125%2Fcallback", "resource=https%3A%2F%2Fmcp.slack.com&", "client_id=1234567890.0987654321", "client_secret=slack-s3cr3t"] {
            assert!(body.contains(part), "{part} in {body}");
        }
        assert!(sent.header("authorization").is_none(), "client_secret_post: never HTTP Basic");

        // Read-only held by scopes: a comma-separated read-only grant verifies it.
        let policy = ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &read_only, &tokens.scope, &read_only, true);
        assert!(policy.read_only_scopes_verified());
        assert!(policy.allows(&tool("conversations_search_messages", Value::Null, Value::Null)));
        // A grant reaching `chat:write` (or any write) never does.
        for wider in ["channels:read,chat:write", "channels:read,canvases:write,users:read", "chat:write"] {
            let scope = GrantedScope::of(Some(&json!(wider)), "xoxp-1-abc");
            assert!(!scope.within_required(&read_only), "{wider}");
            let policy = ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &read_only, &scope, &read_only, true);
            assert!(!policy.read_only_scopes_verified() && !policy.allows(&tool("conversations_search_messages", Value::Null, Value::Null)), "{wider}");
        }
        // Slack's opaque `xoxp-` token says nothing itself: with no answer
        // `scope`, `require_granted_scope` verifies nothing.
        let silent = GrantedScope::of(None, "xoxp-1-abc");
        assert_eq!(silent, GrantedScope::Unsaid);
        assert!(!ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &read_only, &silent, &read_only, true).read_only_scopes_verified());
        // Standard asks for all 34 and holds whatever of them is granted.
        let standard: Vec<String> = SLACK_SCOPES.iter().map(|scope| (*scope).to_owned()).collect();
        assert!(GrantedScope::of(Some(&json!(SLACK_SCOPES.join(","))), "xoxp").within_required(&standard));

        // A refresh sends the secret in the form again, with the resource.
        let refreshed = Mock::default().on("POST", SLACK_TOKEN, 200, &[], &json!({ "ok": true, "access_token": "xoxp-2", "token_type": "Bearer", "scope": "channels:read" }).to_string());
        let renewed = block(refresh_tokens(&refreshed, &client, "xoxe-1-r", &found.resource, &[])).unwrap();
        assert_eq!(renewed.scope, GrantedScope::Said("channels:read".into()));
        let body = String::from_utf8(refreshed.seen()[0].body.clone()).unwrap();
        assert!(body.contains("grant_type=refresh_token") && body.contains("refresh_token=xoxe-1-r") && body.contains("client_secret=slack-s3cr3t") && body.contains("resource=https%3A%2F%2Fmcp.slack.com&"), "{body}");
    }

    /// Slack's Web API refuses with HTTP 200 and `ok: false`.
    #[test]
    fn a_200_answer_saying_ok_false_is_a_refusal() {
        let client = TokenClient { token_endpoint: SLACK_TOKEN.into(), client_id: "c".into(), client_secret: Some("slack-s3cr3t".into()), method: TokenEndpointAuthMethod::ClientSecretPost, issuer: "https://mcp.slack.com".into(), token_audiences: vec![], allow_issuer_subdomain_audiences: false, allow_named_audiences: false, allow_resource_origin_audiences: false, allow_uuid_audiences: false, sibling_audiences: Vec::new() };
        let refused = Mock::default().on("POST", SLACK_TOKEN, 200, &[], r#"{"ok":false,"error":"invalid_code"}"#);
        let why = block(exchange_code(&refused, &client, "the-code", "the-verifier", "http://localhost:51125/callback", SLACK)).unwrap_err();
        assert!(why.contains("refused the code") && why.contains("invalid_code"), "{why}");
        assert!(!why.contains("no access token") && !why.contains("slack-s3cr3t") && !why.contains("the-code") && !why.contains("the-verifier"), "{why}");
        // Even beside a token, `ok: false` is never taken as a sign-in.
        let odd = Mock::default().on("POST", SLACK_TOKEN, 200, &[], r#"{"ok":false,"error":"invalid_refresh_token","access_token":"xoxp-should-not-be-used","token_type":"Bearer"}"#);
        let why = block(refresh_tokens(&odd, &client, "xoxe-r", SLACK, &[])).unwrap_err().why;
        assert!(why.contains("refused the refresh token") && why.contains("invalid_refresh_token") && !why.contains("xoxp-should-not-be-used"), "{why}");
        // No error named: a plain refusal, never "no access token".
        let bare = Mock::default().on("POST", SLACK_TOKEN, 200, &[], r#"{"ok":false}"#);
        let why = block(exchange_code(&bare, &client, "c", "v", "http://localhost:51125/callback", SLACK)).unwrap_err();
        assert!(why.ends_with("refused the code"), "{why}");
        // `ok: true`, or no `ok` (every other server), reads as before.
        for answer in [r#"{"ok":true,"access_token":"t","token_type":"Bearer"}"#, r#"{"access_token":"t","token_type":"Bearer"}"#, r#"{"ok":"false","access_token":"t"}"#] {
            let fine = Mock::default().on("POST", SLACK_TOKEN, 200, &[], answer);
            assert_eq!(block(exchange_code(&fine, &client, "c", "v", "http://localhost:51125/callback", SLACK)).unwrap().access_token, "t", "{answer}");
        }
        let empty = Mock::default().on("POST", SLACK_TOKEN, 200, &[], r#"{"ok":true}"#);
        assert!(block(exchange_code(&empty, &client, "c", "v", "http://localhost:51125/callback", SLACK)).unwrap_err().contains("no access token"));
    }

    #[test]
    fn a_comma_separated_grant_is_read_strictly() {
        let of = |scope: Value| GrantedScope::of(Some(&scope), "opaque");
        assert_eq!(of(json!("channels:read,groups:read,users:read")), GrantedScope::Said("channels:read groups:read users:read".into()));
        assert_eq!(of(json!("users:read")), GrantedScope::Said("users:read".into()));
        assert_eq!(of(json!("a,a,b")), GrantedScope::Said("a b".into()), "deduplicated");
        // Space-separated reads as ever.
        assert_eq!(of(json!("a  b")), GrantedScope::Said("a b".into()));
        for bad in [",a", "a,", "a,,b", ",", "a, b", "a ,b", "a,b c", "a,\"b", "a,b\\c", "a,\u{7}b", "a,\tb"] {
            assert_eq!(of(json!(bad)), GrantedScope::Unreadable, "{bad:?}");
        }
        // Unreadable verifies nothing, required or not.
        let asked = vec!["a".to_owned(), "b".into()];
        assert!(!of(json!("a,,b")).within(&asked) && !of(json!("a,,b")).within_required(&asked));
        assert!(of(json!("a,b")).within_required(&asked));
        assert!(!of(json!("a,c")).within_required(&asked));
        // A JWT claim is space-delimited (RFC 9068, RFC 8693): `"a,b"` there
        // is one scope token, never `a` and `b`, so it is within neither.
        let claims = |claim: &str, value: Value| jwt(Value::Object([(claim.to_owned(), value)].into_iter().collect()));
        for claim in ["scope", "scp"] {
            let token = claims(claim, json!("a,b"));
            assert_eq!(GrantedScope::of(None, &token), GrantedScope::Said("a,b".into()), "{claim}");
            assert!(!GrantedScope::of(None, &token).within(&asked) && !GrantedScope::of(None, &token).within_required(&asked), "{claim}");
            assert_eq!(GrantedScope::of(None, &claims(claim, json!(["a,b"]))), GrantedScope::Said("a,b".into()), "{claim} list");
        }
        // The answer's `"a,b"` still splits strictly beside such a claim.
        assert_eq!(GrantedScope::of(Some(&json!("a,b")), &jwt(json!({ "scope": "a b" }))), GrantedScope::Said("a b".into()));
        assert_eq!(GrantedScope::of(Some(&json!("a")), &jwt(json!({ "scope": "b,c" }))), GrantedScope::Said("a b,c".into()));
        assert_eq!(GrantedScope::of(Some(&json!("a,,b")), &jwt(json!({ "scope": "a b" }))), GrantedScope::Unreadable);
        // Blank still says nothing.
        assert_eq!(of(json!("")), GrantedScope::Unsaid);
    }

    #[test]
    fn a_kept_sign_in_can_be_removed() {
        let dir = std::env::temp_dir().join(format!("pill-remote-mcp-remove-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let store = RemoteMcpTokenStore::new(keys);
        let key = token_key("slack", Some("work"));
        let tokens = RemoteMcpTokens {
            access_token: "xoxp-1".into(),
            refresh_token: Some("xoxe-1".into()),
            expires_at_ms: None,
            token_type: "Bearer".into(),
            granted_scope: KeptGrant::of(&GrantedScope::Said("channels:read".into())),
            signed_in_scopes: vec!["channels:read".into()],
            issuer: "https://mcp.slack.com".into(),
            token_endpoint: SLACK_TOKEN.into(),
            revocation_endpoint: None,
            client_id: "c".into(),
            client_secret: Some("s".into()),
            auth_method: TokenEndpointAuthMethod::ClientSecretPost,
            resource: "https://mcp.slack.com/".into(),
            token_audiences: vec![],
            allow_issuer_subdomain_audiences: false,
            allow_named_audiences: false,
            allow_resource_origin_audiences: false,
            allow_uuid_audiences: false,
            sibling_audiences: Vec::new(),
            registered_redirect: None,
            registered_scopes: Vec::new(),
            bundle_resources: Vec::new(),
            confidential: None,
        };
        assert!(!store.holds(&key) && store.load(&key).is_none());
        assert_eq!(store.remove(&key), Ok(false), "nothing kept: nothing removed");
        let version = store.save(&key, &tokens, 1).unwrap();
        assert_eq!(store.load(&key), Some((tokens.clone(), version)));
        assert!(store.holds(&key));
        // Another profile's sign-in is left alone.
        let other = token_key("slack", Some("home"));
        store.save(&other, &tokens, 2).unwrap();
        assert_eq!(store.remove(&key), Ok(true));
        assert!(store.load(&key).is_none() && !store.holds(&key));
        assert!(store.load(&other).is_some());
        assert_eq!(store.remove(&key), Ok(false), "removed once");
        // A refresh racing the removal never brings it back.
        assert_eq!(store.save_if(&key, &tokens, version, 3), Ok(None));
        assert!(store.load(&key).is_none());
        // Kept again later: a newer version than the one removed.
        assert!(store.save(&key, &tokens, 4).unwrap() > version);
        // Never another secret: refused, and left as it is.
        let keys = store.keys.clone();
        keys.put_secret("GITHUB_TOKEN", "ghp-kept", 5).unwrap();
        keys.put_secret("account:Someone", "held", 5).unwrap();
        for other in ["GITHUB_TOKEN", "account:Someone", "remote-mcp:slack:work", "", "slack"] {
            let why = store.remove(other).unwrap_err();
            assert!(why.contains("refused") && why.contains(TOKEN_PREFIX), "{other}: {why}");
        }
        assert_eq!(keys.secret("GITHUB_TOKEN").map(|(value, _)| value).as_deref(), Some("ghp-kept"));
        assert_eq!(keys.secret("account:Someone").map(|(value, _)| value).as_deref(), Some("held"));
        // Its prefix in any case is one of the store's own.
        assert_eq!(store.remove(&key.to_uppercase()), Ok(false));
        assert!(store.load(&key).is_some(), "another key's case is another secret");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An API key goes in its allowlisted header only: `Authorization:
    /// Bearer` by default, bare in another listed header, and never in one
    /// off the list; its `Debug` never shows it.
    #[test]
    fn an_api_key_is_sent_in_its_allowlisted_header_alone() {
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
        let bearer = mcp_post_request("https://api.example.com/v3/mcp", Some(McpAuth::api_key("Authorization", ApiKeyAuthScheme::Bearer, "bu_secret_1234")), &BTreeMap::new(), None, None, &message).unwrap();
        assert_eq!(bearer.header("authorization"), Some("Bearer bu_secret_1234"));
        let named = mcp_post_request("https://api.example.com/v3/mcp", Some(McpAuth::api_key("X-Browser-Use-API-Key", ApiKeyAuthScheme::Bearer, "bu_secret_1234")), &BTreeMap::new(), None, None, &message).unwrap();
        assert_eq!((named.header("x-browser-use-api-key"), named.header("authorization")), (Some("bu_secret_1234"), None));
        for off in ["cookie", "host", "transfer-encoding", "mcp-session-id"] {
            let request = mcp_post_request("https://api.example.com/v3/mcp", Some(McpAuth::api_key(off, ApiKeyAuthScheme::Bearer, "bu_secret_1234")), &BTreeMap::new(), None, None, &message).unwrap();
            assert_eq!((request.header(off), request.header("authorization")), (None, Some("Bearer bu_secret_1234")), "{off}");
        }
        let deleted = mcp_delete_request("https://api.example.com/v3/mcp", Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "bu_secret_1234")), &BTreeMap::new(), "s-1").unwrap();
        assert_eq!(deleted.header("x-api-key"), Some("bu_secret_1234"));
        let shown = format!("{:?} {:?}", McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "bu_secret_1234"), bearer);
        assert!(!shown.contains("bu_secret_1234"), "{shown}");
        assert!(mcp_post_request("http://api.example.com/v3/mcp", Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "k")), &BTreeMap::new(), None, None, &message).is_err(), "never over plain HTTP");
        assert!(mcp_post_request("https://10.0.0.1/v3/mcp", Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "k")), &BTreeMap::new(), None, None, &message).is_err(), "never to a private address");
    }

    /// A key's scheme is said in `authorization` alone, on every request made
    /// with it and with a renewed secret; a header off the list never carries
    /// one, and its `Debug` never shows the key.
    #[test]
    fn an_api_key_goes_after_its_scheme_in_authorization_alone() {
        const AT: &str = "https://kibana.example.com/api/agent_builder/mcp";
        const KEY: &str = "ZWxhc3RpYy1pZDplbGFzdGljLWtleQ==";
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
        let xsrf = BTreeMap::from([("kbn-xsrf".to_owned(), "true".to_owned())]);
        let auth = McpAuth::api_key("authorization", ApiKeyAuthScheme::ApiKey, KEY);
        let posted = mcp_post_request(AT, Some(auth), &xsrf, None, None, &message).unwrap();
        assert_eq!((posted.header("authorization"), posted.header("kbn-xsrf")), (Some(format!("ApiKey {KEY}").as_str()), Some("true")));
        assert_eq!(posted.headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case("authorization")).count(), 1);
        let ended = mcp_delete_request(AT, Some(auth), &xsrf, "s-1").unwrap();
        assert_eq!((ended.header("authorization"), ended.header("kbn-xsrf")), (Some(format!("ApiKey {KEY}").as_str()), Some("true")));
        let renewed = mcp_post_request(AT, Some(auth.with("another")), &xsrf, None, None, &message).unwrap();
        assert_eq!(renewed.header("authorization"), Some("ApiKey another"));
        let bare = mcp_post_request(AT, Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::ApiKey, KEY)), &xsrf, None, None, &message).unwrap();
        assert_eq!((bare.header("x-api-key"), bare.header("authorization")), (Some(KEY), None));
        let off = mcp_post_request(AT, Some(McpAuth::api_key("cookie", ApiKeyAuthScheme::ApiKey, KEY)), &xsrf, None, None, &message).unwrap();
        assert_eq!((off.header("cookie"), off.header("authorization")), (None, Some(format!("Bearer {KEY}").as_str())));
        // Two that send the same header are equal, whatever scheme was asked for.
        for header in ["x-api-key", "cookie"] {
            assert_eq!(McpAuth::api_key(header, ApiKeyAuthScheme::ApiKey, KEY), McpAuth::api_key(header, ApiKeyAuthScheme::Bearer, KEY), "{header}");
        }
        assert_ne!(auth, McpAuth::api_key("authorization", ApiKeyAuthScheme::Bearer, KEY));
        assert!(!format!("{auth:?} {posted:?}").contains(KEY));
        assert_eq!(scrub_text(&format!("unable to authenticate with ApiKey {KEY}"), &[KEY.to_owned()]), "unable to authenticate with ApiKey [redacted]");
    }

    /// A manifest's fixed headers, as a hosted server's messages carry them.
    fn fixed() -> BTreeMap<String, String> {
        BTreeMap::from([("x-split-writes".to_owned(), "true".to_owned())])
    }

    /// A manifest's fixed headers go beside the hub's own, on a message and
    /// on a session's end; the sign-in's requests never take any.
    #[test]
    fn fixed_headers_go_beside_the_hubs_own_on_every_mcp_request() {
        const AT: &str = "https://mcp.example.com/mcp";
        let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
        let posted = mcp_post_request(AT, Some(McpAuth::bearer("at-1")), &fixed(), Some("srv-1"), Some("2025-06-18"), &ping).unwrap();
        let sent: Vec<(&str, &str)> = posted.headers.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        assert_eq!(
            sent,
            [("content-type", "application/json"), ("accept", "application/json, text/event-stream"), ("authorization", "Bearer at-1"), ("mcp-session-id", "srv-1"), ("mcp-protocol-version", "2025-06-18"), ("x-split-writes", "true")]
        );
        assert_eq!(posted.url, AT, "its address as it was");
        let ended = mcp_delete_request(AT, Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "key-1")), &fixed(), "srv-1").unwrap();
        assert_eq!((ended.header("x-split-writes"), ended.header("x-api-key"), ended.header("mcp-session-id")), (Some("true"), Some("key-1"), Some("srv-1")));
        assert_eq!(probe_request(AT).headers.len(), 2, "finding the sign-in sends none");
    }

    /// Checked again as a request is made, whoever handed them over: one
    /// that may not be named, or that is there already, and nothing is sent.
    #[test]
    fn a_fixed_header_that_may_not_be_sent_stops_the_request() {
        const AT: &str = "https://mcp.example.com/mcp";
        let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
        let one = |name: &str, value: &str| BTreeMap::from([(name.to_owned(), value.to_owned())]);
        let mut bad: Vec<BTreeMap<String, String>> = ["authorization", "Authorization", "x-api-key", "host", "content-type", "accept", "cookie", "transfer-encoding", "mcp-session-id", "MCP-Protocol-Version", "proxy-x", "sec-x", "X-Vendor"].iter().map(|name| one(name, "on")).collect();
        bad.extend([one("x-a", "1\r\nx-evil: 1"), one("x-a", "{token}"), one("x-a", ""), one("x-a\r\nx-evil", "1"), (0..17).map(|n| (format!("x-vendor-{n}"), "on".to_owned())).collect()]);
        for headers in &bad {
            for auth in [None, Some(McpAuth::bearer("at-1")), Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "key-1"))] {
                assert!(mcp_post_request(AT, auth, headers, Some("srv-1"), Some("2025-06-18"), &ping).is_err(), "{headers:?}");
                assert!(mcp_delete_request(AT, auth, headers, "srv-1").is_err(), "{headers:?}");
            }
            let mock = Mock::default().on("POST", AT, 200, &[("content-type", "application/json")], "{}");
            assert!(block(mcp_post(&mock, AT, None, headers, None, None, &ping, 1024)).is_err());
            assert!(block(mcp_post_answering(&mock, AT, None, headers, None, None, &ping, 1024, &Declines)).is_err());
            block(mcp_delete(&mock, AT, None, headers, "srv-1"));
            assert!(mock.seen().is_empty(), "nothing sent: {headers:?}");
        }
        // The second hold, on its own: never beside or in place of one the
        // request carries, in any case, even one no list names.
        for (on, name) in [("Authorization", "authorization"), ("x-api-key", "x-api-key"), ("mcp-session-id", "Mcp-Session-Id"), ("x-own", "X-Own"), ("accept", "host")] {
            let mut headers = vec![(on.to_owned(), "its own".to_owned())];
            assert!(add_new_headers(&mut headers, &one(name, "on")).unwrap_err().contains("sets itself"), "{name}");
            assert_eq!(headers, [(on.to_owned(), "its own".to_owned())], "{name}");
        }
    }

    /// A name or value HTTP cannot carry never reaches the wire, whatever
    /// made the request.
    #[tokio::test]
    async fn a_header_http_cannot_carry_is_never_written() {
        use tokio::io::AsyncReadExt;
        for (name, value) in [("x-a", "1\r\nx-evil: 1"), ("x-a", "1\n"), ("x-a\r\nx-evil", "1"), ("x a", "1"), ("", "1")] {
            let (ours, mut theirs) = tokio::io::duplex(4096);
            let request = HttpRequest { method: "POST", url: "https://mcp.example.com/mcp".into(), headers: vec![(name.into(), value.into())], body: Vec::new() };
            let why = exchange(ours, request, "mcp.example.com", "/mcp", RESPONSE_MOST, "mcp.example.com").await.unwrap_err();
            assert!(why.contains("cannot be called") && !why.contains("evil"), "{why}");
            let mut written = Vec::new();
            tokio::time::timeout(Duration::from_secs(5), theirs.read_to_end(&mut written)).await.expect("let go").unwrap();
            assert!(written.is_empty(), "{name:?}: {value:?}");
        }
    }

    /// An API key's Read-only grant is held by its allowlist alone, whatever
    /// the server annotates (Browser Use Cloud annotates nothing): a write
    /// off the list, or a listed one annotated destructive, is refused; above
    /// Read-only, every tool the model may see.
    #[test]
    fn an_api_keys_read_only_grant_is_held_by_its_allowlist() {
        let tools = vec![
            tool("run_session", Value::Null, Value::Null),
            tool("get_session", Value::Null, Value::Null),
            tool("list_sessions", json!({ "readOnlyHint": true }), Value::Null),
            tool("stop_session", json!({ "readOnlyHint": true }), Value::Null),
            tool("wipe", json!({ "readOnlyHint": true, "destructiveHint": true }), Value::Null),
            tool("hidden", Value::Null, json!({ "ui": { "visibility": ["app"] } })),
        ];
        let allow = vec!["get_session".to_owned(), "list_sessions".into(), "wipe".into(), "hidden".into()];
        let read_only = ToolPolicy::for_api_key(CapabilityTier::ReadOnly, Some(allow.as_slice()));
        assert_eq!(names(&tools_for_model(&json!({ "tools": tools }), &read_only).unwrap()), vec!["get_session", "list_sessions"]);
        for refused in ["run_session", "stop_session", "wipe", "hidden", "unknown"] {
            assert!(authorize_tool_call(refused, &tools, &read_only).is_err(), "{refused}");
        }
        assert!(authorize_tool_call("get_session", &tools, &read_only).is_ok(), "unannotated, but listed");
        // No allowlist: annotations hold it.
        let annotated = ToolPolicy::for_api_key(CapabilityTier::ReadOnly, None);
        assert_eq!(names(&tools_for_model(&json!({ "tools": tools }), &annotated).unwrap()), vec!["list_sessions", "stop_session"]);
        assert!(!annotated.read_only_scopes_verified(), "a key carries no scopes");
        let standard = ToolPolicy::for_api_key(CapabilityTier::Standard, Some(allow.as_slice()));
        assert_eq!(names(&tools_for_model(&json!({ "tools": tools }), &standard).unwrap()), vec!["run_session", "get_session", "list_sessions", "stop_session", "wipe"]);
        // An allowlist only ever narrows scope-held grants.
        let scoped = ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &["r".to_owned()], &GrantedScope::Unsaid, &["r".to_owned()]);
        assert_eq!(names(&tools_for_model(&json!({ "tools": tools }), &scoped).unwrap()).len(), 5);
    }

    /// The tools `runtime.tier_tools` tests its grants on: two reads, a
    /// write, a destructive one, an unannotated read and an app's control.
    fn tiered_tools() -> Vec<Value> {
        vec![
            tool("read_a", json!({ "readOnlyHint": true }), Value::Null),
            tool("admin_read_c", json!({ "readOnlyHint": true }), Value::Null),
            tool("write_b", Value::Null, Value::Null),
            tool("drop_d", json!({ "destructiveHint": true }), Value::Null),
            tool("plain_e", Value::Null, Value::Null),
            tool("hidden", json!({ "readOnlyHint": true }), json!({ "ui": { "visibility": ["app"] } })),
        ]
    }

    fn listed(tools: &[Value], policy: &ToolPolicy) -> Vec<String> {
        names(&tools_for_model(&json!({ "tools": tools }), policy).unwrap())
    }

    fn words(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// A level's ceiling holds at every level: Standard and Admin list and
    /// call only what it names, writes and destructive tools included, and
    /// never a tool hidden from the model.
    #[test]
    fn tier_tools_hold_standard_and_admin_to_their_lists() {
        let tools = tiered_tools();
        let ceiling = words(&["read_a", "write_b", "drop_d", "hidden"]);
        for tier in [CapabilityTier::Standard, CapabilityTier::Admin] {
            let policy = ToolPolicy::standard();
            let policy = ToolPolicy { tier, ..policy }.with_tier_tools(None, Some(&ceiling));
            assert_eq!(listed(&tools, &policy), vec!["read_a", "write_b", "drop_d"], "{tier:?}");
            for allowed in ["read_a", "write_b", "drop_d"] {
                assert!(authorize_tool_call(allowed, &tools, &policy).is_ok(), "{tier:?} {allowed}");
            }
            for refused in ["admin_read_c", "plain_e", "hidden", "unknown"] {
                assert!(authorize_tool_call(refused, &tools, &policy).is_err(), "{tier:?} {refused}");
            }
            // Under every sign-in: scopes, annotations or a key.
            for policy in [
                ToolPolicy::new(tier, ReadOnlyEnforcement::Both, &[], &GrantedScope::Unsaid, &[]),
                ToolPolicy::new(tier, ReadOnlyEnforcement::OauthScopes, &[], &GrantedScope::Unsaid, &[]),
                ToolPolicy::for_api_key(tier, Some(&words(&["read_a"]))),
            ] {
                assert_eq!(listed(&tools, &policy.with_tier_tools(None, Some(&ceiling))), vec!["read_a", "write_b", "drop_d"], "{tier:?}");
            }
        }
        // An empty ceiling refuses everything.
        let none = ToolPolicy::standard().with_tier_tools(None, Some(&[]));
        assert!(listed(&tools, &none).is_empty());
        // No ceiling: as before, every tool the model may see.
        assert_eq!(listed(&tools, &ToolPolicy::standard().with_tier_tools(None, None)), vec!["read_a", "admin_read_c", "write_b", "drop_d", "plain_e"]);
    }

    /// The critical one: a `standard`-only list (`read_only` left out) holds
    /// a Read-only grant to it too, and never lets a write it names through
    /// there: `write_b` is still held by annotations or scopes, and
    /// `admin_read_c`, a read off the list, is refused by the ceiling.
    #[test]
    fn a_standard_ceiling_alone_never_widens_read_only() {
        let tools = tiered_tools();
        let standard = words(&["read_a", "write_b", "drop_d"]);
        let annotated = ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::ToolAnnotations, &[], &GrantedScope::Unsaid, &[]).with_tier_tools(None, Some(&standard));
        assert_eq!(listed(&tools, &annotated), vec!["read_a"]);
        for refused in ["write_b", "drop_d", "admin_read_c", "plain_e", "hidden"] {
            assert!(authorize_tool_call(refused, &tools, &annotated).is_err(), "{refused}");
        }
        // Scopes verified: the ceiling still holds, and so do annotations
        // under `both`.
        let read = vec!["r".to_owned()];
        let scoped = ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &read, &GrantedScope::Unsaid, &read).with_tier_tools(None, Some(&standard));
        assert!(scoped.read_only_scopes_verified());
        assert_eq!(listed(&tools, &scoped), vec!["read_a", "write_b", "drop_d"], "scopes hold the grant; the ceiling holds the names");
        assert!(authorize_tool_call("admin_read_c", &tools, &scoped).is_err(), "off the ceiling");
        let both = ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::Both, &read, &GrantedScope::Unsaid, &read).with_tier_tools(None, Some(&standard));
        assert_eq!(listed(&tools, &both), vec!["read_a"]);
        // Scopes not verified: nothing, ceiling or not.
        let unverified = ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &["w".to_owned()], &GrantedScope::Unsaid, &read).with_tier_tools(None, Some(&standard));
        assert!(listed(&tools, &unverified).is_empty());
        let both_unverified = ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::Both, &["w".to_owned()], &GrantedScope::Unsaid, &read).with_tier_tools(None, Some(&standard));
        assert!(listed(&tools, &both_unverified).is_empty());
        // A key with annotations: the same as `tool_annotations`.
        let key = ToolPolicy::for_api_key(CapabilityTier::ReadOnly, None).with_tier_tools(None, Some(&standard));
        assert_eq!(listed(&tools, &key), vec!["read_a"]);
    }

    /// A Read-only allowlist (`tier_tools.read_only`) is the list of reads:
    /// an unannotated read it names is called, a destructive one never; and
    /// scopes still hold the grant where the manifest says so.
    #[test]
    fn a_read_only_list_is_the_list_of_reads_never_a_destructive_one() {
        let tools = tiered_tools();
        let read_only = words(&["read_a", "plain_e", "drop_d"]);
        let annotated = ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::ToolAnnotations, &[], &GrantedScope::Unsaid, &[]).with_tier_tools(Some(&read_only), Some(&read_only));
        assert_eq!(listed(&tools, &annotated), vec!["read_a", "plain_e"]);
        assert!(authorize_tool_call("drop_d", &tools, &annotated).is_err(), "listed, yet destructive");
        assert!(authorize_tool_call("admin_read_c", &tools, &annotated).is_err(), "annotated a read, yet off the list");
        let read = vec!["r".to_owned()];
        let scoped = ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &read, &GrantedScope::Unsaid, &read).with_tier_tools(Some(&read_only), Some(&read_only));
        assert_eq!(listed(&tools, &scoped), vec!["read_a", "plain_e"]);
        let both = ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::Both, &read, &GrantedScope::Unsaid, &read).with_tier_tools(Some(&read_only), Some(&read_only));
        assert_eq!(listed(&tools, &both), vec!["read_a"], "both: annotated reads alone");
        let unverified = ToolPolicy::new(CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes, &["w".to_owned()], &GrantedScope::Unsaid, &read).with_tier_tools(Some(&read_only), Some(&read_only));
        assert!(listed(&tools, &unverified).is_empty());
        // At Standard the Read-only list says nothing: the ceiling alone.
        let standard = ToolPolicy::standard().with_tier_tools(Some(&read_only), Some(&words(&["read_a", "drop_d"])));
        assert_eq!(listed(&tools, &standard), vec!["read_a", "drop_d"]);
    }

    /// Lists only ever narrow: a second list is kept to the tools both
    /// name, a key's own allowlist included, and `None` keeps what is held.
    #[test]
    fn tier_tools_only_ever_narrow() {
        let tools = tiered_tools();
        let key = ToolPolicy::for_api_key(CapabilityTier::ReadOnly, Some(&words(&["read_a", "plain_e"])));
        assert_eq!(listed(&tools, &key), vec!["read_a", "plain_e"]);
        let narrowed = key.clone().with_tier_tools(Some(&words(&["plain_e", "admin_read_c"])), None);
        assert_eq!(listed(&tools, &narrowed), vec!["plain_e"], "never admin_read_c: the key's list did not name it");
        assert_eq!(key.clone().with_tier_tools(None, None), key, "nothing given: as it was");
        let twice = ToolPolicy::standard().with_tier_tools(None, Some(&words(&["read_a", "write_b"]))).with_tier_tools(None, Some(&words(&["write_b", "drop_d"])));
        assert_eq!(listed(&tools, &twice), vec!["write_b"]);
        let kept = twice.clone().with_tier_tools(None, None);
        assert_eq!(kept, twice);
        // Shared lists are kept as they are, never copied, and narrow alike.
        let shared: Arc<[String]> = Arc::from(words(&["read_a", "write_b"]));
        let arc = ToolPolicy::standard().with_tier_tools_arc(None, Some(&shared));
        assert!(arc.tier_tools.as_ref().is_some_and(|held| Arc::ptr_eq(held, &shared)), "not copied");
        assert_eq!(arc, ToolPolicy::standard().with_tier_tools(None, Some(&shared[..])));
        let again = arc.clone().with_tier_tools_arc(None, Some(&shared));
        assert!(again.tier_tools.as_ref().is_some_and(|held| Arc::ptr_eq(held, &shared)), "the same list again: as it was");
        let narrower = arc.with_tier_tools_arc(None, Some(&Arc::from(words(&["write_b", "drop_d"]))));
        assert_eq!(listed(&tools, &narrower), vec!["write_b"]);
    }
}
