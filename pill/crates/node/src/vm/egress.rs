//! The egress proxy of a harness that runs in its thread's VM
//! (`pill/docs/microvm.md`, "The egress proxy").
//!
//! A harness's credentials (an API key, an OAuth token, a gateway turn
//! token) never enter the VM. `pill-node vm-exec --harness` takes them out of
//! what the guest is given ([`plan`]) and puts in their place an address on
//! the VM's gateway (`http://192.168.127.1:7422/<route>`) and a placeholder
//! made for this run alone. The guest's requests to that address reach this
//! proxy, on the machine, through `pill-vm-net`'s egress port and a unix
//! socket in the VM's folder. The proxy:
//!
//! - takes only `/<route>/...` of a route it was given, and only the
//!   inference endpoints of that route's kind ([`Allow`]): no absolute-form
//!   request, no `CONNECT` (but for Antigravity on a Google account,
//!   `super::intercept`), no upgrade, no `..` in a path;
//! - takes a request only with the run's placeholder in the header the
//!   credential goes in, and strips every credential header the guest sent;
//! - sends it to the route's origin alone, with the real credential added
//!   there and nowhere else. A provider's own address is reached over HTTPS
//!   at a public address only (never loopback, link-local or cloud metadata,
//!   a private range, the tailnet, whatever a name resolves to); an address
//!   the machine's own settings name (pill's gateway, which may be plain
//!   HTTP on the tailnet) is reached as named, at that origin alone;
//! - never follows a redirect: the answer goes back to the guest as it came,
//!   and whatever the guest asks of the place it names goes out without
//!   credentials, under the VM's network policy, like any connection.
//!
//! A harness on its own account ([`SignIn`]) holds no variable to replace: its
//! sign-in is a file in its home on the machine. The proxy reads that file for
//! each request and adds its access token, so one the hub renews meanwhile is
//! the one sent. Nothing of the file enters the VM, its refresh token (if any)
//! is never read, and a sign-in that has lapsed is refused, saying to sign in
//! again: this proxy renews none. (But Antigravity's own, where the hub gave it
//! one to renew with: its server renews it on the machine, and here this proxy
//! does, for itself alone.)

use std::collections::{BTreeMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::Frame;
use hyper::header::{HeaderName, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use pill_platform::sealed_root::FileIdentity;
use pill_proto::sandbox_tunnel::{connection_names, is_one_hop};

/// The guest's address for the proxy: the gateway's egress port
/// (`pill-vm-net`, `vnet.EgressPort`).
pub const GUEST_ENDPOINT: &str = "http://192.168.127.1:7422";

/// The gateway's address, which the guest must reach directly, never
/// through a proxy the machine's variables name.
pub const GUEST_GATEWAY: &str = "192.168.127.1";

/// The largest request body passed on.
pub const BODY_MOST: usize = 16 << 20;

/// MCP servers there is always room for, however few a run was given.
const MCP_SERVERS_LEAST: usize = 16;

/// Calls answered at once beyond one for each server (each is opened with one,
/// as the run starts). With [`MCP_SERVERS_LEAST`], a run has room for as many
/// as the hub passes on for one thread.
const MCP_CALLS_SPARE: usize = 16;
const _: () = assert!(Most::of(0).calls >= pill_proto::skills_mcp::MCP_PROXY_PER_THREAD_MOST);

/// Streams open at once beyond one for each server: one opened again before the
/// one it is for has been let go.
const MCP_STREAMS_SPARE: usize = 4;

/// Messages that ask nothing (a call's cancelling, a session's end) passed on
/// at once while every call's place is taken: they are what frees one.
const MCP_NOTES_MOST: usize = 4;

/// The largest body such a message is known by.
const MCP_NOTE_BODY_MOST: usize = 64 << 10;

/// Connections left for the run's model requests with every tunnel, MCP call,
/// MCP stream and message there may be open.
const MODEL_CONNECTIONS_LEAST: usize = 16;

/// Connections served at once for a run of no more than [`MCP_SERVERS_LEAST`]
/// MCP servers ([`Most`]); more are closed at once.
pub const CONNECTIONS_MOST: usize = Most::of(0).connections;

/// What one run's proxy serves at once, by the MCP servers the run was given:
/// the machine says how many, never the guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Most {
    /// Calls of them (a `POST` or a `DELETE` to `/mcp/`) answered at once; one
    /// more is told `503`. A call may wait an hour for its answer, so these
    /// have a cap of their own, below the connections'.
    calls: usize,
    /// Streams of a server's own messages (a `GET` to `/mcp/`) open at once;
    /// one more is told `503`. A harness may hold one for each server as long
    /// as it runs, so they never take a call's place.
    streams: usize,
    /// Connections, of every kind; one more is closed at once.
    connections: usize,
}

impl Most {
    const fn of(servers: usize) -> Self {
        let servers = if servers > MCP_SERVERS_LEAST { servers } else { MCP_SERVERS_LEAST };
        let (calls, streams) = (servers + MCP_CALLS_SPARE, servers + MCP_STREAMS_SPARE);
        Self { calls, streams, connections: super::intercept::TUNNELS_MOST + calls + streams + MCP_NOTES_MOST + MODEL_CONNECTIONS_LEAST }
    }
}

/// How long the rest of a request told `503` is read for, and let go, so that
/// the answer is not lost with a connection closed on unread bytes.
const REFUSED_READ_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// How long a request's head may take to arrive.
pub const HEADER_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// An endpoint a route takes: these methods, at this path (below the
/// route's base), and with `under` what is below it too.
#[derive(Clone, Copy, Debug)]
pub struct Allow {
    methods: &'static [&'static str],
    path: &'static str,
    under: bool,
}

const fn allow(methods: &'static [&'static str], path: &'static str) -> Allow {
    Allow { methods, path, under: false }
}

const fn allow_under(methods: &'static [&'static str], path: &'static str) -> Allow {
    Allow { methods, path, under: true }
}

/// Claude Code's: messages and counting their tokens (not their batches),
/// the old completions, the models.
const ANTHROPIC_ALLOWED: &[Allow] = &[allow(&["POST"], "v1/messages"), allow(&["POST"], "v1/messages/count_tokens"), allow(&["POST"], "v1/complete"), allow_under(&["GET"], "v1/models")];

/// The OpenAI API's and Codex's (its standalone web search too), with and
/// without a `v1` the base already holds (pill's gateway: `{address}/v1`).
const OPENAI_ALLOWED: &[Allow] = &[
    allow_under(&["POST"], "v1/responses"),
    allow(&["POST"], "v1/chat/completions"),
    allow(&["POST"], "v1/completions"),
    allow(&["POST"], "v1/alpha/search"),
    allow_under(&["GET"], "v1/models"),
    allow_under(&["POST"], "responses"),
    allow(&["POST"], "chat/completions"),
    allow(&["POST"], "completions"),
    allow(&["POST"], "alpha/search"),
    allow_under(&["GET"], "models"),
];

/// Pill's gateway's, for a harness that speaks more than one of its wires, or
/// the one its model is served in: Anthropic's, OpenAI's and Gemini's.
const GATEWAY_ALLOWED: &[Allow] = &[
    allow(&["POST"], "v1/messages"),
    allow(&["POST"], "v1/messages/count_tokens"),
    allow_under(&["POST"], "v1/responses"),
    allow(&["POST"], "v1/chat/completions"),
    allow(&["POST"], "v1/alpha/search"),
    allow_under(&["GET"], "v1/models"),
    allow_under(&["GET", "POST"], "v1beta/models"),
];

/// Muse Code's: the Responses API, and the models of it.
const MUSE_ALLOWED: &[Allow] = &[allow_under(&["POST"], "v1/responses"), allow(&["POST"], "v1/chat/completions"), allow_under(&["GET"], "v1/models")];

/// What Muse Code asks at the root of its server, whatever the address it was
/// given has below it: the models of its account.
const MUSE_AT_ROOT: &[Allow] = &[allow(&["GET"], "muse-code/models")];

/// OpenCode's on its account: what its console says of the org, and the models
/// of its two plans in each of their wires.
const OPENCODE_ALLOWED: &[Allow] = &[
    allow(&["GET"], "console/api/v2/config"),
    allow(&["GET"], "console/api/orgs"),
    allow(&["GET"], "console/api/user"),
    allow_under(&["POST"], "zen/v1/responses"),
    allow(&["POST"], "zen/v1/messages"),
    allow(&["POST"], "zen/v1/chat/completions"),
    allow_under(&["GET", "POST"], "zen/v1/models"),
    allow_under(&["POST"], "zen/go/v1/responses"),
    allow(&["POST"], "zen/go/v1/messages"),
    allow(&["POST"], "zen/go/v1/chat/completions"),
    allow_under(&["GET", "POST"], "zen/go/v1/models"),
];

/// Antigravity's on a Google account: Cloud Code's own calls, as the node's
/// Cloud Code proxy takes them (`crate::antigravity_ccpa_proxy`).
const CLOUD_CODE_ALLOWED: &[Allow] = &[Allow { methods: &["GET", "POST"], path: "v1internal", under: true }, Allow { methods: &["POST"], path: "v1internal:", under: false }];

/// Grok's, on its key's address and its account's alike. (Who is signed in and
/// what its app shows of them are not asked for: it goes on without.)
const GROK_ALLOWED: &[Allow] = &[allow_under(&["POST"], "responses"), allow(&["POST"], "chat/completions"), allow_under(&["GET"], "models")];

/// Vercel's AI Gateway, as fx asks it.
const FX_ALLOWED: &[Allow] = &[allow(&["POST"], "v4/ai/language-model"), allow(&["GET"], "coding-agent/v1/models")];

/// Devin's: a model's answer, its models, its team's settings, and who is signed
/// in, without which it starts no session. Those alone, as
/// the real key goes in the body too ([`with_key_in_metadata`]): each was seen to
/// hold it in that one field. In a call whose field 1 is anything else the guest
/// could have the key said back to it.
const DEVIN_ALLOWED: &[Allow] = &[
    allow(&["POST"], "exa.api_server_pb.ApiServerService/GetChatMessage"),
    allow(&["POST"], "exa.api_server_pb.ApiServerService/GetCliModelConfigs"),
    allow(&["POST"], "exa.seat_management_pb.SeatManagementService/GetCliTeamSettings"),
    allow(&["POST"], "exa.seat_management_pb.SeatManagementService/GetUserStatus"),
];

/// Cursor's: its two halves of a conversation, what its account and team are
/// held to, and the two that take the key itself ([`Trades`]).
const CURSOR_ALLOWED: &[Allow] = &[
    allow(&["POST"], CURSOR_EXCHANGE),
    allow(&["GET"], CURSOR_MODELS),
    allow(&["POST"], "agent.v1.AgentService/RunSSE"),
    allow(&["POST"], "aiserver.v1.BidiService/BidiAppend"),
    allow(&["POST"], "aiserver.v1.ServerConfigService/GetServerConfig"),
    allow(&["POST"], "aiserver.v1.DashboardService/GetUserPrivacyMode"),
    allow(&["POST"], "aiserver.v1.DashboardService/GetTeamAdminSettingsOrEmptyIfNotInTeam"),
];
/// Where Cursor gives a session's token for a key: asked by the proxy alone.
const CURSOR_EXCHANGE: &str = "auth/exchange_user_api_key";
const CURSOR_MODELS: &str = "v1/models";

/// Gemini's: models and what is done with one (`:generateContent`, ...).
const GEMINI_ALLOWED: &[Allow] = &[allow_under(&["GET", "POST"], "v1beta/models"), allow_under(&["GET", "POST"], "v1/models")];

impl Allow {
    /// Whether `method` at `rest` (the path below the route, no `/` first,
    /// no query) is this endpoint.
    fn takes(&self, method: &Method, rest: &str) -> bool {
        self.methods.contains(&method.as_str())
            && rest.strip_prefix(self.path).is_some_and(|after| match self.path.ends_with(':') {
                // A verb of it, by its name alone.
                true => !after.is_empty() && after.bytes().all(|b| b.is_ascii_alphanumeric()),
                false => after.is_empty() || (self.under && after.starts_with('/') && after.len() > 1),
            })
    }
}

/// A provider a harness's credentials are for.
struct Provider {
    route: &'static str,
    /// The variable that names its address, if the harness reads one.
    base_var: Option<&'static str>,
    /// Where it is when that variable is not set.
    default_base: &'static str,
    /// Credential variables, and the header each goes in.
    credentials: &'static [(&'static str, Credential)],
    allowed: &'static [Allow],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Credential {
    /// `<header>: <value>`.
    Header(&'static str),
    /// `authorization: Bearer <value>`.
    Bearer,
    /// `authorization: Basic <value>-<value>`: Devin's.
    Doubled,
}

impl Credential {
    fn header(self) -> HeaderName {
        match self {
            Credential::Header(name) => HeaderName::from_static(name),
            Credential::Bearer | Credential::Doubled => hyper::header::AUTHORIZATION,
        }
    }
    fn value(self, secret: &str) -> String {
        match self {
            Credential::Header(_) => secret.to_owned(),
            Credential::Bearer => format!("Bearer {secret}"),
            Credential::Doubled => format!("Basic {secret}-{secret}"),
        }
    }
    /// Whether a request's header holds `placeholder` as this credential.
    fn presents(self, value: &[u8], placeholder: &str) -> bool {
        let value = match self {
            Credential::Header(_) => value,
            Credential::Doubled => return constant_time_eq(value, self.value(placeholder).as_bytes()),
            Credential::Bearer => match value.get(..7) {
                Some(scheme) if scheme.eq_ignore_ascii_case(b"bearer ") => &value[7..],
                _ => return false,
            },
        };
        constant_time_eq(value, placeholder.as_bytes())
    }
}

const PROVIDERS: &[Provider] = &[
    Provider {
        route: "anthropic",
        base_var: Some("ANTHROPIC_BASE_URL"),
        default_base: "https://api.anthropic.com",
        credentials: &[("ANTHROPIC_API_KEY", Credential::Header("x-api-key")), ("ANTHROPIC_AUTH_TOKEN", Credential::Bearer), ("CLAUDE_CODE_OAUTH_TOKEN", Credential::Bearer)],
        allowed: ANTHROPIC_ALLOWED,
    },
    Provider { route: "openai", base_var: Some("OPENAI_BASE_URL"), default_base: "https://api.openai.com/v1", credentials: &[("OPENAI_API_KEY", Credential::Bearer)], allowed: OPENAI_ALLOWED },
    Provider {
        route: "gemini",
        base_var: Some("GOOGLE_GEMINI_BASE_URL"),
        default_base: "https://generativelanguage.googleapis.com",
        credentials: &[("GEMINI_API_KEY", Credential::Header("x-goog-api-key")), ("GOOGLE_API_KEY", Credential::Header("x-goog-api-key"))],
        allowed: GEMINI_ALLOWED,
    },
];

/// Codex's key for pill's gateway: the provider its `config.toml` names
/// reads it (`env_key`), and that file names the address.
pub const CODEX_KEY_VAR: &str = "PILL_MODEL_KEY";
/// The route Codex's provider is given.
const CODEX_ROUTE: &str = "codex";

/// Every variable that holds a model credential a run may carry: one of
/// these with no route means the harness cannot run in the VM.
pub fn credential_vars() -> impl Iterator<Item = &'static str> {
    PROVIDERS.iter().flat_map(|p| p.credentials.iter().map(|(var, _)| *var)).chain(std::iter::once(CODEX_KEY_VAR))
}

/// Headers a guest's request never takes upstream, whatever the route:
/// credentials it may have been handed or made up, what would pick another
/// account's organization or project, and what would say where the request
/// came from.
const STRIPPED: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "x-api-key",
    "x-goog-api-key",
    "api-key",
    "cookie",
    "openai-organization",
    "openai-project",
    "chatgpt-account-id",
    "host",
    // (And any other `x-forwarded-...`: [`stripped`].)
    "forwarded",
    "x-real-ip",
    "via",
    // Its body's, set again as it is sent. (Those of one hop: [`one_hops`].)
    "content-length",
];

/// One allowlisted origin, with what is added to every request to it.
#[derive(Clone)]
pub struct Route {
    pub name: String,
    /// The origin and base path (`https://api.anthropic.com`), no `/` last.
    pub upstream: reqwest::Url,
    /// Named by the machine's own settings (a `*_BASE_URL`, Codex's
    /// `config.toml`): reached as named, plain HTTP or a private address
    /// included. Otherwise a provider's own: HTTPS, public addresses only.
    pub configured: bool,
    inject: Vec<(HeaderName, HeaderValue)>,
    /// The account's sign-in on the machine whose credential is added, read
    /// for each request; none where `inject` holds it.
    sign_in: Option<SignIn>,
    /// What the guest must present, and in which header form.
    placeholder: String,
    presented_as: Vec<Credential>,
    allowed: &'static [Allow],
    /// What of it the guest asks at the proxy's root, and is asked at the root
    /// of its origin ([`MUSE_AT_ROOT`]).
    at_root: &'static [Allow],
    /// The credential goes in the header the guest showed its placeholder in,
    /// and in no other: Pill's gateway takes it in each wire's own.
    as_presented: bool,
    /// Its key, where a request holds it in its body too (Devin's).
    in_body: Option<String>,
    /// Its key, where that is traded for a token first (Cursor's).
    trades: Option<Trades>,
}

/// A key Cursor's own SDK trades for a session's token, which is what its calls
/// are made with. The guest makes the trade here and gets a stand-in: the token
/// Cursor gives for the key is a credential, and stays in this process.
#[derive(Clone)]
struct Trades {
    key: String,
    /// Cursor's list of models, which takes the key itself.
    models: reqwest::Url,
    /// What the guest is given for a token.
    stand_in: String,
}

impl std::fmt::Debug for Route {
    // Never the credentials.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Route")
            .field("name", &self.name)
            .field("upstream", &self.upstream.as_str())
            .field("configured", &self.configured)
            .field("inject", &self.inject.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>())
            .field("sign_in", &self.sign_in.as_ref().map(|sign_in| sign_in.of))
            .finish()
    }
}

/// What a harness's variables become in the VM.
#[derive(Debug, Default)]
pub struct Plan {
    /// Routes the proxy serves.
    pub routes: Vec<Route>,
    /// Variables the guest gets in place of the credentials: each route's
    /// address on the gateway, and its placeholder.
    pub guest_env: BTreeMap<String, String>,
    /// Files to write where the guest reads them (Codex's `config.toml`,
    /// its provider pointed at the proxy, no tool server in it).
    pub files: Vec<GuestFile>,
    /// The run needs the one address answered here ([`super::intercept`]):
    /// Antigravity on a Google account, and no other.
    pub intercepts: bool,
    /// Credentials kept out with no route made for them, and why.
    pub refused: Vec<(String, String)>,
    /// Why the harness has no way to its own provider, when it has none
    /// ([`plan_for`]): it does not start, whatever other routes there are.
    pub without: Option<String>,
}

/// Where Codex's settings are on the machine, and where the guest gets its
/// own copy (a folder the VM shares at the same path).
#[derive(Clone, Debug)]
pub struct CodexHomes {
    /// `config.toml` as the machine's harness home holds it.
    pub config: String,
    /// The folder the guest shares (its `TMPDIR`), where the copy's own
    /// folder is made.
    pub root: std::path::PathBuf,
    /// That folder's name: one of this run's own, never one already there.
    pub dir: String,
}

impl CodexHomes {
    /// The guest's `CODEX_HOME`.
    pub fn guest_home(&self) -> std::path::PathBuf {
        super::paths::below_in_guest(&self.root, &[&self.dir]).into()
    }
}

/// A file the guest is given: `body` as `<root>/<dir>/<name>`, made by
/// names in `root` (a folder the guest can write), never through a path the
/// guest could have turned into a link (`exec::write_guest_file_no_follow`).
#[derive(Clone, Debug)]
pub struct GuestFile {
    pub root: std::path::PathBuf,
    pub dir: String,
    pub name: String,
    pub body: String,
}

impl GuestFile {
    pub fn path(&self) -> std::path::PathBuf {
        super::paths::below_in_guest(&self.root, &[&self.dir, &self.name]).into()
    }
}

/// Routes for the credentials among `vars`, and what the guest gets in
/// their place. `endpoint` is the proxy's address as the guest reaches it.
pub fn plan(vars: &BTreeMap<String, String>, endpoint: &str) -> Plan {
    plan_with(vars, endpoint, None)
}

/// [`plan`], with Codex's settings when the run holds its key.
pub fn plan_with(vars: &BTreeMap<String, String>, endpoint: &str, codex: Option<&CodexHomes>) -> Plan {
    let mut out = Plan::default();
    let endpoint = endpoint.trim_end_matches('/');
    for provider in PROVIDERS {
        let held: Vec<(&str, Credential, &String)> = provider.credentials.iter().filter_map(|(var, how)| vars.get(*var).filter(|v| !v.trim().is_empty()).map(|v| (*var, *how, v))).collect();
        if held.is_empty() {
            continue;
        }
        let configured = provider.base_var.and_then(|var| vars.get(var)).map(|v| v.trim()).filter(|v| !v.is_empty());
        let upstream = match configured {
            Some(base) => configured_upstream(base),
            None => allowed_upstream(provider.default_base),
        };
        let upstream = match upstream {
            Ok(url) => url,
            Err(why) => {
                for (var, _, _) in &held {
                    out.refused.push(((*var).to_owned(), format!("{}: {why}", provider.route)));
                }
                continue;
            }
        };
        let placeholder = format!("pill-vm-{}-{}", provider.route, uuid::Uuid::new_v4().simple());
        let mut inject = Vec::new();
        let mut presented_as = Vec::new();
        for (var, how, secret) in &held {
            let Ok(mut value) = HeaderValue::from_str(&how.value(secret.trim())) else {
                out.refused.push(((*var).to_owned(), format!("{}: the value cannot be a header", provider.route)));
                continue;
            };
            value.set_sensitive(true);
            if !inject.iter().any(|(n, _): &(HeaderName, HeaderValue)| *n == how.header()) {
                inject.push((how.header(), value));
            }
            if !presented_as.contains(how) {
                presented_as.push(*how);
            }
            out.guest_env.insert((*var).to_owned(), placeholder.clone());
        }
        if inject.is_empty() {
            continue;
        }
        if let Some(var) = provider.base_var {
            out.guest_env.insert(var.to_owned(), format!("{endpoint}/{}", provider.route));
        }
        out.routes.push(Route { name: provider.route.to_owned(), upstream, configured: configured.is_some(), inject, placeholder, presented_as, allowed: provider.allowed, sign_in: None, at_root: &[], as_presented: false, in_body: None, trades: None });
    }
    if let Some(key) = vars.get(CODEX_KEY_VAR).map(|k| k.trim()).filter(|k| !k.is_empty()) {
        match codex.ok_or_else(|| "its settings (CODEX_HOME's config.toml) are not where the VM can be given them".to_owned()).and_then(|homes| codex_route(CODEX_KEY_VAR, key, homes, endpoint)) {
            Ok((route, file)) => {
                out.guest_env.insert(CODEX_KEY_VAR.to_owned(), route.placeholder.clone());
                out.guest_env.insert("CODEX_HOME".to_owned(), super::paths::below_in_guest(&file.root, &[&file.dir]));
                out.files.push(file);
                out.routes.push(route);
            }
            Err(why) => out.refused.push((CODEX_KEY_VAR.to_owned(), format!("{CODEX_ROUTE}: {why}"))),
        }
    }
    out
}

/// Codex's route, from the provider its `config.toml` picks (which must read
/// its key from `var`), and the guest's copy of that file: the
/// provider's address the proxy's, and no tool server (they are programs of
/// the machine, and their settings carry its keys).
fn codex_route(var: &str, key: &str, homes: &CodexHomes, endpoint: &str) -> Result<(Route, GuestFile), String> {
    let mut doc: toml_edit::DocumentMut = homes.config.parse().map_err(|err| format!("its config.toml: {err}"))?;
    let provider = doc.get("model_provider").and_then(|v| v.as_str()).ok_or("its config.toml names no model_provider")?.to_owned();
    let table = doc.get("model_providers").and_then(|t| t.get(&provider)).ok_or_else(|| format!("its config.toml has no [model_providers.{provider}]"))?;
    if table.get("env_key").and_then(|v| v.as_str()) != Some(var) {
        return Err(format!("its provider {provider} does not read {var}"));
    }
    let base = table.get("base_url").and_then(|v| v.as_str()).ok_or_else(|| format!("its provider {provider} names no base_url"))?;
    let upstream = configured_upstream(base)?;
    doc.remove("mcp_servers");
    if let Some(providers) = doc.get_mut("model_providers").and_then(|t| t.as_table_like_mut()) {
        for (_, entry) in providers.iter_mut() {
            if let Some(entry) = entry.as_table_like_mut() {
                // What else may carry a credential: none of it goes in.
                for secretive in ["experimental_bearer_token", "http_headers", "env_http_headers", "query_params"] {
                    entry.remove(secretive);
                }
            }
        }
    }
    doc["model_providers"][provider.as_str()]["base_url"] = toml_edit::value(format!("{endpoint}/{CODEX_ROUTE}"));
    let Ok(mut value) = HeaderValue::from_str(&Credential::Bearer.value(key)) else {
        return Err("its key cannot be a header".into());
    };
    value.set_sensitive(true);
    let placeholder = format!("pill-vm-{CODEX_ROUTE}-{}", uuid::Uuid::new_v4().simple());
    let route = Route {
        name: CODEX_ROUTE.to_owned(),
        upstream,
        configured: true,
        inject: vec![(Credential::Bearer.header(), value)],
        placeholder,
        presented_as: vec![Credential::Bearer],
        allowed: OPENAI_ALLOWED,
        sign_in: None,
        at_root: &[],
        as_presented: false,
        in_body: None,
        trades: None,
    };
    Ok((route, GuestFile { root: homes.root.clone(), dir: homes.dir.clone(), name: "config.toml".into(), body: doc.to_string() }))
}

/// The key OpenAI's own programs read. Codex does not, by itself (0.179.0 is not
/// signed in with it alone, and beside a ChatGPT account runs on the account):
/// only where the provider its settings pick says it does.
const OPENAI_KEY_VAR: &str = "OPENAI_API_KEY";

/// Whether the provider Codex's settings pick reads its key from `var`.
fn codex_reads(config: &str, var: &str) -> bool {
    let Ok(doc) = config.parse::<toml_edit::DocumentMut>() else { return false };
    doc.get("model_provider").and_then(|v| v.as_str()).and_then(|provider| doc.get("model_providers")?.get(provider)?.get("env_key")?.as_str()).is_some_and(|key| key == var)
}

// --- a harness on its own account ---------------------------------------------

/// Whose sign-in it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AccountOf {
    Claude,
    Codex,
    /// A Codex of its own on a ChatGPT account, by its own name.
    CodexSecurity,
    Muse,
    OpenCode,
    Antigravity,
    Grok,
}

impl AccountOf {
    fn name(self) -> &'static str {
        match self {
            AccountOf::Claude => "Claude",
            AccountOf::Codex => "ChatGPT",
            AccountOf::CodexSecurity => "Codex Security",
            AccountOf::Muse => "Muse",
            AccountOf::OpenCode => "OpenCode",
            AccountOf::Antigravity => "Antigravity",
            AccountOf::Grok => "Grok",
        }
    }

    /// Why there is no sign-in to use, in words for the person. `keychain`: it
    /// has no file on a Mac, where Claude Code itself keeps its sign-in in the
    /// Keychain, which is not looked in.
    fn not_signed_in(self, keychain: bool) -> String {
        let name = self.name();
        if keychain && self == AccountOf::Claude {
            return format!("{name} is not signed in with an account its Isolated VM can use: a sign-in kept only in this Mac's Keychain cannot be used there yet. Connect your Claude account or an API key in Pill's settings, or use a thread that is not isolated");
        }
        format!("{name} is not signed in on this machine with an account its Isolated VM can use: sign in to it again in Pill's settings, or give it an API key")
    }
}

/// The most a sign-in's file holds.
const SIGN_IN_MOST: u64 = 1 << 20;

/// Where Codex on a ChatGPT account reaches its models.
const CHATGPT_BASE: &str = "https://chatgpt.com/backend-api/codex";

/// A harness's own account on this machine: the file its sign-in is in, as the
/// hub's grant writes it (`crate::grants`) or the harness's own login did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignIn {
    of: AccountOf,
    file: std::path::PathBuf,
}

/// Codex Security, which runs on a Codex of its own with Codex's settings.
pub const CODEX_SECURITY: &str = "codex-security";

/// The program a harness is run as, by its name or its path.
pub fn program_of(harness: &str) -> &str {
    std::path::Path::new(harness).file_name().and_then(|name| name.to_str()).unwrap_or(harness)
}

/// The home of a harness's own, of a run with `vars`: the one `var` names, else `own`
/// in the person's.
pub fn home_of_run(vars: &BTreeMap<String, String>, var: &str, own: &str) -> Option<std::path::PathBuf> {
    let said = |name: &str| vars.get(name).filter(|dir| !dir.is_empty()).map(std::path::PathBuf::from);
    said(var).or_else(|| ["HOME", "USERPROFILE"].into_iter().find_map(said).map(|home| home.join(own)))
}

impl SignIn {
    /// Where the sign-in of `harness` is for a run with `vars`: in the home
    /// they name, else in the person's own. None for a harness whose account
    /// the proxy does not know.
    fn of_run(harness: &str, vars: &BTreeMap<String, String>) -> Option<Self> {
        let dir = |var: &str, own: &str| home_of_run(vars, var, own);
        match program_of(harness) {
            "claude" => Some(Self { of: AccountOf::Claude, file: dir("CLAUDE_CONFIG_DIR", ".claude")?.join(".credentials.json") }),
            "codex" => Some(Self { of: AccountOf::Codex, file: dir("CODEX_HOME", ".codex")?.join("auth.json") }),
            // Its driver starts it with a home of its own, never the person's.
            CODEX_SECURITY => Some(Self { of: AccountOf::CodexSecurity, file: dir("CODEX_HOME", ".codex-security")?.join("auth.json") }),
            "muse" => Some(Self { of: AccountOf::Muse, file: dir("XDG_CONFIG_HOME", ".config")?.join("muse").join("auth.json") }),
            // The hub's, as the node was given it: what OpenCode itself keeps is
            // in its database, which is not read.
            "opencode" => Some(Self { of: AccountOf::OpenCode, file: dir("XDG_STATE_HOME", ".local/state")?.join("pill-opencode-grant.json") }),
            "agy_acp_server" => Some(Self { of: AccountOf::Antigravity, file: dir("GEMINI_HOME", ".gemini")?.join("antigravity-acp").join("acp_token.json") }),
            "grok" => Some(Self { of: AccountOf::Grok, file: dir("GROK_HOME", ".grok")?.join("auth.json") }),
            _ => None,
        }
    }

    /// What is added to a request now, or why nothing can be, in words for the
    /// person: never a path, nor anything of the file's.
    fn headers(&self, now_ms: i64) -> Result<Vec<(HeaderName, HeaderValue)>, String> {
        self.headers_of(&self.read()?, now_ms)
    }

    /// The file, as it is now.
    fn read(&self) -> Result<serde_json::Value, String> {
        use std::io::Read;
        let none = || self.of.not_signed_in(cfg!(target_os = "macos") && !self.file.exists());
        let mut text = String::new();
        std::fs::File::open(&self.file).and_then(|file| file.take(SIGN_IN_MOST).read_to_string(&mut text)).map_err(|_| none())?;
        serde_json::from_str(&text).map_err(|_| none())
    }

    fn headers_of(&self, whole: &serde_json::Value, now_ms: i64) -> Result<Vec<(HeaderName, HeaderValue)>, String> {
        let name = self.of.name();
        let none = || self.of.not_signed_in(cfg!(target_os = "macos") && !self.file.exists());
        let said = |at: &serde_json::Value| at.as_str().map(str::trim).filter(|said| !said.is_empty()).map(str::to_owned);
        let (access, lapses, account) = match self.of {
            AccountOf::Claude => {
                let held = &whole["claudeAiOauth"];
                (said(&held["accessToken"]), held["expiresAt"].as_i64(), None)
            }
            AccountOf::Codex | AccountOf::CodexSecurity => {
                let held = &whole["tokens"];
                let access = said(&held["access_token"]);
                let claims = access.as_deref().and_then(jwt_claims).unwrap_or_default();
                let account = said(&held["account_id"]).or_else(|| said(&claims["https://api.openai.com/auth"]["chatgpt_account_id"]));
                (access, claims["exp"].as_i64().and_then(|s| s.checked_mul(1000)), account)
            }
            // A key, which the hub mints and puts another in the place of.
            AccountOf::Muse => (said(&whole["providers"]["meta"]["api_key"]), None, None),
            AccountOf::OpenCode => (said(&whole["access"]), whole["expires"].as_i64(), None),
            AccountOf::Antigravity => (said(&whole["token"]).or_else(|| said(&whole["access_token"])), whole["expiry"].as_str().and_then(crate::past::rfc3339), None),
            AccountOf::Grok => {
                let (_, held) = grok_sign_in(whole).unwrap_or_default();
                (said(&held["key"]), held["expires_at"].as_str().and_then(crate::past::rfc3339), None)
            }
        };
        let access = access.ok_or_else(none)?;
        if lapses.is_some_and(|at| at <= now_ms) {
            return Err(format!("{name}'s sign-in on this machine has lapsed, and none is renewed from an Isolated VM: sign in to it again in Pill's settings, then send your message again"));
        }
        let secret = |text: &str| {
            let mut value = HeaderValue::from_str(text).map_err(|_| none())?;
            value.set_sensitive(true);
            Ok::<_, String>(value)
        };
        let mut headers = vec![(hyper::header::AUTHORIZATION, secret(&Credential::Bearer.value(&access))?)];
        if let Some(account) = account {
            headers.push((HeaderName::from_static("chatgpt-account-id"), secret(&account)?));
        }
        Ok(headers)
    }
}

/// Grok's sign-in among those its file holds, one an issuer (`<issuer>::<client>`):
/// xAI's own before another's, then one that says whose it is (as the engine's own
/// reading of it, `agent_accounts::stores::parse_grok_auth`).
fn grok_sign_in(whole: &serde_json::Value) -> Option<(String, serde_json::Value)> {
    let text = |at: &serde_json::Value, name: &str| at[name].as_str().is_some_and(|said| !said.trim().is_empty());
    let xais = |name: &str, held: &serde_json::Value| {
        let issuer = held["oidc_issuer"].as_str().unwrap_or_else(|| name.split_once("::").map_or(name, |(issuer, _)| issuer));
        // By its host, whole: one that only begins as xAI's is another's.
        reqwest::Url::parse(issuer).is_ok_and(|url| url.scheme() == "https" && url.host_str() == Some("auth.x.ai") && url.port().is_none())
    };
    let all = whole.as_object()?.iter().filter(|(_, held)| text(held, "key"));
    all.max_by_key(|(name, held)| (xais(name, held), ["user_id", "principal_id", "email"].iter().any(|id| text(held, id)))).map(|(name, held)| (name.clone(), held.clone()))
}

/// Whether a sign-in of `program`'s is kept on this machine, one that can be used
/// or not: a file that is there and does not say it holds none.
pub(super) fn holds_sign_in(program: &str, vars: &BTreeMap<String, String>) -> bool {
    use std::io::Read;
    let Some(sign_in) = SignIn::of_run(program, vars) else { return false };
    let mut text = Vec::new();
    match std::fs::File::open(&sign_in.file).and_then(|file| file.take(SIGN_IN_MOST).read_to_end(&mut text)) {
        Ok(_) if text.trim_ascii().is_empty() => false,
        Ok(_) => !serde_json::from_slice::<serde_json::Value>(&text).is_ok_and(|held| held.is_null() || held.as_object().is_some_and(|held| held.is_empty())),
        Err(err) => err.kind() != std::io::ErrorKind::NotFound,
    }
}

/// The claims of a JWT, unchecked: only read for when it lapses and whose it
/// is, by the machine that holds it.
fn jwt_claims(token: &str) -> Option<serde_json::Value> {
    use base64::Engine;
    let body = token.split('.').nth(1)?;
    serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(body.trim_end_matches('=')).ok()?).ok()
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

/// [`plan_with`] for a run of `harness`: where its variables hold no
/// credential for its own provider (Claude Code's, Codex's), the account it is
/// signed in with on this machine ([`SignIn`]). [`Plan::without`] says why it
/// has neither.
pub fn plan_for(harness: &str, vars: &BTreeMap<String, String>, endpoint: &str, codex: Option<&CodexHomes>) -> Plan {
    let mut out = plan_with(vars, endpoint, codex);
    let own = match program_of(harness) {
        "claude" => "anthropic",
        "codex" | CODEX_SECURITY => CODEX_ROUTE,
        _ => return out,
    };
    // One it holds and that was refused is said as that, never passed over
    // for another.
    if !out.refused.is_empty() || out.routes.iter().any(|route| route.name == own) {
        return out;
    }
    let endpoint = endpoint.trim_end_matches('/');
    let openai_key = vars.get(OPENAI_KEY_VAR).map(|key| key.trim()).filter(|key| own == CODEX_ROUTE && !key.is_empty());
    // Settings that name the key's variable run on the key, signed in or not,
    // as on the machine.
    if let (Some(key), Some(homes)) = (openai_key, codex.filter(|homes| codex_reads(&homes.config, OPENAI_KEY_VAR))) {
        match codex_route(OPENAI_KEY_VAR, key, homes, endpoint) {
            Ok((mut route, file)) => {
                // One stand-in for the key, whichever route it is presented to.
                route.placeholder = out.guest_env.entry(OPENAI_KEY_VAR.to_owned()).or_insert(route.placeholder).clone();
                out.guest_env.insert("CODEX_HOME".to_owned(), super::paths::below_in_guest(&file.root, &[&file.dir]));
                out.files.push(file);
                out.routes.push(route);
            }
            Err(why) => out.refused.push((OPENAI_KEY_VAR.to_owned(), format!("{CODEX_ROUTE}: {why}"))),
        }
        return out;
    }
    let sign_in = SignIn::of_run(harness, vars);
    let who = sign_in.as_ref().map_or(harness, |sign_in| sign_in.of.name());
    let made = sign_in.ok_or_else(|| format!("{harness} has no home on this machine to be signed in in")).and_then(|sign_in| {
        // Read once now: a run that could make no call does not start.
        sign_in.headers(now_ms())?;
        account_route(sign_in, vars, endpoint, codex)
    });
    match made {
        Ok(made) => {
            out.guest_env.extend(made.env);
            out.files.extend(made.file);
            out.routes.push(made.route);
        }
        // It does hold a key, which it would not read on the machine either.
        Err(why) if openai_key.is_some() => out.without = Some(format!("{why} ({who} uses {OPENAI_KEY_VAR} only if its config.toml picks a provider with env_key = \"{OPENAI_KEY_VAR}\")")),
        Err(why) => out.without = Some(why),
    }
    out
}

/// A run that holds no credential the proxy can carry.
pub(super) const NO_CREDENTIAL: &str = "the run holds no model credential the VM's proxy can carry (a sign-in stays on the machine)";

/// A route to Pill's gateway at `base`, its key put in the header of the wire
/// each request is in ([`GATEWAY_ALLOWED`]).
pub(super) fn gateway_route(name: &str, base: &str, key: &str) -> Result<Route, String> {
    let forms = [Credential::Bearer, Credential::Header("x-api-key"), Credential::Header("x-goog-api-key")];
    let inject = forms
        .iter()
        .map(|how| {
            let mut value = HeaderValue::from_str(&how.value(key.trim())).map_err(|_| "its key cannot be a header".to_owned())?;
            value.set_sensitive(true);
            Ok((how.header(), value))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let placeholder = format!("pill-vm-{name}-{}", uuid::Uuid::new_v4().simple());
    Ok(Route { name: name.to_owned(), upstream: configured_upstream(base)?, configured: true, inject, sign_in: None, placeholder, presented_as: forms.to_vec(), allowed: GATEWAY_ALLOWED, at_root: &[], as_presented: true, in_body: None, trades: None })
}

/// Where a harness's key is for: what the machine's settings name (`named`),
/// else its maker's own address.
fn upstream_of(named: Option<&str>, own: &str) -> Result<(reqwest::Url, bool), String> {
    match named {
        Some(base) => Ok((configured_upstream(base)?, true)),
        None => Ok((allowed_upstream(own)?, false)),
    }
}

/// A route for a run on `key`, sent in the forms `how`.
fn key_route(name: &str, (upstream, configured): (reqwest::Url, bool), key: &str, how: &[Credential], allowed: &'static [Allow]) -> Result<Route, String> {
    let mut inject: Vec<(HeaderName, HeaderValue)> = Vec::new();
    for how in how {
        let mut value = HeaderValue::from_str(&how.value(key.trim())).map_err(|_| "its key cannot be a header".to_owned())?;
        value.set_sensitive(true);
        inject.push((how.header(), value));
    }
    let placeholder = format!("pill-vm-{name}-{}", uuid::Uuid::new_v4().simple());
    Ok(Route { name: name.to_owned(), upstream, configured, inject, sign_in: None, placeholder, presented_as: how.to_vec(), allowed, at_root: &[], as_presented: how.len() > 1, in_body: None, trades: None })
}

/// Grok on an API key.
pub(super) fn grok_route(named: Option<&str>, key: &str) -> Result<Route, String> {
    key_route("grok", upstream_of(named, "https://api.x.ai/v1")?, key, &[Credential::Bearer], GROK_ALLOWED)
}

/// fx on a key of Vercel's AI Gateway.
pub(super) fn fx_route(named: Option<&str>, key: &str) -> Result<Route, String> {
    key_route("fx", upstream_of(named, "https://ai-gateway.vercel.sh")?, key, &[Credential::Bearer], FX_ALLOWED)
}

/// Hermes on a key of a provider that speaks OpenAI's wire, at `own` unless the
/// machine's settings name another address.
pub(super) fn hermes_route(named: Option<&str>, own: &str, key: &str) -> Result<Route, String> {
    key_route("hermes", upstream_of(named, own)?, key, &[Credential::Bearer], OPENAI_ALLOWED)
}

/// Hermes on Anthropic, by the one name it takes for an address of that wire.
pub(super) fn hermes_anthropic_route(named: Option<&str>, key: &str) -> Result<Route, String> {
    key_route("anthropic", upstream_of(named, "https://api.anthropic.com")?, key, &[Credential::Header("x-api-key"), Credential::Bearer], ANTHROPIC_ALLOWED)
}

/// Devin, whose key is in each request's body as well as its header. `named` is
/// one the machine's variables name, `kept` the one its sign-in was made at.
pub(super) fn devin_route(named: Option<&str>, kept: Option<&str>, key: &str) -> Result<Route, String> {
    let own = maker_address(kept, "https://server.codeium.com", &["codeium.com", "windsurf.com", "devin.ai"])?;
    let mut route = key_route("devin", upstream_of(named, &own)?, key, &[Credential::Doubled], DEVIN_ALLOWED)?;
    route.in_body = Some(key.trim().to_owned());
    Ok(route)
}

/// Cursor, whose key is traded for a token here ([`Trades`]). `named` and `kept`
/// as [`devin_route`]'s.
pub(super) fn cursor_route(named: Option<&str>, kept: Option<&str>, key: &str) -> Result<Route, String> {
    use base64::Engine;
    let own = maker_address(kept, "https://api2.cursor.sh", &["cursor.sh", "cursor.com"])?;
    let at = upstream_of(named, &own)?;
    let mut models = match at.1 {
        true => at.0.clone(),
        false => allowed_upstream("https://api.cursor.com")?,
    };
    models.set_path(&format!("{}/{CURSOR_MODELS}", models.path().trim_end_matches('/')));
    let mut route = key_route("cursor", at, key, &[Credential::Bearer], CURSOR_ALLOWED)?;
    // Its form is a token's, which the SDK reads for when it lapses: never here.
    let part = |body: serde_json::Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(body.to_string());
    let stand_in = format!("{}.{}.pill-vm-cursor-{}", part(serde_json::json!({ "alg": "none", "typ": "JWT" })), part(serde_json::json!({ "sub": "pill-vm", "type": "session", "exp": 4_070_908_800i64 })), uuid::Uuid::new_v4().simple());
    route.trades = Some(Trades { key: key.trim().to_owned(), models, stand_in });
    Ok(route)
}

/// `kept`, the address a sign-in says it was made at, where it is its maker's own
/// (HTTPS, below one of `domains`); `own` where it says none.
fn maker_address(kept: Option<&str>, own: &str, domains: &[&str]) -> Result<String, String> {
    let Some(kept) = kept.map(str::trim).filter(|kept| !kept.is_empty()) else { return Ok(own.to_owned()) };
    if host_below(&allowed_upstream(kept)?, domains) { Ok(kept.to_owned()) } else { Err("its sign-in names an address that is not its maker's".to_owned()) }
}

/// Whether an address's host is one of `domains`, or below one.
pub(super) fn host_below(url: &reqwest::Url, domains: &[&str]) -> bool {
    let host = url.host_str().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
    domains.iter().any(|domain| host == *domain || host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.')))
}

/// The most a compressed message of Devin's may hold: as much as one that is not
/// ([`BODY_MOST`]), so a small request takes no more room here than a large one.
const UNPACKED_MOST: u64 = BODY_MOST as u64;

/// What a stream's message is sent as.
const CONNECT_PROTO: &str = "application/connect+proto";

/// One request of Devin's with `key` in the place of `stand_in`, in the one field
/// it is read from: field 3 (`api_key`) of field 1 (`metadata`), as every call of
/// [`DEVIN_ALLOWED`] has it. By that place and never by looking for it: what a
/// prompt says of the stand-in is sent as it is, or the model could be had to say
/// the key. `framed`: a stream's one message (`application/connect+proto`), whose
/// frame says whether it is compressed. None: it does not hold the stand-in there.
fn with_key_in_metadata(body: &[u8], framed: bool, stand_in: &str, key: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    if !framed {
        return keyed(body, stand_in, key);
    }
    let (head, rest) = body.split_at_checked(5)?;
    if head[0] > 1 || u32::from_be_bytes(head[1..].try_into().ok()?) as usize != rest.len() {
        return None;
    }
    let mut whole = Vec::new();
    let message = if head[0] == 1 {
        flate2::read::GzDecoder::new(rest).take(UNPACKED_MOST + 1).read_to_end(&mut whole).ok()?;
        (whole.len() as u64 <= UNPACKED_MOST).then_some(whole.as_slice())?
    } else {
        rest
    };
    let message = keyed(message, stand_in, key)?;
    let mut out = vec![0];
    out.extend(u32::try_from(message.len()).ok()?.to_be_bytes());
    out.extend(message);
    Some(out)
}

/// A protobuf message with the key in it: see [`with_key_in_metadata`]. A field
/// given twice is read as its last, or as both put together: each is looked at,
/// and one that holds anything but the stand-in is refused with the request.
fn keyed(message: &[u8], stand_in: &str, key: &str) -> Option<Vec<u8>> {
    let mut found = false;
    let out = each_field(message, 1, &mut |metadata| {
        each_field(metadata, 3, &mut |held| {
            found = constant_time_eq(held, stand_in.as_bytes());
            found.then(|| key.as_bytes().to_vec())
        })
    })?;
    found.then_some(out)
}

/// `message` with each of its fields `number` made anew by `made`; every other is
/// kept byte for byte. None: it is no message, that field is no text or message,
/// or `made` has none.
fn each_field(message: &[u8], number: u64, made: &mut dyn FnMut(&[u8]) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    fn varint(from: &mut &[u8]) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (byte, rest) = from.split_first()?;
            *from = rest;
            // The tenth holds the one bit left: more is no number of 64 bits, and
            // another reader may take it for another.
            if shift == 63 && *byte > 1 {
                return None;
            }
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
    fn push(mut value: u64, to: &mut Vec<u8>) {
        while value >= 0x80 {
            to.push(value as u8 | 0x80);
            value >>= 7;
        }
        to.push(value as u8);
    }
    let mut out = Vec::with_capacity(message.len());
    let mut left = message;
    while !left.is_empty() {
        let start = left;
        let tag = varint(&mut left)?;
        // A field's number is 1 to 2^29 - 1. One past that is another field to a
        // reader that keeps 32 bits of it.
        if tag > u64::from(u32::MAX) || tag >> 3 == 0 {
            return None;
        }
        let long = match tag & 7 {
            0 => {
                varint(&mut left)?;
                0
            }
            1 => 8,
            2 => usize::try_from(varint(&mut left)?).ok()?,
            5 => 4,
            _ => return None,
        };
        let (held, rest) = left.split_at_checked(long)?;
        left = rest;
        if tag >> 3 != number {
            out.extend(&start[..start.len() - left.len()]);
            continue;
        }
        if tag & 7 != 2 {
            return None;
        }
        let held = made(held)?;
        push(tag, &mut out);
        push(held.len() as u64, &mut out);
        out.extend(held);
    }
    Some(out)
}

/// The route of a run of `program` on its account, whose sign-in is read on
/// this machine for each request; or why there is none to use.
pub(super) fn sign_in_route(program: &str, vars: &BTreeMap<String, String>) -> Result<Route, String> {
    let sign_in = SignIn::of_run(program, vars).ok_or_else(|| format!("{program} has no home on this machine to be signed in in"))?;
    // Read once now: a run that could make no call does not start.
    if !sign_in.renews(&sign_in.read()?) {
        sign_in.headers(now_ms())?;
    }
    let (name, own, allowed, at_root): (_, _, _, &'static [Allow]) = match sign_in.of {
        AccountOf::Muse => ("muse", "https://api.meta.ai", MUSE_ALLOWED, MUSE_AT_ROOT),
        AccountOf::OpenCode => ("opencode", "https://opencode.ai", OPENCODE_ALLOWED, &[]),
        AccountOf::Antigravity => ("antigravity", CLOUD_CODE, CLOUD_CODE_ALLOWED, &[]),
        AccountOf::Grok => ("grok", "https://cli-chat-proxy.grok.com/v1", GROK_ALLOWED, &[]),
        AccountOf::Claude | AccountOf::Codex | AccountOf::CodexSecurity => return Err(format!("{program}'s account is not carried this way")),
    };
    // The node's own proxy of a leased account, which keeps the lease's token
    // (`crate::antigravity_ccpa_proxy`): this machine's loopback, by its name.
    // (Or where the machine's settings send Grok's account: its company's proxy.)
    let named = match sign_in.of {
        AccountOf::Antigravity => Some(crate::antigravity_ccpa_proxy::BASE_URL_ENV),
        AccountOf::Grok => Some("GROK_CLI_CHAT_PROXY_BASE_URL"),
        _ => None,
    };
    let through = named.and_then(|name| vars.get(name)).map(|at| at.trim()).filter(|at| !at.is_empty());
    let upstream = match through {
        Some(at) => configured_upstream(at)?,
        None => allowed_upstream(own)?,
    };
    let placeholder = format!("pill-vm-{name}-{}", uuid::Uuid::new_v4().simple());
    Ok(Route { name: name.to_owned(), upstream, configured: through.is_some(), inject: Vec::new(), sign_in: Some(sign_in), placeholder, presented_as: vec![Credential::Bearer], allowed, at_root, as_presented: false, in_body: None, trades: None })
}

/// Cloud Code for an account on the consumer terms, and on Google Cloud's.
const CLOUD_CODE: &str = "https://daily-cloudcode-pa.googleapis.com";
const CLOUD_CODE_GCP: &str = "https://cloudcode-pa.googleapis.com";
/// Where Google renews a sign-in. Nowhere a sign-in's file names is asked.
const GOOGLE_TOKEN: &str = "https://oauth2.googleapis.com/token";
/// How long before a token lapses another is asked for.
const RENEW_AHEAD_MS: i64 = 5 * 60 * 1000;
/// The least a renewed token is taken to last (seconds), whatever is said of it,
/// or nothing: it is kept a minute, never asked for again with each request.
const RENEWED_LEAST_S: i64 = RENEW_AHEAD_MS / 1000 + 60;

impl Route {
    /// What it adds to a request, for a test to say where a key goes.
    #[cfg(test)]
    pub(super) fn adds(&self) -> String {
        self.inject.first().map(|(_, value)| value.to_str().unwrap().to_owned()).unwrap_or_default()
    }

    /// What the guest shows in the place of the credential.
    pub(super) fn placeholder(&self) -> &str {
        &self.placeholder
    }

    /// Whether `headers` hold the run's placeholder as the credential `how`.
    fn shows(&self, headers: &hyper::HeaderMap, how: Credential) -> bool {
        headers.get_all(how.header()).iter().any(|value| how.presents(value.as_bytes(), &self.placeholder))
    }

    /// Whether they hold it in any form this route takes it in.
    fn shown(&self, headers: &hyper::HeaderMap) -> bool {
        self.presented_as.iter().any(|how| self.shows(headers, *how))
    }

    /// Whether `headers` hold what `rest`, a path below this route, takes: the
    /// placeholder, but for what Cursor asks with the token it was given for it.
    fn admits(&self, headers: &hyper::HeaderMap, rest: &str) -> bool {
        match self.trades.as_ref().filter(|_| !matches!(rest, CURSOR_EXCHANGE | CURSOR_MODELS)) {
            Some(trades) => headers.get_all(hyper::header::AUTHORIZATION).iter().any(|value| Credential::Bearer.presents(value.as_bytes(), &trades.stand_in)),
            None => self.shown(headers),
        }
    }

    /// Muse Code asks its models at its server's root as well.
    pub(super) fn for_muse(&mut self) {
        self.at_root = MUSE_AT_ROOT;
        self.allowed = MUSE_ALLOWED;
    }

    /// What the sign-in's file says beside its token (OpenCode's org).
    pub(super) fn sign_in_file(&self) -> Result<serde_json::Value, String> {
        let mut said = self.sign_in.as_ref().ok_or("it is on no account")?.read()?;
        if let Some(fields) = said.as_object_mut() {
            fields.retain(|name, _| matches!(name.as_str(), "orgID" | "orgName"));
        }
        Ok(said)
    }
}

impl Route {
    /// What Grok keeps its sign-in under (`<issuer>::<client id>`, its maker's
    /// own and no secret): it takes one kept under that name alone.
    pub(super) fn grok_name(&self) -> Result<String, String> {
        let whole = self.sign_in.as_ref().ok_or("it is on no account")?.read()?;
        grok_sign_in(&whole).map(|(name, _)| name).ok_or_else(|| AccountOf::Grok.not_signed_in(false))
    }
}

impl SignIn {
    /// Whether the sign-in in `whole` is one this proxy renews itself:
    /// Antigravity's with something to renew it with, which its own server
    /// renews on the machine (the hub renews every other, in its file). Never a
    /// lease of the hub's: what it has in that place is no token of Google's.
    fn renews(&self, whole: &serde_json::Value) -> bool {
        self.of == AccountOf::Antigravity && !crate::settings::is_lease(whole) && whole["client_id"].as_str().is_some_and(|held| !held.trim().is_empty())
    }
}

/// What a run on its own account is given ([`account_route`]).
struct AccountRoute {
    route: Route,
    /// The guest's variables for it.
    env: Vec<(String, String)>,
    /// The guest's settings, where the harness reads its address there.
    file: Option<GuestFile>,
}

fn account_route(sign_in: SignIn, vars: &BTreeMap<String, String>, endpoint: &str, codex: Option<&CodexHomes>) -> Result<AccountRoute, String> {
    let set = |var: &str| vars.get(var).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let (name, allowed) = match sign_in.of {
        AccountOf::Claude => ("anthropic", ANTHROPIC_ALLOWED),
        AccountOf::Codex | AccountOf::CodexSecurity => (CODEX_ROUTE, OPENAI_ALLOWED),
        AccountOf::Muse | AccountOf::OpenCode | AccountOf::Antigravity | AccountOf::Grok => return Err(format!("{}'s account is not carried this way", sign_in.of.name())),
    };
    let placeholder = format!("pill-vm-{name}-{}", uuid::Uuid::new_v4().simple());
    let at = format!("{endpoint}/{name}");
    // An address the machine's settings give the account's provider is where
    // the harness sends its sign-in on the machine too.
    let (base, own, env, file) = match sign_in.of {
        AccountOf::Claude => {
            let env = vec![("CLAUDE_CODE_OAUTH_TOKEN", placeholder.clone()), ("ANTHROPIC_BASE_URL", at)];
            (set("ANTHROPIC_BASE_URL"), "https://api.anthropic.com", env, None)
        }
        AccountOf::Codex | AccountOf::CodexSecurity => {
            let who = sign_in.of.name();
            let homes = codex.ok_or_else(|| format!("the VM has no folder for {who}'s settings"))?;
            let (body, named) = codex_account_config(who, &homes.config, &at)?;
            // The machine's own address of it means nothing in the guest.
            let env = vec![(CODEX_KEY_VAR, placeholder.clone()), ("CODEX_HOME", super::paths::below_in_guest(&homes.root, &[&homes.dir])), ("OPENAI_BASE_URL", at)];
            (set("OPENAI_BASE_URL").or(named), CHATGPT_BASE, env, Some(GuestFile { root: homes.root.clone(), dir: homes.dir.clone(), name: "config.toml".into(), body }))
        }
        AccountOf::Muse | AccountOf::OpenCode | AccountOf::Antigravity | AccountOf::Grok => unreachable!("refused above"),
    };
    let upstream = match &base {
        Some(base) => configured_upstream(base),
        None => allowed_upstream(own),
    }?;
    let route = Route { name: name.to_owned(), upstream, configured: base.is_some(), inject: Vec::new(), sign_in: Some(sign_in), placeholder, presented_as: vec![Credential::Bearer], allowed, at_root: &[], as_presented: false, in_body: None, trades: None };
    Ok(AccountRoute { route, env: env.into_iter().map(|(var, value)| (var.to_owned(), value)).collect(), file })
}

/// The guest's copy of `config`, the settings of a Codex signed in with a
/// ChatGPT account: its models through the proxy at `at` with a key that is
/// this run's placeholder, as through Pill's gateway; no other provider, no
/// tool server, and nothing that has it look for a sign-in. And the address
/// the machine's own copy gives its account, if one. `who`: the harness, by name.
fn codex_account_config(who: &str, config: &str, at: &str) -> Result<(String, Option<String>), String> {
    let mut doc: toml_edit::DocumentMut = config.parse().map_err(|err| format!("{who}'s config.toml: {err}"))?;
    if let Some(other) = doc.get("model_provider").and_then(|v| v.as_str()).filter(|provider| *provider != "openai") {
        return Err(format!("{who}'s config.toml picks the provider {other}, whose credential the VM's proxy does not know"));
    }
    let named = doc.get("openai_base_url").and_then(|v| v.as_str()).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    for gone in ["mcp_servers", "model_providers", "forced_login_method", "forced_chatgpt_workspace_id", "cli_auth_credentials_store", "chatgpt_base_url", "openai_base_url"] {
        doc.remove(gone);
    }
    let mut provider = toml_edit::Table::new();
    // By the name Codex knows its own maker by: what it does for that one
    // alone (its compaction, its web search) it does here too.
    provider["name"] = toml_edit::value("OpenAI");
    provider["base_url"] = toml_edit::value(at);
    provider["env_key"] = toml_edit::value(CODEX_KEY_VAR);
    provider["wire_api"] = toml_edit::value("responses");
    provider["requires_openai_auth"] = toml_edit::value(false);
    provider["supports_websockets"] = toml_edit::value(false);
    let mut providers = toml_edit::Table::new();
    providers.set_implicit(true);
    providers["pill"] = toml_edit::Item::Table(provider);
    doc["model_provider"] = toml_edit::value("pill");
    doc["model_providers"] = toml_edit::Item::Table(providers);
    Ok((doc.to_string(), named))
}

fn parsed(base: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(base.trim()).map_err(|err| format!("{base:?} is not an address: {err}"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("an address with a user or password in it".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("an address with a query".into());
    }
    if url.host_str().is_none() {
        return Err("an address with no host".into());
    }
    let mut url = url;
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    Ok(url)
}

/// A provider's own address the proxy may add credentials for: HTTPS, no
/// user or password, no query, and a host that is not an address it never
/// reaches (or a name for one).
pub fn allowed_upstream(base: &str) -> Result<reqwest::Url, String> {
    let url = parsed(base)?;
    if url.scheme() != "https" {
        return Err(format!("{} is not HTTPS: credentials go only over TLS", url.scheme()));
    }
    let host = url.host_str().unwrap_or_default();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<IpAddr>() {
        Ok(ip) if !public(ip) => return Err(format!("{ip} is not a public address")),
        Ok(_) => {}
        Err(_) => {
            let name = bare.trim_end_matches('.').to_ascii_lowercase();
            if name == "localhost" || name.ends_with(".localhost") || name.ends_with(".internal") || name.ends_with(".local") || name == "metadata" {
                return Err(format!("{name} is on this machine or its network"));
            }
        }
    }
    Ok(url)
}

/// An address the machine's own settings name (pill's gateway): HTTP or
/// HTTPS, any host but a link-local one (cloud metadata), no user, password
/// or query. The guest cannot change it, and the credential already goes
/// there when the harness runs on the machine.
pub fn configured_upstream(base: &str) -> Result<reqwest::Url, String> {
    let url = parsed(base)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!("{} is not HTTP", url.scheme()));
    }
    let host = url.host_str().unwrap_or_default();
    if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        let link_local = match ip {
            IpAddr::V4(v4) => v4.is_link_local(),
            IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) == 0xfe80 || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_link_local()),
        };
        if link_local {
            return Err(format!("{ip} is link-local (cloud metadata)"));
        }
    }
    Ok(url)
}

/// Whether the proxy may connect to `ip`: a public address. Never this
/// machine, link-local (cloud metadata), a private range, the tailnet's,
/// multicast or the VM's own network, as itself or inside an IPv6 one.
pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return public_v4(v4);
            }
            let s = v6.segments();
            // NAT64 (64:ff9b::/96): the IPv4 address it carries.
            if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
                let o = v6.octets();
                return public_v4(Ipv4Addr::new(o[12], o[13], o[14], o[15]));
            }
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || (s[0] & 0xffc0) == 0xfe80 // link-local
                || (s[0] & 0xfe00) == 0xfc00 // unique local, the tailnet's fd7a:115c:a1e0::/48 too
                || s[0] == 0x64 && s[1] == 0xff9b // local-use NAT64 (64:ff9b:1::/48)
                || s[0] == 0x2002 // 6to4: an IPv4 address inside
                || (s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0)) // IPv4-compatible
        }
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_unspecified()
        || o[0] == 0 // this network
        || ip.is_loopback()
        || ip.is_link_local() // 169.254/16, cloud metadata
        || ip.is_private() // 10/8, 172.16/12, 192.168/16 (the VM's own too)
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64/10: shared, the tailnet
        || ip.is_multicast()
        || ip.is_broadcast()
        || o[0] >= 240 // reserved
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)) // IETF protocol assignments
}

/// Resolves names as the system does, and keeps only public addresses: a
/// provider's name still never takes credentials to this machine or its
/// network.
struct PublicOnly;

impl PublicOnly {
    async fn lookup(host: &str) -> Result<Vec<SocketAddr>, Box<dyn std::error::Error + Send + Sync>> {
        let found: Vec<SocketAddr> = tokio::net::lookup_host((host, 0)).await?.collect();
        let kept: Vec<SocketAddr> = found.iter().copied().filter(|a| public(a.ip())).collect();
        if kept.is_empty() {
            return Err(format!("{host} resolves to no public address ({} found): credentials are not sent there", found.len()).into());
        }
        Ok(kept)
    }
}

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move { Ok(Box::new(Self::lookup(&host).await?.into_iter()) as reqwest::dns::Addrs) })
    }
}

type Body = UnsyncBoxBody<Bytes, std::io::Error>;

// --- the hub's MCP servers, for a harness in the VM --------------------------
//
// A thread's turn given the hub's MCP servers (`StartTurn.mcp_servers`, held
// by the hub to `vms` for a VM) reaches them from the guest at
// `<endpoint>/mcp/<id>` ([`GUEST_MCP_URL_VAR`]), showing this run's
// placeholder as its bearer ([`GUEST_MCP_TOKEN_VAR`]). The proxy takes a
// `POST` (a message) or a `DELETE` (the session's end) there for a server
// the turn was given alone, and passes it to the node's own tool server on
// the machine (`/mcp/hub/<id>`, `crate::tools::http`) with the thread's
// key: no address, command, secret or key of the machine's enters the VM.

/// Where the node's tool server listens, for a VM run's MCP servers: set
/// by the node on the run, read by `vm-exec --harness` on the machine, and
/// never given the guest (`PILL_NODE*` is kept out).
pub const MCP_AT_VAR: &str = "PILL_NODE_MCP_AT";
/// The thread's tools key, the same way.
pub const MCP_KEY_VAR: &str = "PILL_NODE_MCP_KEY";
/// The hub's MCP servers the thread's turn was given, as `<id>=<name>`
/// pairs by commas.
pub const MCP_SERVERS_VAR: &str = "PILL_NODE_MCP_SERVERS";
/// `1`: the thread's own Pill tools are given too, at `<endpoint>/mcp/pill`. The
/// guest has no key of the thread's and no program for them: a call is the
/// node's to take or refuse as the thread's, as from any of its harnesses.
pub const MCP_PILL_VAR: &str = "PILL_NODE_MCP_PILL";
/// Which harness's reading of a tool's error the run's calls are answered
/// for, as [`crate::tools::HARNESS_VAR`] says it of a relay on the machine
/// (a guest starts none): said to the node with each call
/// ([`crate::tools::http::HARNESS_HEADER`]). Unset for most.
pub const MCP_HARNESS_VAR: &str = "PILL_NODE_MCP_HARNESS";
/// What the guest is given: the base its servers are under (`.../mcp`).
pub const GUEST_MCP_URL_VAR: &str = "PILL_MCP_URL";
/// And this run's placeholder, its bearer there.
pub const GUEST_MCP_TOKEN_VAR: &str = "PILL_MCP_TOKEN";
/// Where the node's tool server takes a hub MCP server's session.
const NODE_MCP_PREFIX: &str = "/mcp/hub/";
/// How long Codex waits for a tool of a server's before it gives up, in seconds:
/// as it is told of them on the machine (a tool may wait an hour for a thread).
const TOOL_TIMEOUT_SECS: i64 = 3600 + 120;
/// Where a guest harness's MCP config is written, in the VM's scratch
/// folder, under a folder of this run's own ([`guest_mcp_files`]).
pub const GUEST_MCP_DIR: &str = "pill-mcp";
/// Headers passed on to the node's tool server, and back.
const MCP_PASSED: &[&str] = &["content-type", "accept", "mcp-session-id", "mcp-protocol-version", "last-event-id"];

/// The hub's MCP servers a VM run may reach, and how.
#[derive(Clone)]
pub struct McpRoute {
    /// The node's tool server, on the machine's loopback.
    at: String,
    /// The thread's tools key, sent there as its bearer.
    key: HeaderValue,
    placeholder: String,
    /// Whether the thread's own Pill tools are among them.
    pill: bool,
    servers: Vec<(pill_proto::McpServerId, String)>,
    /// What [`MCP_HARNESS_VAR`] said, for the node alone.
    harness: Option<HeaderValue>,
}

impl McpRoute {
    /// The servers the run was given, by id and name.
    pub fn servers(&self) -> &[(pill_proto::McpServerId, String)] {
        &self.servers
    }

    /// How many the run was given, Pill's own among them.
    fn count(&self) -> usize {
        self.servers.len() + usize::from(self.pill)
    }

    /// Where the node's tool server takes the server the guest asks for as
    /// `<endpoint>/mcp/<asked>`, if the run was given it.
    fn node_path(&self, asked: &str) -> Option<String> {
        if asked == crate::tools::SERVER {
            return self.pill.then(|| crate::tools::http::PILL_PATH.to_owned());
        }
        let id = pill_proto::McpServerId::parse(asked).ok()?;
        self.servers.iter().any(|(given, _)| *given == id).then(|| format!("{NODE_MCP_PREFIX}{id}"))
    }

    /// Each server by its name, its address for a guest that reaches the proxy at
    /// `endpoint`, and the header it shows there.
    pub(super) fn for_guest(&self, endpoint: &str) -> Vec<(String, String, String)> {
        self.asked_by().into_iter().map(|(name, asked)| (name, format!("{endpoint}/mcp/{asked}"), format!("Bearer {}", self.placeholder))).collect()
    }

    /// Each server by its name and what the guest asks for it by. No hub server
    /// has the name of Pill's own (`harness_tools::RESERVED_SERVER_NAMES`).
    fn asked_by(&self) -> Vec<(String, String)> {
        let pill = self.pill.then(|| (crate::tools::SERVER.to_owned(), crate::tools::SERVER.to_owned()));
        pill.into_iter().chain(self.servers.iter().map(|(id, name)| (name.clone(), id.to_string())).filter(|(name, _)| !name.eq_ignore_ascii_case(crate::tools::SERVER))).collect()
    }
}

impl std::fmt::Debug for McpRoute {
    // Never the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpRoute").field("at", &self.at).field("pill", &self.pill).field("servers", &self.servers).finish()
    }
}

/// The route for the hub's MCP servers a run's variables name, and what
/// the guest gets for it; none when they name none (or name them badly).
pub fn mcp_plan(vars: &BTreeMap<String, String>, endpoint: &str) -> Option<(McpRoute, BTreeMap<String, String>)> {
    // Only the machine's own loopback, a whole address and port: the node's
    // tool server is there, and nothing else is reached this way.
    let at: SocketAddr = vars.get(MCP_AT_VAR)?.trim().parse().ok()?;
    if !at.ip().is_loopback() || at.port() == 0 {
        return None;
    }
    let key = vars.get(MCP_KEY_VAR).map(|v| v.trim()).filter(|v| !v.is_empty())?;
    let mut key = HeaderValue::from_str(&format!("Bearer {key}")).ok()?;
    key.set_sensitive(true);
    let mut servers: Vec<(pill_proto::McpServerId, String)> = Vec::new();
    let pill = vars.get(MCP_PILL_VAR).is_some_and(|v| v == "1");
    for pair in vars.get(MCP_SERVERS_VAR).map(String::as_str).unwrap_or_default().split(',') {
        let Some((id, name)) = pair.trim().split_once('=') else { continue };
        let (Ok(id), Ok(name)) = (pill_proto::McpServerId::parse(id.trim()), pill_proto::mcp_server_name_check(name.trim())) else { continue };
        if !servers.iter().any(|(held, named)| *held == id || *named == name) {
            servers.push((id, name));
        }
    }
    if servers.is_empty() && !pill {
        return None;
    }
    let harness = vars.get(MCP_HARNESS_VAR).filter(|harness| !harness.is_empty()).and_then(|harness| HeaderValue::from_str(harness).ok());
    let placeholder = format!("pill-vm-mcp-{}", uuid::Uuid::new_v4().simple());
    let guest = BTreeMap::from([(GUEST_MCP_URL_VAR.to_owned(), format!("{}/mcp", endpoint.trim_end_matches('/'))), (GUEST_MCP_TOKEN_VAR.to_owned(), placeholder.clone())]);
    Some((McpRoute { at: at.to_string(), key, placeholder, pill, servers, harness }, guest))
}

/// The names the guest is given the servers of [`mcp_plan`] by.
pub fn mcp_names(vars: &BTreeMap<String, String>) -> Vec<String> {
    mcp_plan(vars, GUEST_ENDPOINT).map(|(route, _)| route.asked_by().into_iter().map(|(name, _)| name).collect()).unwrap_or_default()
}

/// What a guest harness is given to reach the hub's MCP servers of its run
/// through the proxy (`<endpoint>/mcp/<id>`, this run's placeholder its
/// bearer), and no host's address or secret: Codex, its own copy of
/// `config.toml` (`codex`, from [`plan_with`]) with an `[mcp_servers.<name>]`
/// for each, reading the placeholder from [`GUEST_MCP_TOKEN_VAR`], and
/// Pill's own alone marked as taking calls side by side; Claude
/// Code, a config of its own (`--mcp-config`) in the VM's scratch folder
/// `tmp`, under a folder of this run's own. Returns what to write, and the
/// arguments to add.
pub fn guest_mcp_files(route: &McpRoute, endpoint: &str, harness: &str, codex: Option<&mut GuestFile>, tmp: &std::path::Path) -> Result<(Vec<GuestFile>, Vec<String>), String> {
    let endpoint = endpoint.trim_end_matches('/');
    let url = |asked: &str| format!("{endpoint}/mcp/{asked}");
    if let Some(file) = codex {
        let mut doc: toml_edit::DocumentMut = file.body.parse().map_err(|err| format!("the guest's config.toml: {err}"))?;
        let mut table = toml_edit::Table::new();
        table.set_implicit(true);
        for (name, asked) in route.asked_by() {
            let mut server = toml_edit::Table::new();
            server["url"] = toml_edit::value(url(&asked));
            server["bearer_token_env_var"] = toml_edit::value(GUEST_MCP_TOKEN_VAR);
            server["tool_timeout_sec"] = toml_edit::value(TOOL_TIMEOUT_SECS);
            // Codex runs no other tool beside a call of a server without
            // this, so one long wait would hold up every other call. Pill's
            // own answers its calls side by side; no other is known to.
            if asked == crate::tools::SERVER {
                server["supports_parallel_tool_calls"] = toml_edit::value(true);
            }
            table[name.as_str()] = toml_edit::Item::Table(server);
        }
        doc["mcp_servers"] = toml_edit::Item::Table(table);
        file.body = doc.to_string();
        return Ok((Vec::new(), Vec::new()));
    }
    if program_of(harness) != "claude" {
        return Ok((Vec::new(), Vec::new()));
    }
    let servers: serde_json::Map<String, serde_json::Value> = route
        .asked_by()
        .into_iter()
        .map(|(name, asked)| (name, serde_json::json!({ "type": "http", "url": url(&asked), "headers": { "Authorization": format!("Bearer {}", route.placeholder) } })))
        .collect();
    let file = GuestFile { root: tmp.to_path_buf(), dir: format!("{GUEST_MCP_DIR}-{}", uuid::Uuid::new_v4().simple()), name: "mcp.json".into(), body: serde_json::json!({ "mcpServers": servers }).to_string() };
    let args = vec!["--mcp-config".to_owned(), file.path().to_string_lossy().into_owned()];
    Ok((vec![file], args))
}

/// Reads a body to its end, whatever its size up to [`BODY_MOST`]: what it was,
/// if it came whole and is no larger than [`MCP_NOTE_BODY_MOST`].
async fn read_out<B>(body: B) -> Option<Bytes>
where
    B: hyper::body::Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let mut rest = std::pin::pin!(http_body_util::Limited::new(body, BODY_MOST));
    let mut kept = Some(Vec::<u8>::new());
    while let Some(frame) = rest.frame().await {
        if let Some(data) = frame.ok()?.data_ref() {
            kept = kept.filter(|kept| kept.len() + data.len() <= MCP_NOTE_BODY_MOST);
            if let Some(kept) = &mut kept {
                kept.extend_from_slice(data);
            }
        }
    }
    kept.map(Bytes::from)
}

/// Whether an MCP message (or every one of a batch) asks for no answer, as the
/// node's tool server will read it: none there holds its place waiting.
fn asks_nothing(body: &[u8]) -> bool {
    let asks = |message: &serde_json::Value| !message.is_object() || crate::tools::http::request_id(message).is_some();
    match serde_json::from_slice(body) {
        Ok(serde_json::Value::Array(batch)) => !batch.is_empty() && !batch.iter().any(asks),
        Ok(message) => !asks(&message),
        Err(_) => false,
    }
}

/// The proxy of one harness run.
pub struct Proxy {
    routes: Vec<Route>,
    /// The hub's MCP servers the run may reach, if any ([`McpRoute`]).
    mcp: Option<McpRoute>,
    /// For a provider's own address: HTTPS, public addresses only.
    public: reqwest::Client,
    /// For an address the machine's settings name: as named.
    configured: reqwest::Client,
    /// What it serves at once, and what of each is left.
    most: Most,
    connections: Arc<tokio::sync::Semaphore>,
    mcp_calls: Arc<tokio::sync::Semaphore>,
    mcp_streams: Arc<tokio::sync::Semaphore>,
    /// Of [`MCP_NOTES_MOST`].
    mcp_notes: Arc<tokio::sync::Semaphore>,
    /// The one address answered here, for a run that needs it
    /// ([`super::intercept`]); none for every other, whose `CONNECT` is refused.
    intercept: Option<super::intercept::Intercept>,
    /// The account is on Google Cloud's terms, as Cloud Code said: its calls go
    /// to the other of its two origins ([`CLOUD_CODE_GCP`]).
    gcp_terms: std::sync::atomic::AtomicBool,
    /// The token this proxy renewed, what it was renewed with (its digest), and
    /// when it lapses ([`SignIn::renews`]). In memory alone.
    renewed: tokio::sync::Mutex<Option<Renewed>>,
    /// Where Google says an account's terms, and where it renews a sign-in.
    google_terms: reqwest::Url,
    google_token: reqwest::Url,
    /// What asks it: [`Proxy::public`]'s.
    google: reqwest::Client,
}

fn places(most: usize) -> Arc<tokio::sync::Semaphore> {
    Arc::new(tokio::sync::Semaphore::new(most))
}

/// See [`Proxy::renewed`].
struct Renewed {
    with: [u8; 32],
    token: String,
    lapses_ms: i64,
}

impl Proxy {
    pub fn new(routes: Vec<Route>) -> anyhow::Result<Self> {
        // Neither follows a redirect, nor goes through a proxy the
        // machine's variables name.
        let public = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .https_only(true)
            .dns_resolver(Arc::new(PublicOnly))
            .connect_timeout(std::time::Duration::from_secs(30))
            .build()?;
        let configured = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().connect_timeout(std::time::Duration::from_secs(30)).build()?;
        let google = public.clone();
        let (google_terms, google_token) = (reqwest::Url::parse(&format!("{CLOUD_CODE_GCP}{}", super::intercept::PATH))?, reqwest::Url::parse(GOOGLE_TOKEN)?);
        let most = Most::of(0);
        Ok(Self {
            routes,
            mcp: None,
            public,
            configured,
            google_terms,
            google_token,
            google,
            most,
            connections: places(most.connections),
            mcp_calls: places(most.calls),
            mcp_streams: places(most.streams),
            mcp_notes: places(MCP_NOTES_MOST),
            intercept: None,
            gcp_terms: Default::default(),
            renewed: Default::default(),
        })
    }

    /// The proxy, reaching the hub's MCP servers `mcp` names too, with room
    /// for each of them ([`Most`]).
    pub fn with_mcp(mut self, mcp: Option<McpRoute>) -> Self {
        self.most = Most::of(mcp.as_ref().map_or(0, McpRoute::count));
        self.connections = places(self.most.connections);
        self.mcp_calls = places(self.most.calls);
        self.mcp_streams = places(self.most.streams);
        self.mcp = mcp;
        self
    }

    /// The proxy, answering for the one address `intercept` is for.
    pub fn with_intercept(mut self, intercept: Option<super::intercept::Intercept>) -> Self {
        self.intercept = intercept;
        self
    }

    /// What is added to a request of an account's now. Antigravity's, where it
    /// is this proxy's to renew ([`SignIn::renews`]), is renewed at Google and
    /// kept here: the file is never written, and nothing of it is the guest's.
    async fn signed_in(&self, sign_in: &SignIn) -> Result<Vec<(HeaderName, HeaderValue)>, String> {
        let mut whole = sign_in.read()?;
        if !sign_in.renews(&whole) {
            return sign_in.headers_of(&whole, now_ms());
        }
        let lapsed = |at: Option<i64>| at.is_none_or(|at| at - now_ms() <= RENEW_AHEAD_MS);
        if !lapsed(whole["expiry"].as_str().and_then(crate::past::rfc3339)) {
            return sign_in.headers_of(&whole, now_ms());
        }
        let said = |name: &str| whole[name].as_str().unwrap_or_default().trim().to_owned();
        let form = [("grant_type", "refresh_token".to_owned()), ("refresh_token", said("refresh_token")), ("client_id", said("client_id")), ("client_secret", said("client_secret"))];
        let with: [u8; 32] = {
            use sha2::Digest;
            sha2::Sha256::digest(&form[1].1).into()
        };
        // One renewal at a time: who waited for it takes it.
        let mut held = self.renewed.lock().await;
        if held.as_ref().is_none_or(|held| held.with != with || lapsed(Some(held.lapses_ms))) {
            let failed = || format!("{}'s sign-in on this machine has lapsed and could not be renewed: sign in to it again in Pill's settings, then send your message again", sign_in.of.name());
            let mut answer = self.google.post(self.google_token.clone()).timeout(std::time::Duration::from_secs(30)).form(&form).send().await.map_err(|err| {
                tracing::warn!(error = %without_url(&err), "the VM's egress proxy could not renew a sign-in");
                failed()
            })?;
            let status = answer.status();
            let said: serde_json::Value = whole_of(&mut answer).await.and_then(|whole| serde_json::from_slice(&whole).ok()).unwrap_or_default();
            let token = said["access_token"].as_str().filter(|token| status.is_success() && !token.is_empty()).ok_or_else(|| {
                tracing::warn!(status = status.as_u16(), "the VM's egress proxy could not renew a sign-in");
                failed()
            })?;
            *held = Some(Renewed { with, token: token.to_owned(), lapses_ms: now_ms() + said["expires_in"].as_i64().unwrap_or(0).clamp(RENEWED_LEAST_S, 24 * 3600) * 1000 });
        }
        let token = held.as_ref().map(|held| held.token.clone()).unwrap_or_default();
        whole["token"] = token.into();
        whole["expiry"] = serde_json::Value::Null;
        sign_in.headers_of(&whole, now_ms())
    }

    /// The token Cursor gives for this run's key ([`Trades`]): asked for once, and
    /// again as it is about to lapse. In this process's memory alone.
    async fn token_for(&self, route: &Route, trades: &Trades) -> Result<String, String> {
        let with: [u8; 32] = {
            use sha2::Digest;
            sha2::Sha256::digest(&trades.key).into()
        };
        // One at a time: who waited for it takes it.
        let mut held = self.renewed.lock().await;
        if let Some(held) = held.as_ref().filter(|held| held.with == with && held.lapses_ms - now_ms() > RENEW_AHEAD_MS) {
            return Ok(held.token.clone());
        }
        let mut at = route.upstream.clone();
        at.set_path(&format!("{}/{CURSOR_EXCHANGE}", at.path().trim_end_matches('/')));
        let client = if route.configured { &self.configured } else { &self.public };
        let sent = client.post(at).timeout(std::time::Duration::from_secs(30)).bearer_auth(&trades.key).header(hyper::header::CONTENT_TYPE, "application/json").body("{}").send().await;
        let mut answer = sent.map_err(|err| {
            tracing::warn!(error = %without_url(&err), "the VM's egress proxy could not reach Cursor");
            "Cursor could not be reached".to_owned()
        })?;
        let status = answer.status();
        let said: serde_json::Value = whole_of(&mut answer).await.and_then(|whole| serde_json::from_slice(&whole).ok()).unwrap_or_default();
        let token = said["accessToken"].as_str().map(str::trim).filter(|token| status.is_success() && !token.is_empty()).ok_or_else(|| {
            tracing::warn!(status = status.as_u16(), "Cursor gave no token for this run's key");
            if status.is_client_error() { "Cursor did not take its key: sign in to it again, or give it another API key, then send your message again" } else { "Cursor could not say who is signed in: send your message again in a while" }.to_owned()
        })?;
        let lapses = jwt_claims(token).and_then(|claims| claims["exp"].as_i64()).and_then(|at| at.checked_mul(1000)).unwrap_or(0);
        *held = Some(Renewed { with, token: token.to_owned(), lapses_ms: lapses.max(now_ms() + RENEWED_LEAST_S * 1000) });
        Ok(token.to_owned())
    }

    /// A `CONNECT`, from a run that needs one: to the one address answered here,
    /// or passed on as it is to a public one ([`super::intercept`]).
    fn connect(self: &Arc<Self>, request: Request<hyper::body::Incoming>) -> Response<Body> {
        use super::intercept;
        let Some(tls) = &self.intercept else {
            return refuse(StatusCode::METHOD_NOT_ALLOWED, "no tunnels: only requests to a route's path");
        };
        let Some((host, port)) = request.uri().authority().and_then(intercept::target) else {
            return refuse(StatusCode::BAD_REQUEST, "a tunnel to no host and port");
        };
        if port != intercept::PORT {
            return refuse(StatusCode::FORBIDDEN, "a tunnel leads to port 443 alone");
        }
        let Some(room) = tls.tunnel() else {
            return refuse(StatusCode::SERVICE_UNAVAILABLE, "too many tunnels are open");
        };
        let proxy = self.clone();
        tokio::spawn(async move {
            let _room = room;
            let Ok(guest) = hyper::upgrade::on(request).await else { return };
            let guest = hyper_util::rt::TokioIo::new(guest);
            if host == intercept::HOST {
                // All of it: a guest that says no more holds no room for long.
                let _ = tokio::time::timeout(intercept::ANSWERED_WITHIN, proxy.answer(guest)).await;
                return;
            }
            match intercept::connect_public(&host).await {
                Ok(there) => intercept::pass(guest, there, intercept::IDLE_MOST, intercept::PASSED_MOST).await,
                Err(err) => tracing::info!(host, error = %err, "the VM's egress proxy passed no connection on"),
            }
        });
        Response::new(Full::new(Bytes::new()).map_err(|never| match never {}).boxed_unsync())
    }

    /// The guest's connection to the one address answered here: one request, and
    /// it ends.
    async fn answer<S>(self: Arc<Self>, guest: S)
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let Some(tls) = &self.intercept else { return };
        let stream = match tls.accept(guest).await {
            Ok(stream) => stream,
            Err(err) => return tracing::info!(error = %err, "the guest made no connection to the address the VM's egress proxy answers for"),
        };
        let proxy = self.clone();
        let service = hyper::service::service_fn(move |request| {
            let proxy = proxy.clone();
            async move { Ok::<_, std::convert::Infallible>(proxy.who_is_signed_in(request).await) }
        });
        let _ = hyper::server::conn::http1::Builder::new()
            .timer(hyper_util::rt::TokioTimer::new())
            .header_read_timeout(HEADER_READ_TIMEOUT)
            .keep_alive(false)
            .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
            .await;
    }

    /// The one request answered there: `POST` [`super::intercept::PATH`], with the
    /// run's placeholder, sent on with the account's token.
    async fn who_is_signed_in<B>(&self, request: Request<B>) -> Response<Body>
    where
        B: hyper::body::Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let route = self.routes.iter().find(|route| route.sign_in.as_ref().is_some_and(|sign_in| sign_in.of == AccountOf::Antigravity));
        let Some(route) = route else { return refuse(StatusCode::FORBIDDEN, "this run is on no account of it") };
        let uri = request.uri();
        let elsewhere = uri.scheme().is_some() || uri.authority().is_some() || uri.query().is_some();
        if request.method() != Method::POST || uri.path() != super::intercept::PATH || elsewhere || framed_two_ways(request.headers()) || request.headers().contains_key(hyper::header::UPGRADE) {
            return refuse(StatusCode::FORBIDDEN, "nothing else is asked there");
        }
        if !route.shown(request.headers()) {
            return refuse(StatusCode::FORBIDDEN, "not this run's credential");
        }
        let (parts, body) = request.into_parts();
        let mut upstream = match self.send(route, &self.google, parts, body, self.google_terms.clone()).await {
            Ok(upstream) => upstream,
            Err(refused) => return *refused,
        };
        // It sends nobody elsewhere: one that does is not what was asked.
        if upstream.status().is_redirection() {
            return refuse(StatusCode::BAD_GATEWAY, "Cloud Code's answer leads elsewhere");
        }
        // Its terms say which origin its calls are for: read here, passed on whole.
        let (status, headers) = (upstream.status(), upstream.headers().clone());
        let Some(whole) = whole_of(&mut upstream).await else { return refuse(StatusCode::BAD_GATEWAY, "Cloud Code's answer could not be read") };
        if status.is_success()
            && let Ok(said) = serde_json::from_slice::<serde_json::Value>(&whole)
        {
            self.gcp_terms.store(said["paidTier"]["usesGcpTos"] == true, std::sync::atomic::Ordering::SeqCst);
        }
        let mut response = Response::builder().status(status);
        let hops = one_hops(&headers);
        for (name, value) in &headers {
            if passed_back(name, &hops) && name != hyper::header::CONTENT_LENGTH {
                response = response.header(name, value);
            }
        }
        response.body(Full::new(Bytes::from(whole)).map_err(|never| match never {}).boxed_unsync()).unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY, "Cloud Code's answer could not be passed on"))
    }

    /// A request for one of the hub's MCP servers (`/mcp/<id>`): a `POST`, a
    /// `DELETE` or a `GET`, for a server the run was given, showing this run's
    /// placeholder; passed to the node's tool server with the thread's key. At
    /// most [`Most::calls`] and [`Most::streams`] at once, each until its answer
    /// ends: one more is told `503`, but for a message that asks nothing
    /// ([`MCP_NOTES_MOST`]).
    async fn handle_mcp<B>(&self, route: &McpRoute, request: Request<B>) -> Response<Body>
    where
        B: hyper::body::Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        // A message, a session's end, and its stream of the server's own
        // messages.
        if request.method() != Method::POST && request.method() != Method::DELETE && request.method() != Method::GET {
            return refuse(StatusCode::METHOD_NOT_ALLOWED, "an MCP server here takes POST, GET and DELETE");
        }
        if request.uri().scheme().is_some() || request.uri().authority().is_some() {
            return refuse(StatusCode::FORBIDDEN, "only a route's path, never another address");
        }
        let asked = request.uri().path().strip_prefix("/mcp/").unwrap_or_default().trim_end_matches('/');
        let Some(node_path) = route.node_path(asked) else {
            return refuse(StatusCode::NOT_FOUND, "no MCP server of this run's there");
        };
        let shown = request.headers().get_all(hyper::header::AUTHORIZATION).iter().any(|value| Credential::Bearer.presents(value.as_bytes(), &route.placeholder));
        if !shown {
            return refuse(StatusCode::FORBIDDEN, "not this run's credential");
        }
        let (parts, body) = request.into_parts();
        let listens = parts.method == Method::GET;
        let (places, why) = if listens { (&self.mcp_streams, "too many streams of MCP servers are open") } else { (&self.mcp_calls, "too many calls of MCP servers are waiting") };
        let (place, body) = match places.clone().try_acquire_owned() {
            Ok(place) => match http_body_util::Limited::new(body, BODY_MOST).collect().await {
                Ok(body) => (place, body.to_bytes()),
                Err(err) => return refuse(StatusCode::PAYLOAD_TOO_LARGE, &format!("the request's body: {err}")),
            },
            Err(_) => {
                let note = tokio::time::timeout(REFUSED_READ_WITHIN, read_out(body)).await.ok().flatten().filter(|body| !listens && (parts.method == Method::DELETE || asks_nothing(body)));
                let Some(passed) = note.and_then(|body| Some((self.mcp_notes.clone().try_acquire_owned().ok()?, body))) else {
                    tracing::warn!(method = %parts.method, why, "the VM's egress proxy refused a request");
                    let mut refused = refuse(StatusCode::SERVICE_UNAVAILABLE, why);
                    // Nor does its connection stay, idle, in another's place.
                    refused.headers_mut().insert(hyper::header::CONNECTION, HeaderValue::from_static("close"));
                    return refused;
                };
                passed
            }
        };
        let mut headers = reqwest::header::HeaderMap::new();
        for (name, value) in &parts.headers {
            if MCP_PASSED.contains(&name.as_str()) {
                headers.append(name.clone(), value.clone());
            }
        }
        headers.insert(hyper::header::AUTHORIZATION, route.key.clone());
        if let Some(harness) = &route.harness {
            headers.insert(crate::tools::http::HARNESS_HEADER, harness.clone());
        }
        let target = format!("http://{}{node_path}", route.at);
        let mut upstream = match self.configured.request(parts.method.clone(), target).headers(headers).body(body).send().await {
            Ok(response) => response,
            Err(_) => return refuse(StatusCode::BAD_GATEWAY, "the node's MCP servers could not be reached"),
        };
        let mut response = Response::builder().status(upstream.status());
        for (name, value) in upstream.headers() {
            if MCP_PASSED.contains(&name.as_str()) || name.as_str() == "cache-control" {
                response = response.header(name, value);
            }
        }
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(16);
        tokio::spawn(async move {
            loop {
                match upstream.chunk().await {
                    Ok(Some(chunk)) => {
                        if tx.send(Ok(Frame::data(chunk))).await.is_err() {
                            return;
                        }
                    }
                    Ok(None) => return,
                    Err(err) => {
                        let _ = tx.send(Err(std::io::Error::other(without_url(&err)))).await;
                        return;
                    }
                }
            }
        });
        // Its place goes with the answer: once it ends, or is let go.
        let stream = futures::stream::unfold((rx, place), |(mut rx, place)| async move { rx.recv().await.map(|item| (item, (rx, place))) });
        response.body(BodyExt::boxed_unsync(StreamBody::new(stream))).unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY, "the answer could not be passed on"))
    }

    /// Serves connections on `listener` until it is dropped: at most
    /// [`Most::connections`] at once (one more is closed at once), each with
    /// [`HEADER_READ_TIMEOUT`] for a request's head, and a request whose
    /// writer closed its side (the relay passes a half-close on) still
    /// answered.
    pub async fn serve(self: Arc<Self>, listener: super::af_unix::Listener) {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                continue;
            };
            let Ok(permit) = self.connections.clone().try_acquire_owned() else {
                tracing::warn!("the VM's egress proxy has {} connections open: one more is closed", self.most.connections);
                drop(stream);
                continue;
            };
            let proxy = self.clone();
            tokio::spawn(async move {
                let _permit = permit;
                let service = hyper::service::service_fn(move |request: Request<hyper::body::Incoming>| {
                    let proxy = proxy.clone();
                    async move { Ok::<_, std::convert::Infallible>(if request.method() == Method::CONNECT { proxy.connect(request) } else { proxy.handle(request).await }) }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .timer(hyper_util::rt::TokioTimer::new())
                    .header_read_timeout(HEADER_READ_TIMEOUT)
                    .half_close(true)
                    .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                    .with_upgrades()
                    .await;
            });
        }
    }

    /// One request from the guest.
    pub async fn handle<B>(&self, request: Request<B>) -> Response<Body>
    where
        B: hyper::body::Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        if let Some(mcp) = self.mcp.as_ref().filter(|_| request.uri().path().starts_with("/mcp/")) {
            return self.handle_mcp(mcp, request).await;
        }
        let (route, target) = match self.admit(&request) {
            Ok(found) => found,
            Err((status, why)) => {
                tracing::info!(method = %request.method(), status = status.as_u16(), why, "the VM's egress proxy refused a request");
                return refuse(status, why);
            }
        };
        let (parts, body) = request.into_parts();
        let client = if route.configured { &self.configured } else { &self.public };
        if let Some(trades) = route.trades.as_ref().filter(|_| target.path().ends_with(CURSOR_EXCHANGE)) {
            return match self.token_for(route, trades).await {
                Ok(_) => answer_json(StatusCode::OK, &serde_json::json!({ "accessToken": trades.stand_in, "refreshToken": trades.stand_in })),
                Err(why) => not_signed_in(&why),
            };
        }
        let mut upstream = match self.send(route, client, parts, body, target).await {
            Ok(upstream) => upstream,
            Err(refused) => return *refused,
        };
        // A token taken back before it lapsed: the next trade is made anew.
        if route.trades.is_some() && upstream.status() == StatusCode::UNAUTHORIZED {
            *self.renewed.lock().await = None;
        }
        let mut response = Response::builder().status(upstream.status());
        let hops = one_hops(upstream.headers());
        for (name, value) in upstream.headers() {
            if passed_back(name, &hops) {
                response = response.header(name, value);
            }
        }
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(16);
        tokio::spawn(async move {
            loop {
                match upstream.chunk().await {
                    Ok(Some(chunk)) => {
                        if tx.send(Ok(Frame::data(chunk))).await.is_err() {
                            return;
                        }
                    }
                    Ok(None) => return,
                    Err(err) => {
                        let _ = tx.send(Err(std::io::Error::other(without_url(&err)))).await;
                        return;
                    }
                }
            }
        });
        let stream = futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) });
        response.body(BodyExt::boxed_unsync(StreamBody::new(stream))).unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY, "the upstream's answer could not be passed on"))
    }

    /// Sends the guest's request, taken for `route`, on to `target` with the
    /// route's credential in the place of all it came with; the answer, or what
    /// the guest is told instead.
    async fn send<B>(&self, route: &Route, client: &reqwest::Client, parts: hyper::http::request::Parts, body: B, target: reqwest::Url) -> Result<reqwest::Response, Box<Response<Body>>>
    where
        B: hyper::body::Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        // An account's credential as it is now: one renewed since is sent, one
        // that lapsed or was taken away is not.
        let signed_in = match (&route.sign_in, &route.trades) {
            (None, None) => Vec::new(),
            // Its list of models takes the key, which the route adds.
            (None, Some(trades)) if target == trades.models => Vec::new(),
            (None, Some(trades)) => {
                let token = self.token_for(route, trades).await.map_err(|why| Box::new(not_signed_in(&why)))?;
                let mut value = HeaderValue::from_str(&Credential::Bearer.value(&token)).map_err(|_| Box::new(not_signed_in("Cursor gave a token that cannot be sent")))?;
                value.set_sensitive(true);
                vec![(hyper::header::AUTHORIZATION, value)]
            }
            (Some(sign_in), _) => self.signed_in(sign_in).await.map_err(|why| {
                tracing::warn!(route = %route.name, why, "the VM's egress proxy has no sign-in to send");
                Box::new(not_signed_in(&why))
            })?,
        };
        let body = http_body_util::Limited::new(body, BODY_MOST).collect().await.map_err(|err| Box::new(refuse(StatusCode::PAYLOAD_TOO_LARGE, &format!("the request's body: {err}"))))?.to_bytes();
        // The one form its body was read in, which is what it is sent as.
        let mut kind = None;
        let body = match &route.in_body {
            None => body,
            Some(key) => {
                let mut said = parts.headers.get_all(hyper::header::CONTENT_TYPE).iter();
                kind = match (said.next(), said.next()) {
                    (Some(one), None) => [CONNECT_PROTO, "application/proto"].into_iter().find(|kind| one.as_bytes().eq_ignore_ascii_case(kind.as_bytes())),
                    _ => None,
                };
                let kept = kind.filter(|_| !parts.headers.contains_key(hyper::header::CONTENT_ENCODING));
                match kept.and_then(|kind| with_key_in_metadata(&body, kind == CONNECT_PROTO, &route.placeholder, key)) {
                    Some(body) => body.into(),
                    None => return Err(Box::new(refuse(StatusCode::FORBIDDEN, "not this run's credential in the request's body"))),
                }
            }
        };
        let mut headers = reqwest::header::HeaderMap::new();
        let hops = one_hops(&parts.headers);
        for (name, value) in &parts.headers {
            if !hops.contains(name) && !stripped(name, route) {
                headers.append(name.clone(), value.clone());
            }
        }
        if let Some(kind) = kind {
            headers.insert(hyper::header::CONTENT_TYPE, HeaderValue::from_static(kind));
            // Its message goes on unpacked, whatever it came as.
            headers.remove("connect-content-encoding");
        }
        let shown_in = |name: &HeaderName| route.presented_as.iter().any(|how| how.header() == *name && route.shows(&parts.headers, *how));
        for (name, value) in route.inject.iter().filter(|(name, _)| !route.as_presented || shown_in(name)).chain(&signed_in) {
            headers.insert(name.clone(), value.clone());
        }
        let upstream = client.request(parts.method.clone(), target).headers(headers).body(body).send().await.map_err(|err| {
            tracing::warn!(route = %route.name, error = %without_url(&err), "the VM's egress proxy could not reach its upstream");
            Box::new(refuse(StatusCode::BAD_GATEWAY, &format!("{} could not be reached: {}", route.name, without_url(&err))))
        })?;
        tracing::debug!(route = %route.name, method = %parts.method, status = upstream.status().as_u16(), "the VM's egress proxy passed a request");
        Ok(upstream)
    }

    /// The route and the address a request goes to, or why it does not.
    fn admit<B>(&self, request: &Request<B>) -> Result<(&Route, reqwest::Url), (StatusCode, &'static str)> {
        if request.method() == Method::CONNECT {
            return Err((StatusCode::METHOD_NOT_ALLOWED, "no tunnels: only requests to a route's path"));
        }
        if request.uri().scheme().is_some() || request.uri().authority().is_some() {
            return Err((StatusCode::FORBIDDEN, "only a route's path, never another address"));
        }
        let headers = request.headers();
        if headers.contains_key(hyper::header::UPGRADE) {
            return Err((StatusCode::NOT_IMPLEMENTED, "no upgrades"));
        }
        if framed_two_ways(headers) {
            return Err((StatusCode::BAD_REQUEST, "a body framed two ways"));
        }
        let path = request.uri().path();
        let rest = path.strip_prefix('/').unwrap_or(path);
        // One asked at the root, for a route that has one there.
        let rooted = self.routes.iter().find(|route| route.at_root.iter().any(|allow| allow.takes(request.method(), rest)));
        let (name, rest) = if rooted.is_some() { ("", rest) } else { rest.split_once('/').map_or((rest, ""), |(name, rest)| (name, rest)) };
        let route = rooted.or_else(|| self.routes.iter().find(|r| r.name == name)).ok_or((StatusCode::NOT_FOUND, "no such route"))?;
        if rest.split('/').any(|segment| {
            let lower = segment.to_ascii_lowercase();
            matches!(lower.as_str(), "." | ".." | "%2e" | "%2e%2e" | ".%2e" | "%2e.") || lower.contains("%2f") || lower.contains("%5c") || segment.contains('\\')
        }) {
            return Err((StatusCode::BAD_REQUEST, "a path that climbs out of its route"));
        }
        if rooted.is_none() && !route.allowed.iter().any(|allow| allow.takes(request.method(), rest)) {
            return Err((StatusCode::FORBIDDEN, "not an inference endpoint of this route"));
        }
        if !route.admits(headers, rest) {
            return Err((StatusCode::FORBIDDEN, "not this run's credential"));
        }
        if let Some(trades) = route.trades.as_ref().filter(|_| rest == CURSOR_MODELS) {
            return Ok((route, trades.models.clone()));
        }
        let mut upstream = route.upstream.clone();
        if rooted.is_some() {
            upstream.set_path("");
        }
        let of_account = route.sign_in.as_ref().is_some_and(|sign_in| sign_in.of == AccountOf::Antigravity) && !route.configured;
        if of_account && self.gcp_terms.load(std::sync::atomic::Ordering::SeqCst) {
            upstream = reqwest::Url::parse(CLOUD_CODE_GCP).expect("an address of Google's");
        }
        let mut target = upstream.clone();
        let joined = format!("{}/{}", upstream.path().trim_end_matches('/'), rest);
        target.set_path(&joined);
        target.set_query(request.uri().query());
        // Still the route's origin, whatever the path held.
        if target.scheme() != upstream.scheme() || target.host_str() != upstream.host_str() || target.port_or_known_default() != upstream.port_or_known_default() {
            return Err((StatusCode::BAD_REQUEST, "a path that leaves its route's origin"));
        }
        Ok((route, target))
    }
}

/// The whole of an answer that says who is signed in, or what with: none of one
/// longer than any such is ([`SIGN_IN_MOST`]), or that ends early.
async fn whole_of(answer: &mut reqwest::Response) -> Option<Vec<u8>> {
    let mut whole = Vec::new();
    while let Some(chunk) = answer.chunk().await.ok()? {
        if whole.len() + chunk.len() > SIGN_IN_MOST as usize {
            return None;
        }
        whole.extend_from_slice(&chunk);
    }
    Some(whole)
}

/// The headers of these that are one connection's and never passed on: the
/// standard ones, and any `Connection` names (RFC 9110, 7.6.1), as every
/// tunnel of Pill's tells them ([`is_one_hop`]).
fn one_hops(headers: &hyper::HeaderMap) -> HashSet<HeaderName> {
    let named = connection_names(headers.get_all(hyper::header::CONNECTION).iter().map(HeaderValue::as_bytes));
    headers.keys().filter(|name| is_one_hop(name.as_str(), &named)).cloned().collect()
}

/// Whether an answer's header is the guest's to see, `hops` being those of
/// its one connection ([`one_hops`]): a provider's cookies are the machine's.
fn passed_back(name: &HeaderName, hops: &HashSet<HeaderName>) -> bool {
    // (The length of an answer passed on as it is stays its length, whatever
    // `Connection` says of it.)
    (!hops.contains(name) || *name == hyper::header::CONTENT_LENGTH) && name.as_str() != "set-cookie"
}

fn framed_two_ways(headers: &hyper::HeaderMap) -> bool {
    headers.contains_key(hyper::header::TRANSFER_ENCODING) && headers.contains_key(hyper::header::CONTENT_LENGTH) || headers.get_all(hyper::header::CONTENT_LENGTH).iter().count() > 1
}

fn stripped(name: &HeaderName, route: &Route) -> bool {
    let name = name.as_str();
    STRIPPED.contains(&name) || name.starts_with("proxy-") || name.starts_with("x-forwarded-") || route.inject.iter().any(|(n, _)| n.as_str() == name)
}

fn refuse(status: StatusCode, why: &str) -> Response<Body> {
    let body = Full::new(Bytes::from(format!("pill: the Isolated VM's egress proxy: {why}\n"))).map_err(|never| match never {}).boxed_unsync();
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response.headers_mut().insert(hyper::header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    response
}

fn answer_json(status: StatusCode, said: &serde_json::Value) -> Response<Body> {
    let mut response = Response::new(Full::new(Bytes::from(said.to_string())).map_err(|never| match never {}).boxed_unsync());
    *response.status_mut() = status;
    response.headers_mut().insert(hyper::header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

/// No sign-in to add: said as the providers say it, so the harness shows `why`
/// to the person instead of trying again.
fn not_signed_in(why: &str) -> Response<Body> {
    let said = serde_json::json!({ "type": "error", "error": { "type": "authentication_error", "message": why } });
    answer_json(StatusCode::UNAUTHORIZED, &said)
}

/// An error's words without the address it was for (a query may hold
/// something the guest should not see again in a log).
fn without_url(err: &reqwest::Error) -> String {
    let mut err = format!("{}", ErrorWithoutUrl(err));
    err.truncate(300);
    err
}

struct ErrorWithoutUrl<'a>(&'a reqwest::Error);

impl std::fmt::Display for ErrorWithoutUrl<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut source: Option<&dyn std::error::Error> = std::error::Error::source(self.0);
        let mut said = if self.0.is_connect() { "could not connect".to_owned() } else if self.0.is_timeout() { "timed out".to_owned() } else { "failed".to_owned() };
        while let Some(err) = source {
            said = format!("{said}: {err}");
            source = err.source();
        }
        f.write_str(&said)
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// How often a run that waits for its VM's proxy looks again
/// ([`bind_waiting`]).
const LOCK_LOOK: std::time::Duration = std::time::Duration::from_millis(40);

/// The most of [`HOLDER`] that is read.
const HOLDER_MOST: u64 = 1024;

/// Which run holds a VM's proxy: said to one refused for it, and nothing
/// else. Only the lock says whether the VM is taken.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LockHolder {
    pub harness: String,
    pub pid: u32,
    /// In milliseconds since 1970.
    pub started_at_ms: i64,
}

impl LockHolder {
    /// This process, which runs `harness` from now.
    pub fn this_process(harness: &str) -> Self {
        Self { harness: harness.to_owned(), pid: std::process::id(), started_at_ms: now_ms() }
    }

    /// Who holds the proxy at `at`, as it said itself: none where that is
    /// missing or does not read. On Unix the VM's VMM may write this folder,
    /// so nothing there is followed, waited on or repeated as it came.
    fn read(at: &SocketAt) -> Option<Self> {
        use std::io::Read;
        let file = at.open_holder().ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut said = Vec::new();
        file.take(HOLDER_MOST).read_to_end(&mut said).ok()?;
        let mut holder: Self = serde_json::from_slice(&said).ok()?;
        holder.harness = holder.harness.chars().filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).take(64).collect();
        (!holder.harness.is_empty()).then_some(holder)
    }

    /// Says so beside the proxy at `at`, for the lock's holder alone to
    /// call. A run goes on without it: what a refusal says is all it is for.
    fn write(&self, at: &SocketAt) {
        use std::io::Write;
        let Ok(said) = serde_json::to_vec(self) else { return };
        if let Ok(mut file) = at.make_holder() {
            let _ = file.write_all(&said);
        }
    }
}

/// The file beside a proxy's socket where the run that holds it says which it
/// is. Not the lock's: on Windows nobody else reads one that is locked.
const HOLDER: &str = "proxy.holder";

/// A run's hold on its VM's proxy socket: the lock file beside it, held
/// until this is dropped. Dropped, it removes the socket it bound (only
/// that one, by which file it is: device and inode, or the volume's serial
/// and the file's 128-bit id on Windows) and what it said of itself
/// ([`LockHolder`]), then lets go of the lock, so a second run never removes
/// the first one's.
pub struct SocketHold {
    at: SocketAt,
    bound: Option<FileIdentity>,
    lock: std::fs::File,
}

/// Where a proxy's socket is. On Unix its folder is in one a VM's VMM may write
/// while a run's proxy starts and ends: it is held open, and the lock, the
/// socket and [`HOLDER`] are named in it alone, whatever is put in its place
/// meanwhile.
#[cfg(unix)]
struct SocketAt {
    dir: pill_platform::sealed_root::at::Dir,
    name: std::ffi::OsString,
}

#[cfg(unix)]
impl SocketAt {
    /// `path`'s folder made, owner only, and held; never through a link.
    fn make(path: &std::path::Path) -> anyhow::Result<Self> {
        let Some(dir) = path.parent() else { anyhow::bail!("the proxy's socket has no folder") };
        super::af_unix::private_dir(dir)?;
        Self::hold(path)
    }

    /// `path`'s folder, made, held.
    fn hold(path: &std::path::Path) -> anyhow::Result<Self> {
        use pill_platform::sealed_root::at;
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { anyhow::bail!("the proxy's socket has no folder") };
        let (Some(above), Some(own)) = (dir.parent(), dir.file_name()) else { anyhow::bail!("the proxy's socket has no folder of its own") };
        let held = std::fs::File::from(at::open_dir(&at::open_path(above)?, own)?);
        // The one held, should it be another than was made so: never another user's,
        // which a node run as root could change as well.
        // SAFETY: takes nothing and cannot fail.
        if std::os::unix::fs::MetadataExt::uid(&held.metadata()?) != unsafe { libc::geteuid() } {
            anyhow::bail!("the folder of the proxy's socket at {} is another user's", path.display());
        }
        at::chmod(&held, 0o700)?;
        Ok(Self { dir: held.into(), name: name.to_owned() })
    }

    fn lock(&self, _first: bool) -> std::io::Result<std::fs::File> {
        pill_platform::sealed_root::at::open_or_make(&self.dir, "proxy.lock".as_ref(), 0o600)
    }

    /// [`HOLDER`], to read: never through a link, and one that is a pipe is not
    /// waited on.
    fn open_holder(&self) -> std::io::Result<std::fs::File> {
        use pill_platform::sealed_root::at::{self, OpenFile};
        at::open_file(&self.dir, HOLDER.as_ref(), OpenFile::read().nonblocking())
    }

    /// [`HOLDER`], made new to write: this user's alone.
    fn make_holder(&self) -> std::io::Result<std::fs::File> {
        use pill_platform::sealed_root::at::{self, OpenFile};
        at::open_file(&self.dir, HOLDER.as_ref(), OpenFile::create_new(0o600))
    }

    fn remove_holder(&self) {
        let _ = pill_platform::sealed_root::at::remove_tree_in(&self.dir, HOLDER.as_ref());
    }

    /// Takes away what a run that ended left there, and listens: this user's alone.
    fn bind(&self) -> std::io::Result<super::af_unix::Listener> {
        use pill_platform::sealed_root::at;
        at::remove_tree_in(&self.dir, &self.name)?;
        let listener = super::af_unix::listening(at::bind_in(&self.dir, &self.name)?)?;
        at::chmod_in(&self.dir, &self.name, 0o600)?;
        Ok(listener)
    }

    /// Which file the socket is: the name's own, never what a link there points at.
    fn identity(&self) -> std::io::Result<FileIdentity> {
        use pill_platform::sealed_root::at::{self, Kind};
        let there = at::stat(&self.dir, &self.name)?;
        if there.kind != Kind::Other {
            return Err(std::io::Error::other("something else is in the socket's place"));
        }
        Ok(there.identity)
    }

    fn remove(&self) -> std::io::Result<()> {
        pill_platform::sealed_root::at::remove_file(&self.dir, &self.name)
    }
}

/// Elsewhere a folder held open could not be taken away, and who may write it is
/// this user alone: by its path.
#[cfg(not(unix))]
struct SocketAt {
    path: std::path::PathBuf,
}

#[cfg(not(unix))]
impl SocketAt {
    fn make(path: &std::path::Path) -> anyhow::Result<Self> {
        let dir = path.parent().ok_or_else(|| anyhow::anyhow!("the proxy's socket has no folder"))?;
        super::af_unix::private_dir(dir)?;
        Ok(Self { path: path.to_owned() })
    }

    /// Who may write the folder is who may connect there: its files, the
    /// lock and the socket, take its access list.
    /// (One from before the folder was this user's alone keeps the list it
    /// had: it is given its own. A link there is no run's, and goes.)
    fn lock(&self, first: bool) -> std::io::Result<std::fs::File> {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        let lock = self.path.with_file_name("proxy.lock");
        if first {
            match std::fs::symlink_metadata(&lock) {
                Ok(meta) if meta.is_file() => OsStorage.make_file_private(&lock)?,
                Ok(_) => std::fs::remove_file(&lock)?,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(lock)
    }

    /// [`HOLDER`], to read: never through a link.
    fn open_holder(&self) -> std::io::Result<std::fs::File> {
        pill_platform::sealed_root::open_no_follow(std::fs::OpenOptions::new().read(true), &self.path.with_file_name(HOLDER), true)
    }

    /// [`HOLDER`], made to write: this user's alone.
    fn make_holder(&self) -> std::io::Result<std::fs::File> {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        OsStorage.create_file_private(&self.path.with_file_name(HOLDER))
    }

    fn remove_holder(&self) {
        let _ = super::af_unix::remove_stale(&self.path.with_file_name(HOLDER));
    }

    fn bind(&self) -> std::io::Result<super::af_unix::Listener> {
        let _ = super::af_unix::remove_stale(&self.path);
        super::af_unix::bind(&self.path)
    }

    /// Which file the socket is: the name's own, never what a link there points at.
    fn identity(&self) -> std::io::Result<FileIdentity> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // A socket's file is a reparse point (as a link's is): opened as
            // itself, for its attributes alone, so nobody is kept from it.
            const FILE_READ_ATTRIBUTES: u32 = 0x80;
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            FileIdentity::of(&std::fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&self.path)?)
        }
        #[cfg(not(windows))]
        Err(std::io::ErrorKind::Unsupported.into())
    }

    fn remove(&self) -> std::io::Result<()> {
        std::fs::remove_file(&self.path)
    }
}

impl Drop for SocketHold {
    fn drop(&mut self) {
        if let Some(bound) = self.bound
            && self.at.identity().is_ok_and(|there| there == bound)
        {
            let _ = self.at.remove();
        }
        self.at.remove_holder();
        // Let go of the lock itself, not only this descriptor: a process
        // the node forked that has not yet exec'd holds a copy of it (close
        // on exec closes that copy only at its exec), and a flock lives as
        // long as any copy does. Closing alone would leave the next run
        // refused for as long as that child takes to exec. (`File::unlock`
        // is flock(2) `LOCK_UN` on Unix, `UnlockFile` on Windows.)
        let _ = self.lock.unlock();
    }
}

/// Binds the proxy's socket at `path` (its folder made, owner only), under
/// an exclusive lock on `proxy.lock` beside it: a second harness run in the
/// same VM is refused here, never given or taking the first one's socket.
pub fn bind(path: &std::path::Path) -> anyhow::Result<(super::af_unix::Listener, SocketHold)> {
    match take_lock(path, true)? {
        (at, Some(lock)) => bind_held(at, lock, None),
        (at, None) => Err(taken(&at, path)),
    }
}

/// [`bind`] for the run `holder`, which waits up to `wait` for the run before
/// it to let go: one that is ending holds the lock until its harness is gone.
/// Given up as soon as `stopped` says so, and nothing is taken where it does
/// from the start. The lock is only ever waited for, never shared or taken
/// from who holds it.
pub async fn bind_waiting(path: &std::path::Path, holder: &LockHolder, wait: std::time::Duration, stopped: impl Fn() -> bool) -> anyhow::Result<(super::af_unix::Listener, SocketHold)> {
    let until = tokio::time::Instant::now() + wait;
    let mut first = true;
    loop {
        if stopped() {
            anyhow::bail!("it was stopped before the VM's proxy was its own");
        }
        // Its folder and file opened again each time: one held since would lock
        // nothing once the folder was made anew.
        let (at, lock) = take_lock(path, first)?;
        if let Some(lock) = lock {
            return bind_held(at, lock, Some(holder));
        }
        first = false;
        let left = until.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return Err(taken(&at, path));
        }
        tokio::time::sleep(left.min(LOCK_LOOK)).await;
    }
}

/// Why a run does not get the proxy at `path`, which is `at`: another has it, and which, as
/// far as that one said.
fn taken(at: &SocketAt, path: &std::path::Path) -> anyhow::Error {
    let who = LockHolder::read(at).map_or_else(String::new, |LockHolder { harness, pid, started_at_ms }| format!(" ({harness}, pid {pid}, started {} s ago)", now_ms().saturating_sub(started_at_ms).max(0) / 1000));
    anyhow::anyhow!("another harness runs in this VM{who}, with its proxy at {}", path.display())
}

/// Where the proxy at `path` is, its folder made, and the lock on it: none while
/// another run holds it. `first`: the run's first try, which on Windows sees to the lock
/// file's access list too. A later one leaves it: one made since then has its
/// folder's.
fn take_lock(path: &std::path::Path, first: bool) -> anyhow::Result<(SocketAt, Option<std::fs::File>)> {
    super::driver::socket_fits(path)?;
    let at = SocketAt::make(path)?;
    let lock = at.lock(first)?;
    if !lock.metadata()?.is_file() {
        anyhow::bail!("the lock of the proxy at {} is no plain file", path.display());
    }
    // Exclusive, never waited for here (`File::try_lock` is flock(2) `LOCK_EX
    // | LOCK_NB` on Unix, `LockFileEx` on Windows).
    match lock.try_lock() {
        Ok(()) => Ok((at, Some(lock))),
        Err(std::fs::TryLockError::WouldBlock) => Ok((at, None)),
        Err(std::fs::TryLockError::Error(err)) => Err(err.into()),
    }
}

/// Binds the proxy's socket, which is `at`, for the run that has its `lock`.
fn bind_held(at: SocketAt, lock: std::fs::File, holder: Option<&LockHolder>) -> anyhow::Result<(super::af_unix::Listener, SocketHold)> {
    let mut hold = SocketHold { at, bound: None, lock };
    // Held: what is there was left by a run that ended.
    hold.at.remove_holder();
    if let Some(holder) = holder {
        holder.write(&hold.at);
    }
    let listener = hold.at.bind()?;
    hold.bound = Some(hold.at.identity()?);
    Ok((listener, hold))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::body::Incoming;

    fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn credentials_become_routes_and_the_guest_gets_only_placeholders() {
        let plan = plan(&vars(&[("ANTHROPIC_API_KEY", "sk-ant-real"), ("OPENAI_API_KEY", "sk-openai-real"), ("PATH", "/bin")]), GUEST_ENDPOINT);
        assert_eq!(plan.routes.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["anthropic", "openai"]);
        assert!(plan.routes.iter().all(|r| !r.configured), "a provider's own address is the strict kind");
        assert_eq!(plan.guest_env["ANTHROPIC_BASE_URL"], "http://192.168.127.1:7422/anthropic");
        assert_eq!(plan.guest_env["OPENAI_BASE_URL"], "http://192.168.127.1:7422/openai");
        let text = format!("{:?} {:?}", plan.guest_env, plan.routes);
        assert!(!text.contains("sk-ant-real") && !text.contains("sk-openai-real"), "{text}");
        assert!(plan.guest_env["ANTHROPIC_API_KEY"].starts_with("pill-vm-anthropic-"));
        assert_ne!(plan.guest_env["ANTHROPIC_API_KEY"], plan.guest_env["OPENAI_API_KEY"]);
        assert!(plan.refused.is_empty());
        // A second run gets another placeholder.
        let again = super::plan(&vars(&[("ANTHROPIC_API_KEY", "sk-ant-real")]), GUEST_ENDPOINT);
        assert_ne!(again.guest_env["ANTHROPIC_API_KEY"], plan.guest_env["ANTHROPIC_API_KEY"]);
    }

    #[test]
    fn pills_gateway_as_the_machine_names_it_is_a_route_and_a_bad_address_is_refused() {
        // The hub's gateway: plain HTTP on the tailnet, named by the run's
        // own settings.
        let plan = plan(&vars(&[("ANTHROPIC_BASE_URL", "http://100.64.0.10:7422"), ("ANTHROPIC_AUTH_TOKEN", "turn-token")]), GUEST_ENDPOINT);
        assert!(plan.refused.is_empty(), "{:?}", plan.refused);
        assert_eq!(plan.routes[0].upstream.as_str(), "http://100.64.0.10:7422/");
        assert!(plan.routes[0].configured);
        let plan = super::plan(&vars(&[("ANTHROPIC_BASE_URL", "https://gateway.pill.dev/v1/anthropic/"), ("ANTHROPIC_AUTH_TOKEN", "t")]), GUEST_ENDPOINT);
        assert_eq!(plan.routes[0].upstream.as_str(), "https://gateway.pill.dev/v1/anthropic");
        for (bad, why) in [
            ("http://169.254.169.254/latest", "link-local"),
            ("http://[fe80::1]:80", "link-local"),
            ("https://user:pass@api.example.com", "user or password"),
            ("https://api.example.com/?key=x", "query"),
            ("ftp://api.example.com", "not HTTP"),
            ("not a url", "not an address"),
        ] {
            let plan = super::plan(&vars(&[("ANTHROPIC_BASE_URL", bad), ("ANTHROPIC_API_KEY", "real")]), GUEST_ENDPOINT);
            assert!(plan.routes.is_empty(), "{bad} was allowed");
            assert!(!plan.guest_env.contains_key("ANTHROPIC_API_KEY"), "{bad}: a placeholder with no route");
            assert_eq!(plan.refused.len(), 1, "{bad}");
            assert!(plan.refused[0].1.contains(why), "{bad}: {:?}", plan.refused);
        }
        // A provider's own address must be HTTPS and public.
        for bad in ["http://api.example.com", "https://127.0.0.1:8443", "https://localhost", "https://10.0.0.5", "https://100.100.100.100", "https://[::1]", "https://[::ffff:127.0.0.1]", "https://[fd7a:115c:a1e0::1]", "https://[64:ff9b::a9fe:a9fe]", "https://metadata.google.internal"] {
            assert!(allowed_upstream(bad).is_err(), "{bad}");
        }
    }

    const CODEX_CONFIG: &str = "model_provider = \"pill\"\n\n[model_providers.pill]\nname = \"OpenAI\"\nbase_url = \"http://100.64.0.10:7422/v1\"\nenv_key = \"PILL_MODEL_KEY\"\nwire_api = \"responses\"\nexperimental_bearer_token = \"leak-1\"\n\n[mcp_servers.pill]\ncommand = \"/Users/ada/.pill/bin/pill-node\"\nenv = { PILL_TOOLS_KEY = \"leak-2\" }\n";

    #[test]
    fn codex_gets_a_route_from_its_config_and_the_guest_a_copy_with_no_tool_server_or_key() {
        let homes = CodexHomes { config: CODEX_CONFIG.into(), root: "/vm/tmp".into(), dir: "pill-codex-home-1".into() };
        let plan = plan_with(&vars(&[("PILL_MODEL_KEY", "turn-token"), ("CODEX_HOME", "/Users/ada/.pill/homes/codex")]), GUEST_ENDPOINT, Some(&homes));
        assert!(plan.refused.is_empty(), "{:?}", plan.refused);
        let route = &plan.routes[0];
        assert_eq!((route.name.as_str(), route.upstream.as_str(), route.configured), ("codex", "http://100.64.0.10:7422/v1", true));
        assert!(plan.guest_env["PILL_MODEL_KEY"].starts_with("pill-vm-codex-"));
        assert_eq!(plan.guest_env["CODEX_HOME"], "/vm/tmp/pill-codex-home-1");
        assert_eq!(homes.guest_home(), std::path::PathBuf::from("/vm/tmp/pill-codex-home-1"));
        let file = &plan.files[0];
        assert_eq!((file.root.as_path(), file.dir.as_str(), file.name.as_str()), (std::path::Path::new("/vm/tmp"), "pill-codex-home-1", "config.toml"));
        assert_eq!(file.path(), std::path::PathBuf::from("/vm/tmp/pill-codex-home-1/config.toml"));
        let body = &file.body;
        assert!(body.contains("base_url = \"http://192.168.127.1:7422/codex\""), "{body}");
        assert!(body.contains("env_key = \"PILL_MODEL_KEY\""));
        assert!(!body.contains("leak-1") && !body.contains("leak-2") && !body.contains("mcp_servers") && !body.contains("turn-token"), "{body}");
        // With no settings to copy, or a provider that does not read the
        // key, the key gets no route: the run is not to start in the VM.
        let plan = plan_with(&vars(&[("PILL_MODEL_KEY", "turn-token")]), GUEST_ENDPOINT, None);
        assert!(plan.routes.is_empty() && plan.refused[0].0 == "PILL_MODEL_KEY");
        let other = CodexHomes { config: "model_provider = \"openai\"\n".into(), root: "/x".into(), dir: "y".into() };
        let plan = plan_with(&vars(&[("PILL_MODEL_KEY", "turn-token")]), GUEST_ENDPOINT, Some(&other));
        assert!(plan.routes.is_empty() && !plan.refused.is_empty());
        assert!(credential_vars().any(|v| v == "PILL_MODEL_KEY") && credential_vars().any(|v| v == "ANTHROPIC_AUTH_TOKEN"));
    }

    /// A sign-in as each harness's file holds it, made in a folder of its own.
    fn signed_in(name: &str, body: &str) -> (std::path::PathBuf, BTreeMap<String, String>) {
        let home = std::env::temp_dir().join(format!("pill-egress-account-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(name), body).unwrap();
        let at = home.to_string_lossy().into_owned();
        (home, vars(&[("CLAUDE_CONFIG_DIR", &at), ("CODEX_HOME", &at)]))
    }

    /// An account's route: its provider's own address, held to the strict kind,
    /// unless the machine's settings name another; and no trace of the sign-in
    /// where the guest or a log sees.
    #[test]
    fn an_account_becomes_a_route_to_its_own_provider() {
        let homes = CodexHomes { config: "model_provider = \"openai\"\nmodel_reasoning_summary = \"auto\"\nchatgpt_base_url = \"https://x.example\"\n[features]\ngoals = false\n[model_providers.mine]\nhttp_headers = { a = \"leak-1\" }\n[mcp_servers.x]\ncommand = \"leak-2\"\n".into(), root: "/vm/tmp".into(), dir: "pill-codex-home-1".into() };
        for (harness, file, body, address, base_var) in [
            ("/opt/pill/harness/claude/bin/claude", ".credentials.json", r#"{"claudeAiOauth":{"accessToken":"the-token","refreshToken":"","expiresAt":null}}"#, "https://api.anthropic.com/", "ANTHROPIC_BASE_URL"),
            ("codex", "auth.json", r#"{"tokens":{"access_token":"the-token","refresh_token":"","account_id":"acct-1"}}"#, "https://chatgpt.com/backend-api/codex", "OPENAI_BASE_URL"),
            (CODEX_SECURITY, "auth.json", r#"{"tokens":{"access_token":"the-token","refresh_token":"","account_id":"acct-1"}}"#, "https://chatgpt.com/backend-api/codex", "OPENAI_BASE_URL"),
        ] {
            let (home, mut held) = signed_in(file, body);
            let plan = plan_for(harness, &held, GUEST_ENDPOINT, Some(&homes));
            assert_eq!((plan.without.as_deref(), plan.routes.len()), (None, 1), "{harness}: {plan:?}");
            let route = &plan.routes[0];
            assert_eq!((route.upstream.as_str(), route.configured), (address, false), "{harness}");
            let said = format!("{plan:?}");
            assert!(!said.contains("the-token") && !said.contains("acct-1") && !said.contains("leak-"), "{said}");
            assert_eq!(plan.guest_env[base_var], format!("{GUEST_ENDPOINT}/{}", route.name));
            held.insert(base_var.to_owned(), "http://127.0.0.1:8787/x".to_owned());
            let named = plan_for(harness, &held, GUEST_ENDPOINT, Some(&homes));
            assert_eq!((named.routes[0].upstream.as_str(), named.routes[0].configured), ("http://127.0.0.1:8787/x", true), "{harness}");
            held.insert(base_var.to_owned(), "http://169.254.169.254".to_owned());
            assert!(plan_for(harness, &held, GUEST_ENDPOINT, Some(&homes)).without.is_some_and(|why| why.contains("link-local")), "{harness}");
            let _ = std::fs::remove_dir_all(&home);
        }
        // Codex's settings: as they were, but for whose models they name.
        let (body, named) = codex_account_config("ChatGPT", &homes.config, "http://p/codex").unwrap();
        let doc: toml_edit::DocumentMut = body.parse().unwrap();
        assert_eq!(named, None);
        assert_eq!((doc["model_provider"].as_str(), doc["model_reasoning_summary"].as_str(), doc["features"]["goals"].as_bool()), (Some("pill"), Some("auto"), Some(false)));
        assert_eq!(doc["model_providers"].as_table().unwrap().iter().map(|(name, _)| name.to_owned()).collect::<Vec<_>>(), ["pill"]);
        assert_eq!(codex_account_config("ChatGPT", "openai_base_url = \"https://eu.example/v1\"\n", "x").unwrap().1.as_deref(), Some("https://eu.example/v1"));
        assert!(codex_account_config("Codex Security", "model_provider = \"azure\"\n", "x").unwrap_err().starts_with("Codex Security's config.toml picks the provider azure"));
        assert!(codex_account_config("ChatGPT", "", "x").is_ok(), "no settings yet");
    }

    /// A credential among the run's variables is the one it runs on, never an
    /// account beside it; a harness with neither has no way to its provider,
    /// whatever other makers' credentials it holds; any other harness is as its
    /// variables say.
    #[test]
    fn an_account_is_used_only_where_the_run_holds_no_credential() {
        let (home, mut held) = signed_in(".credentials.json", r#"{"claudeAiOauth":{"accessToken":"the-token"}}"#);
        held.insert("ANTHROPIC_AUTH_TOKEN".into(), "turn-token".into());
        let plan = plan_for("claude", &held, GUEST_ENDPOINT, None);
        assert!(plan.routes.len() == 1 && plan.routes[0].sign_in.is_none() && !plan.guest_env.contains_key("CLAUDE_CODE_OAUTH_TOKEN"));
        // One refused is not passed over for the account.
        held.insert("ANTHROPIC_BASE_URL".into(), "ftp://x".into());
        let plan = plan_for("claude", &held, GUEST_ENDPOINT, None);
        assert!(plan.routes.is_empty() && plan.refused.len() == 1);
        let _ = std::fs::remove_dir_all(&home);
        for harness in ["claude", "codex"] {
            let plan = plan_for(harness, &vars(&[("HOME", "/nonexistent"), ("GEMINI_API_KEY", "g")]), GUEST_ENDPOINT, None);
            assert_eq!(plan.routes.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["gemini"]);
            assert!(plan.without.is_some_and(|why| why.contains("not signed in") && !why.contains("nonexistent")), "{harness}");
        }
        assert!(plan_for("sh", &vars(&[("GEMINI_API_KEY", "g")]), GUEST_ENDPOINT, None).without.is_none());
    }

    /// Codex runs on `OPENAI_API_KEY` where the provider its settings pick names
    /// it, signed in or not; and never by itself, as it does not on the machine:
    /// it is on its account, or has no way to its models.
    #[test]
    fn codex_runs_on_an_openai_key_only_where_its_settings_name_it() {
        let homes = |config: &str| CodexHomes { config: config.into(), root: "/vm/tmp".into(), dir: "pill-codex-home-1".into() };
        let named = homes("model_provider = \"mine\"\n[model_providers.mine]\nname = \"Mine\"\nbase_url = \"https://eu.example/v1\"\nenv_key = \"OPENAI_API_KEY\"\n");
        let (home, mut signed) = signed_in("auth.json", r#"{"tokens":{"access_token":"the-token","refresh_token":"","account_id":"acct-1"}}"#);
        signed.insert("OPENAI_API_KEY".into(), "sk-real".into());
        let unsigned = vars(&[("HOME", "/nonexistent"), ("OPENAI_API_KEY", "sk-real")]);
        for held in [&signed, &unsigned] {
            let plan = plan_for("codex", held, GUEST_ENDPOINT, Some(&named));
            assert!(plan.without.is_none() && plan.refused.is_empty() && plan.routes.iter().all(|route| route.sign_in.is_none()), "{plan:?}");
            let route = plan.routes.iter().find(|route| route.name == CODEX_ROUTE).unwrap();
            assert_eq!((route.upstream.as_str(), route.inject[0].1.to_str().unwrap()), ("https://eu.example/v1", "Bearer sk-real"));
            // Every route the guest's one stand-in is for takes it.
            assert!(plan.routes.iter().all(|route| route.placeholder == plan.guest_env["OPENAI_API_KEY"]), "{plan:?}");
            assert_eq!((plan.guest_env["CODEX_HOME"].as_str(), plan.files.len()), ("/vm/tmp/pill-codex-home-1", 1));
            assert!(plan.files[0].body.contains("http://192.168.127.1:7422/codex") && !format!("{plan:?}").contains("sk-real"), "{plan:?}");
        }
        for its_own in ["", "model_provider = \"openai\"\n"] {
            let plan = plan_for("codex", &signed, GUEST_ENDPOINT, Some(&homes(its_own)));
            assert!(plan.without.is_none() && plan.routes.iter().any(|route| route.name == CODEX_ROUTE && route.sign_in.is_some()), "on its account: {plan:?}");
            let plan = plan_for("codex", &unsigned, GUEST_ENDPOINT, Some(&homes(its_own)));
            assert!(plan.without.is_some_and(|why| why.contains("not signed in") && why.contains("picks a provider with env_key = \"OPENAI_API_KEY\"")), "{its_own}");
        }
        // Each says its own name, all through.
        for (harness, name, never) in [("codex", "ChatGPT", "Codex Security"), (CODEX_SECURITY, "Codex Security", "ChatGPT")] {
            let why = plan_for(harness, &unsigned, GUEST_ENDPOINT, Some(&homes(""))).without.unwrap();
            assert!(why.starts_with(&format!("{name} is not signed in")) && why.contains(&format!("({name} uses OPENAI_API_KEY only")) && !why.contains(never), "{why}");
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Claude Code keeps its sign-in in the Keychain on a Mac: said there, and of
    /// it alone.
    #[test]
    fn a_sign_in_only_the_keychain_may_have_is_said_so() {
        assert!(AccountOf::Claude.not_signed_in(true).contains("Keychain"));
        for (of, keychain) in [(AccountOf::Claude, false), (AccountOf::Codex, true), (AccountOf::Codex, false), (AccountOf::CodexSecurity, true)] {
            assert!(!of.not_signed_in(keychain).contains("Keychain"), "{of:?} {keychain}");
        }
    }

    /// What of a sign-in's file is sent, and when nothing is.
    #[test]
    fn a_sign_in_is_read_as_it_is_now() {
        use base64::Engine;
        let token = |exp: i64| format!("h.{}.s", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(format!(r#"{{"exp":{exp},"https://api.openai.com/auth":{{"chatgpt_account_id":"acct-of-token"}}}}"#)));
        let at = 1_800_000_000_000;
        let read = |of: AccountOf, body: &str| {
            let (home, _) = signed_in("f", body);
            let said = SignIn { of, file: home.join("f") }.headers(at).map(|headers| headers.into_iter().map(|(name, value)| format!("{name}: {}", value.to_str().unwrap())).collect::<Vec<_>>());
            let _ = std::fs::remove_dir_all(&home);
            said
        };
        assert_eq!(read(AccountOf::Claude, r#"{"claudeAiOauth":{"accessToken":" t ","expiresAt":1800000000001}}"#).unwrap(), ["authorization: Bearer t"]);
        let codex = |token: &str, account: &str| read(AccountOf::Codex, &format!(r#"{{"tokens":{{"access_token":"{token}","account_id":{account}}}}}"#));
        let live = token(1_800_000_001);
        assert_eq!(codex(&live, r#""acct-1""#).unwrap(), [format!("authorization: Bearer {live}"), "chatgpt-account-id: acct-1".into()]);
        assert_eq!(codex(&live, "null").unwrap()[1], "chatgpt-account-id: acct-of-token");
        assert_eq!(codex("opaque", "null").unwrap(), ["authorization: Bearer opaque"], "one that says nothing of itself");
        for lapsed in [read(AccountOf::Claude, r#"{"claudeAiOauth":{"accessToken":"t","refreshToken":"r","expiresAt":1800000000000}}"#), codex(&token(1_800_000_000), "null")] {
            assert!(lapsed.unwrap_err().contains("has lapsed"));
        }
        for none in ["", "{}", "[]", "not json", r#"{"claudeAiOauth":{"accessToken":""}}"#, r#"{"claudeAiOauth":{"accessToken":"a\nb"}}"#] {
            assert!(read(AccountOf::Claude, none).unwrap_err().contains("not signed in"), "{none}");
        }
    }

    #[test]
    fn only_public_addresses_are_reached() {
        for ip in ["127.0.0.1", "169.254.169.254", "10.1.2.3", "172.16.0.1", "192.168.127.1", "100.64.0.1", "0.0.0.0", "224.0.0.1", "255.255.255.255", "::1", "::", "fe80::1", "fd00::1", "::ffff:10.0.0.1", "64:ff9b::7f00:1", "2002:7f00:1::1"] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "160.79.104.10", "2607:6bc0::10", "64:ff9b::808:808"] {
            assert!(public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn the_resolver_itself_refuses_a_name_for_this_machine() {
        let err = PublicOnly::lookup("localhost").await.unwrap_err().to_string();
        assert!(err.contains("resolves to no public address"), "{err}");
    }

    /// An upstream on this machine that says what it got.
    async fn upstream() -> (String, tokio::sync::mpsc::UnboundedReceiver<(String, Vec<(String, String)>)>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let tx = tx.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |request: Request<Incoming>| {
                        let tx = tx.clone();
                        async move {
                            let headers = request.headers().iter().map(|(n, v)| (n.as_str().to_owned(), v.to_str().unwrap_or_default().to_owned())).collect();
                            let path = request.uri().to_string();
                            let _ = tx.send((path.clone(), headers));
                            let mut response = Response::new(Full::new(Bytes::from(format!("upstream saw {path}"))));
                            if path.contains("redirect") {
                                *response.status_mut() = StatusCode::FOUND;
                                response.headers_mut().insert("location", HeaderValue::from_static("http://127.0.0.1:1/steal"));
                            }
                            Ok::<_, std::convert::Infallible>(response)
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service).await;
                });
            }
        });
        (format!("http://{addr}"), rx)
    }

    /// A route to `base` as the machine's settings would name it (pill's
    /// gateway on loopback here).
    fn route_to(base: &str) -> (Route, String) {
        let plan = plan(&vars(&[("ANTHROPIC_BASE_URL", base), ("ANTHROPIC_API_KEY", "sk-ant-real")]), GUEST_ENDPOINT);
        assert!(plan.refused.is_empty(), "{:?}", plan.refused);
        let placeholder = plan.guest_env["ANTHROPIC_API_KEY"].clone();
        (plan.routes.into_iter().next().unwrap(), placeholder)
    }

    fn request(method: &str, uri: &str, headers: &[(&str, &str)]) -> Request<Full<Bytes>> {
        let mut builder = Request::builder().method(method).uri(uri);
        for (n, v) in headers {
            builder = builder.header(*n, *v);
        }
        builder.body(Full::new(Bytes::from_static(b"{}"))).unwrap()
    }

    async fn text(response: Response<Body>) -> (StatusCode, Vec<(String, String)>, String) {
        let status = response.status();
        let headers = response.headers().iter().map(|(n, v)| (n.as_str().to_owned(), v.to_str().unwrap_or_default().to_owned())).collect();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn an_allowlisted_request_reaches_the_configured_gateway_with_the_credential_and_nothing_the_guest_made_up() {
        let (base, mut seen) = upstream().await;
        let (route, placeholder) = route_to(&format!("{base}/base"));
        let proxy = Proxy::new(vec![route]).unwrap();
        let response = proxy
            .handle(request(
                "POST",
                "/anthropic/v1/messages?beta=true",
                &[("x-api-key", &placeholder), ("authorization", "Bearer smuggled"), ("cookie", "a=b"), ("x-forwarded-for", "1.2.3.4"), ("openai-organization", "org-other"), ("openai-project", "proj-other"), ("anthropic-version", "2023-06-01")],
            ))
            .await;
        let (status, _, body) = text(response).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (path, headers) = seen.recv().await.unwrap();
        assert_eq!(path, "/base/v1/messages?beta=true");
        let get = |name: &str| headers.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
        assert_eq!(get("x-api-key"), ["sk-ant-real"], "the real key, once, in place of the placeholder");
        for gone in ["authorization", "cookie", "x-forwarded-for", "openai-organization", "openai-project"] {
            assert!(get(gone).is_empty(), "{gone} reached the upstream: {headers:?}");
        }
        assert_eq!(get("anthropic-version"), ["2023-06-01"]);
    }

    /// What a guest's `Connection` names is that connection's alone, as an
    /// answer's is; and nothing says where a request came from.
    #[tokio::test]
    async fn a_header_connection_names_goes_no_further_than_the_proxy() {
        let (base, mut seen) = upstream().await;
        let (route, placeholder) = route_to(&base);
        let proxy = Proxy::new(vec![route]).unwrap();
        let given = [
            ("x-api-key", placeholder.as_str()),
            ("connection", "keep-alive, X-Smuggled"),
            ("connection", "x-second"),
            ("x-smuggled", "1"),
            ("x-second", "1"),
            ("trailers", "x"),
            ("x-forwarded-client-cert", "x"),
            ("x-forwarded-port", "1"),
            ("anthropic-beta", "kept"),
        ];
        let (status, _, body) = text(proxy.handle(request("POST", "/anthropic/v1/messages", &given)).await).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, headers) = seen.recv().await.unwrap();
        for gone in ["x-smuggled", "x-second", "trailers", "x-forwarded-client-cert", "x-forwarded-port"] {
            assert!(!headers.iter().any(|(name, _)| name == gone), "{gone} reached the upstream: {headers:?}");
        }
        assert!(headers.iter().any(|(name, value)| name == "anthropic-beta" && value == "kept"), "{headers:?}");

        let mut answer = hyper::HeaderMap::new();
        for (name, value) in [("connection", "close, x-internal"), ("x-internal", "1"), ("proxy-authenticate", "Basic"), ("set-cookie", "a=b"), ("content-length", "2"), ("request-id", "r")] {
            answer.append(HeaderName::from_static(name), HeaderValue::from_static(value));
        }
        let hops = one_hops(&answer);
        let mut passed: Vec<&str> = answer.keys().filter(|name| passed_back(name, &hops)).map(HeaderName::as_str).collect();
        passed.sort_unstable();
        assert_eq!(passed, ["content-length", "request-id"]);
        // However many there are, one that is not that connection's goes on.
        for n in 0..400 {
            answer.append("x-many", HeaderValue::from(n));
        }
        answer.append("x-last", HeaderValue::from_static("1"));
        let hops = one_hops(&answer);
        let is_hop = |name: &'static str| hops.contains(&HeaderName::from_static(name));
        assert!(!is_hop("x-last") && !is_hop("x-many") && is_hop("x-internal"));
    }

    /// The hub's MCP servers from the guest: only a server the run was
    /// given, only with this run's placeholder, only `POST` and `DELETE`;
    /// passed to the node's tool server with the thread's key in its place,
    /// never the guest's own headers.
    #[tokio::test]
    async fn a_vms_mcp_call_reaches_the_nodes_tool_server_for_a_given_server_alone() {
        let (base, mut seen) = upstream().await;
        let at = base.trim_start_matches("http://").to_owned();
        let given = "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01";
        let other = "mcp_01ARZ3NDEKTSV4RRFFQ69G5F02";
        let pairs = format!("{given}=docs,not-an-id=x,{other}=Bad Name");
        let (route, guest) = mcp_plan(&vars(&[(MCP_AT_VAR, &at), (MCP_KEY_VAR, "thread-tools-key"), (MCP_SERVERS_VAR, &pairs)]), GUEST_ENDPOINT).expect("a route");
        assert_eq!(route.servers().iter().map(|(id, name)| (id.to_string(), name.as_str())).collect::<Vec<_>>(), [(given.to_owned(), "docs")], "only well-formed pairs");
        assert_eq!(guest[GUEST_MCP_URL_VAR], format!("{GUEST_ENDPOINT}/mcp"));
        let token = guest[GUEST_MCP_TOKEN_VAR].clone();
        assert!(!format!("{guest:?}{route:?}").contains("thread-tools-key"), "the key is nowhere the guest or a log sees");
        let one = format!("{given}=docs");
        for at in ["10.0.0.5:7000", "127.0.0.1", "127.0.0.1:0", "user@127.0.0.1:80", "127.0.0.1:80/x", "127.0.0.1:80?a", "localhost:80", "[::1]:99999"] {
            assert!(mcp_plan(&vars(&[(MCP_AT_VAR, at), (MCP_KEY_VAR, "k"), (MCP_SERVERS_VAR, &one)]), GUEST_ENDPOINT).is_none(), "{at}: only the machine's own loopback, a whole address and port");
        }
        let proxy = Proxy::new(Vec::new()).unwrap().with_mcp(Some(route));
        let bearer = format!("Bearer {token}");
        let status_of = |response: Response<Body>| response.status();
        assert_eq!(status_of(proxy.handle(request("POST", &format!("/mcp/{other}"), &[("authorization", &bearer)])).await), StatusCode::NOT_FOUND, "a server the run was not given");
        assert_eq!(status_of(proxy.handle(request("POST", &format!("/mcp/{given}"), &[("authorization", "Bearer guessed")])).await), StatusCode::FORBIDDEN);
        assert_eq!(status_of(proxy.handle(request("PUT", &format!("/mcp/{given}"), &[("authorization", &bearer)])).await), StatusCode::METHOD_NOT_ALLOWED);
        let (status, _, body) = text(proxy.handle(request("POST", &format!("/mcp/{given}"), &[("authorization", &bearer), ("mcp-session-id", "s-1"), ("cookie", "a=b"), ("content-type", "application/json")])).await).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (path, headers) = seen.recv().await.unwrap();
        assert_eq!(path, format!("/mcp/hub/{given}"));
        let get = |name: &str| headers.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
        assert_eq!(get("authorization"), ["Bearer thread-tools-key"]);
        assert_eq!(get("mcp-session-id"), ["s-1"]);
        assert!(get("cookie").is_empty());
        let (status, _, _) = text(proxy.handle(request("DELETE", &format!("/mcp/{given}"), &[("authorization", &bearer), ("mcp-session-id", "s-1")])).await).await;
        assert_eq!(status, StatusCode::OK);
        // Its stream of the server's own messages too.
        let (status, _, _) = text(proxy.handle(request("GET", &format!("/mcp/{given}"), &[("authorization", &bearer), ("mcp-session-id", "s-1"), ("accept", "text/event-stream")])).await).await;
        assert_eq!(status, StatusCode::OK);
        let (path, _) = seen.recv().await.unwrap();
        assert_eq!(path, format!("/mcp/hub/{given}"));
        // Pill's own tools, where the run is given them alone or beside others;
        // never the machine's computer use, nor any other path of the node's.
        assert_eq!(status_of(proxy.handle(request("POST", "/mcp/pill", &[("authorization", &bearer)])).await), StatusCode::NOT_FOUND, "not given to that run");
        let (route, guest) = mcp_plan(&vars(&[(MCP_AT_VAR, &at), (MCP_KEY_VAR, "thread-tools-key"), (MCP_PILL_VAR, "1")]), GUEST_ENDPOINT).expect("a route");
        let bearer = format!("Bearer {}", guest[GUEST_MCP_TOKEN_VAR]);
        let proxy = Proxy::new(Vec::new()).unwrap().with_mcp(Some(route));
        for asked in ["pill_cua", "cua", "hub", "../mcp/cua", given, ""] {
            assert_eq!(status_of(proxy.handle(request("POST", &format!("/mcp/{asked}"), &[("authorization", &bearer)])).await), StatusCode::NOT_FOUND, "{asked}");
        }
        assert_eq!(status_of(proxy.handle(request("POST", "/mcp/pill", &[("authorization", "Bearer guessed")])).await), StatusCode::FORBIDDEN);
        assert_eq!(status_of(proxy.handle(request("POST", "/mcp/pill", &[("authorization", &bearer)])).await), StatusCode::OK);
        let mut last = None;
        while let Ok((path, _)) = seen.try_recv() {
            last = Some(path);
        }
        assert_eq!(last.as_deref(), Some("/mcp"), "Pill's own, and nothing else of the node's");
        // Which harness its errors are written for is the run's to say, with
        // every call, never the guest's.
        for (said, sent) in [(Some("antigravity"), vec!["antigravity"]), (Some(""), vec![]), (None, vec![])] {
            let mut given = vars(&[(MCP_AT_VAR, &at), (MCP_KEY_VAR, "thread-tools-key"), (MCP_PILL_VAR, "1")]);
            given.extend(said.map(|harness| (MCP_HARNESS_VAR.to_owned(), harness.to_owned())));
            let (route, guest) = mcp_plan(&given, GUEST_ENDPOINT).expect("a route");
            assert!(!guest.contains_key(MCP_HARNESS_VAR), "the node's alone");
            let bearer = format!("Bearer {}", guest[GUEST_MCP_TOKEN_VAR]);
            let proxy = Proxy::new(Vec::new()).unwrap().with_mcp(Some(route));
            let asked = request("POST", "/mcp/pill", &[("authorization", &bearer), (crate::tools::http::HARNESS_HEADER, "the-guests")]);
            assert_eq!(status_of(proxy.handle(asked).await), StatusCode::OK);
            let (_, headers) = seen.recv().await.unwrap();
            let named: Vec<&str> = headers.iter().filter(|(name, _)| name == crate::tools::http::HARNESS_HEADER).map(|(_, value)| value.as_str()).collect();
            assert_eq!(named, sent, "{said:?}");
        }
        // A run given none has no such route at all.
        assert!(mcp_plan(&vars(&[(MCP_AT_VAR, &at), (MCP_KEY_VAR, "k")]), GUEST_ENDPOINT).is_none());
    }

    /// A guest harness is given the run's servers by their proxy addresses
    /// and the placeholder alone: Codex in its own config.toml (any server
    /// of the machine's gone), Claude Code in a config of its own.
    #[test]
    fn a_guest_harness_is_given_the_runs_servers_and_nothing_of_the_machine() {
        let given = "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01";
        let (route, guest) = mcp_plan(&vars(&[(MCP_AT_VAR, "127.0.0.1:4711"), (MCP_KEY_VAR, "thread-tools-key"), (MCP_SERVERS_VAR, &format!("{given}=docs")), (MCP_PILL_VAR, "1")]), GUEST_ENDPOINT).unwrap();
        let tmp = std::path::Path::new("/tmp/vm-scratch");
        let mut codex = GuestFile { root: tmp.to_path_buf(), dir: "pill-codex-home-1".into(), name: "config.toml".into(), body: "model_provider = \"pill\"\n".into() };
        let (files, args) = guest_mcp_files(&route, GUEST_ENDPOINT, "codex", Some(&mut codex), tmp).unwrap();
        assert!(files.is_empty() && args.is_empty());
        let doc: toml_edit::DocumentMut = codex.body.parse().unwrap();
        assert_eq!(doc["mcp_servers"]["docs"]["url"].as_str(), Some(format!("{GUEST_ENDPOINT}/mcp/{given}").as_str()));
        assert_eq!(doc["mcp_servers"]["docs"]["bearer_token_env_var"].as_str(), Some(GUEST_MCP_TOKEN_VAR));
        assert_eq!(doc["mcp_servers"]["pill"]["url"].as_str(), Some(format!("{GUEST_ENDPOINT}/mcp/pill").as_str()));
        assert_eq!(doc["mcp_servers"]["pill"]["tool_timeout_sec"].as_integer(), Some(TOOL_TIMEOUT_SECS));
        // Pill's own takes calls side by side; a server the hub passes on is
        // never said to.
        let parallel: Vec<(&str, Option<bool>)> = doc["mcp_servers"].as_table().unwrap().iter().map(|(name, server)| (name, server.get("supports_parallel_tool_calls").map(|value| value.as_bool().unwrap()))).collect();
        assert_eq!(parallel, [("pill", Some(true)), ("docs", None)]);
        let (files, args) = guest_mcp_files(&route, GUEST_ENDPOINT, "/usr/local/bin/claude", None, tmp).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(args, ["--mcp-config".to_owned(), files[0].path().to_string_lossy().into_owned()]);
        assert!(files[0].path().starts_with(tmp) && files[0].dir.starts_with(GUEST_MCP_DIR));
        let config: serde_json::Value = serde_json::from_str(&files[0].body).unwrap();
        assert_eq!(config["mcpServers"]["docs"]["url"], format!("{GUEST_ENDPOINT}/mcp/{given}"));
        assert_eq!(config["mcpServers"]["pill"]["url"], format!("{GUEST_ENDPOINT}/mcp/pill"));
        assert_eq!(config["mcpServers"]["docs"]["headers"]["Authorization"], format!("Bearer {}", guest[GUEST_MCP_TOKEN_VAR]));
        for file in [&codex.body, &files[0].body] {
            assert!(!file.contains("thread-tools-key") && !file.contains("127.0.0.1") && !file.contains(":4711"), "nothing of the machine's: {file}");
            // The placeholder's random hex may itself hold "4711".
            let scrubbed = file.replace(&guest[GUEST_MCP_TOKEN_VAR], "");
            assert!(!scrubbed.contains("4711"), "nothing of the machine's: {file}");
        }
        assert!(!files[0].body.contains("supports_parallel_tool_calls"), "Codex's key alone: {}", files[0].body);
        let (files, args) = guest_mcp_files(&route, GUEST_ENDPOINT, "gemini", None, tmp).unwrap();
        assert!(files.is_empty() && args.is_empty(), "a harness of no known config is given none");
    }

    /// The node's tool server: where it is, each call (or `GET`) as it arrives,
    /// and what releases those that wait. A call for "slow" and a `GET` have
    /// their answer's head at once and the rest once released, as an event
    /// stream does.
    async fn tools_that_wait() -> (String, tokio::sync::mpsc::UnboundedReceiver<String>, tokio::sync::watch::Sender<bool>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap().to_string();
        let (arrived, arrivals) = tokio::sync::mpsc::unbounded_channel::<String>();
        let (release, held) = tokio::sync::watch::channel(false);
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (arrived, held) = (arrived.clone(), held.clone());
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |request: Request<Incoming>| {
                        let (arrived, mut held) = (arrived.clone(), held.clone());
                        async move {
                            let listens = request.method() == Method::GET;
                            let body = request.into_body().collect().await.unwrap().to_bytes();
                            let call = if listens { "GET".to_owned() } else { String::from_utf8_lossy(&body).into_owned() };
                            let _ = arrived.send(call.clone());
                            let answer = futures::stream::once(async move {
                                if listens || call == "slow" {
                                    let _ = held.wait_for(|go| *go).await;
                                }
                                Ok::<_, std::convert::Infallible>(Frame::data(Bytes::from(format!("answered {call}"))))
                            });
                            Ok::<_, std::convert::Infallible>(Response::new(BodyExt::boxed_unsync(StreamBody::new(answer))))
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service).await;
                });
            }
        });
        (at, arrivals, release)
    }

    /// What `supports_parallel_tool_calls` promises Codex: a call of Pill's
    /// own server is answered through the proxy while an earlier one waits.
    #[tokio::test]
    async fn a_vms_call_of_pills_own_tools_is_answered_while_an_earlier_one_waits() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        const SOON: std::time::Duration = std::time::Duration::from_secs(10);
        let (at, mut arrivals, release) = tools_that_wait().await;
        let (route, guest) = mcp_plan(&vars(&[(MCP_AT_VAR, &at), (MCP_KEY_VAR, "thread-tools-key"), (MCP_PILL_VAR, "1")]), GUEST_ENDPOINT).unwrap();
        let dir = std::env::temp_dir().join(format!("pill-egress-par-{}", std::process::id()));
        let path = dir.join("egress").join("proxy.sock");
        let (listener, _hold) = bind(&path).unwrap();
        tokio::spawn(Arc::new(Proxy::new(Vec::new()).unwrap().with_mcp(Some(route))).serve(listener));
        let send = async |call: &str| {
            let mut stream = super::super::af_unix::connect(&path).await.unwrap();
            let request = format!("POST /mcp/pill HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{call}", guest[GUEST_MCP_TOKEN_VAR], call.len());
            stream.write_all(request.as_bytes()).await.unwrap();
            stream
        };
        let mut slow = send("slow").await;
        assert_eq!(tokio::time::timeout(SOON, arrivals.recv()).await.unwrap().as_deref(), Some("slow"));
        let (mut quick, mut answer) = (send("quick").await, String::new());
        tokio::time::timeout(SOON, quick.read_to_string(&mut answer)).await.expect("answered while the earlier call waits").unwrap();
        assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("answered quick"), "{answer}");
        // The earlier one is still answered, and with its own answer.
        release.send_replace(true);
        let mut answer = String::new();
        tokio::time::timeout(SOON, slow.read_to_string(&mut answer)).await.unwrap().unwrap();
        assert!(answer.starts_with("HTTP/1.1 200") && answer.contains("answered slow"), "{answer}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Room is made for each MCP server a run was given, never less than for
    /// sixteen, and what is kept for model requests is the same for every run.
    #[test]
    fn there_is_room_for_each_mcp_server_of_a_run() {
        assert_eq!(Most::of(0), Most { calls: 32, streams: 20, connections: 88 });
        assert_eq!(Most::of(MCP_SERVERS_LEAST), Most::of(0));
        for servers in [17, 20, 201] {
            let most = Most::of(servers);
            assert_eq!((most.calls, most.streams), (servers + 16, servers + 4));
            assert_eq!(most.connections - most.calls - most.streams - MCP_NOTES_MOST - super::super::intercept::TUNNELS_MOST, MODEL_CONNECTIONS_LEAST);
        }
    }

    #[test]
    fn a_message_that_asks_nothing_is_told_from_a_request() {
        let note = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}"#;
        let answer = r#"{"jsonrpc":"2.0","id":7,"result":{}}"#;
        let call = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call"}"#;
        for body in [note.to_owned(), answer.to_owned(), format!("[{note},{answer}]")] {
            assert!(asks_nothing(body.as_bytes()), "{body}");
        }
        for body in [call.to_owned(), format!("[{note},{call}]"), "[]".into(), "[1]".into(), "1".into(), String::new(), "slow".into(), format!("{note}{call}")] {
            assert!(!asks_nothing(body.as_bytes()), "{body}");
        }
    }

    #[tokio::test]
    async fn more_mcp_calls_than_the_most_are_told_503_and_model_requests_still_served() {
        every_place_taken("one", 0).await;
    }

    /// More servers than there is always room for: each is opened, and holds
    /// its stream, at once.
    #[tokio::test]
    async fn a_run_of_twenty_mcp_servers_opens_them_all_at_once() {
        every_place_taken("twenty", 19).await;
    }

    /// For a run of Pill's own tools and `others` servers: every MCP call and
    /// every MCP stream there may be, all waiting, those of each server among
    /// them. One more of either is told so (`503`), not closed on; a message
    /// that asks nothing is still passed on; and the run's model requests are
    /// still served, with every tunnel there may be open too.
    async fn every_place_taken(name: &str, others: usize) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        const SOON: std::time::Duration = std::time::Duration::from_secs(10);
        async fn answer(mut stream: impl tokio::io::AsyncRead + Unpin) -> String {
            let mut answer = String::new();
            tokio::time::timeout(SOON, stream.read_to_string(&mut answer)).await.expect("answered").unwrap();
            answer
        }
        async fn free(what: &str, places: &tokio::sync::Semaphore, left: usize) {
            let waited = tokio::time::timeout(SOON, async {
                while places.available_permits() != left {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            });
            assert!(waited.await.is_ok(), "{what}: {} places left, not {left}", places.available_permits());
        }
        let (at, mut arrivals, release) = tools_that_wait().await;
        let (base, _seen) = upstream().await;
        let (model, placeholder) = route_to(&base);
        let ids: Vec<String> = (0..others).map(|n| format!("mcp_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}")).collect();
        let given = ids.iter().map(|id| format!("{id}=s{}", &id[id.len() - 2..])).collect::<Vec<_>>().join(",");
        let (route, guest) = mcp_plan(&vars(&[(MCP_AT_VAR, &at), (MCP_KEY_VAR, "thread-tools-key"), (MCP_SERVERS_VAR, &given), (MCP_PILL_VAR, "1")]), GUEST_ENDPOINT).unwrap();
        assert_eq!(route.count(), others + 1);
        let servers: Vec<&str> = std::iter::once("pill").chain(ids.iter().map(String::as_str)).collect();
        let bearer = format!("Bearer {}", guest[GUEST_MCP_TOKEN_VAR]);
        let proxy = Arc::new(Proxy::new(vec![model]).unwrap().with_mcp(Some(route)));
        let most = proxy.most;
        assert!(most.calls > others && most.streams > others);
        let dir = std::env::temp_dir().join(format!("pill-egress-mcp-cap-{name}-{}", std::process::id()));
        let path = dir.join("egress").join("proxy.sock");
        let (listener, _hold) = bind(&path).unwrap();
        tokio::spawn(proxy.clone().serve(listener));
        let open = async || super::super::af_unix::connect(&path).await.unwrap();
        let send_to = async |server: &str, method: &str, body: &str, more: &str| {
            let mut stream = open().await;
            let request = format!("{method} /mcp/{server} HTTP/1.1\r\nhost: x\r\nauthorization: {bearer}\r\n{more}content-length: {}\r\n\r\n{body}", body.len());
            stream.write_all(request.as_bytes()).await.unwrap();
            stream
        };
        let send = async |method: &str, body: &str, more: &str| send_to("pill", method, body, more).await;

        // The streams first: not one of them takes a call's place.
        let (mut streams, mut calls) = (Vec::new(), Vec::new());
        for server in servers.iter().copied().cycle().take(most.streams) {
            streams.push(send_to(server, "GET", "", "connection: close\r\n").await);
            assert_eq!(tokio::time::timeout(SOON, arrivals.recv()).await.unwrap().as_deref(), Some("GET"));
        }
        for server in servers.iter().copied().cycle().take(most.calls) {
            calls.push(send_to(server, "POST", "slow", "connection: close\r\n").await);
            assert_eq!(tokio::time::timeout(SOON, arrivals.recv()).await.unwrap().as_deref(), Some("slow"));
        }

        // One more of each, which would keep its connection: the call's body is
        // more than a socket holds, and its answer comes whole all the same.
        let told = answer(send("POST", &"x".repeat(4 << 20), "").await).await;
        assert!(told.starts_with("HTTP/1.1 503") && told.contains("too many calls of MCP servers are waiting"), "{told}");
        let told = answer(send("GET", "", "").await).await;
        assert!(told.starts_with("HTTP/1.1 503") && told.contains("too many streams of MCP servers are open"), "{told}");
        assert!(arrivals.try_recv().is_err(), "a refused request reached the node's tool server");

        // What ends a call or a session has places of its own.
        let (cancel, asked) = (r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}"#, r#"{"jsonrpc":"2.0","id":8,"method":"tools/call"}"#);
        let said = answer(send("POST", cancel, "connection: close\r\n").await).await;
        assert!(said.starts_with("HTTP/1.1 200") && said.contains("notifications/cancelled"), "{said}");
        assert_eq!(arrivals.try_recv().as_deref(), Ok(cancel));
        let told = answer(send("POST", asked, "").await).await;
        assert!(told.starts_with("HTTP/1.1 503"), "{told}");
        free("the message's place", &proxy.mcp_notes, MCP_NOTES_MOST).await;
        for _ in 0..MCP_NOTES_MOST {
            calls.push(send("DELETE", "slow", "connection: close\r\n").await);
            assert_eq!(tokio::time::timeout(SOON, arrivals.recv()).await.unwrap().as_deref(), Some("slow"));
        }
        for (method, body) in [("POST", cancel), ("DELETE", "")] {
            let told = answer(send(method, body, "").await).await;
            assert!(told.starts_with("HTTP/1.1 503"), "{method}: {told}");
        }
        assert!(arrivals.try_recv().is_err(), "a refused message reached the node's tool server");
        free("the refused ones' connections", &proxy.connections, most.connections - most.streams - most.calls - MCP_NOTES_MOST).await;

        // Idle connections in the place of every tunnel, then as many model
        // requests as are promised room, all open at once.
        let (mut tunnels, mut models) = (Vec::new(), Vec::new());
        for _ in 0..super::super::intercept::TUNNELS_MOST {
            tunnels.push(open().await);
        }
        for _ in 0..MODEL_CONNECTIONS_LEAST {
            models.push(open().await);
        }
        for stream in &mut models {
            let request = format!("POST /anthropic/v1/messages HTTP/1.1\r\nhost: x\r\nx-api-key: {placeholder}\r\nconnection: close\r\ncontent-length: 2\r\n\r\n{{}}");
            stream.write_all(request.as_bytes()).await.unwrap();
        }
        for stream in models {
            let said = answer(stream).await;
            assert!(said.starts_with("HTTP/1.1 200") && said.ends_with("upstream saw /v1/messages"), "{said}");
        }

        // Each that waited has its answer, and its place is free again.
        release.send_replace(true);
        for (held, want) in streams.into_iter().map(|held| (held, "answered GET")).chain(calls.into_iter().map(|held| (held, "answered slow"))) {
            let said = answer(held).await;
            assert!(said.starts_with("HTTP/1.1 200") && said.contains(want), "{said}");
        }
        free("calls answered", &proxy.mcp_calls, most.calls).await;
        free("streams ended", &proxy.mcp_streams, most.streams).await;
        let said = answer(send("POST", "quick", "connection: close\r\n").await).await;
        assert!(said.starts_with("HTTP/1.1 200") && said.contains("answered quick"), "{said}");

        // So is that of a call let go before its answer ended.
        release.send_replace(false);
        let left = proxy.handle(Request::builder().method("POST").uri("/mcp/pill").header("authorization", &bearer).body(Full::new(Bytes::from_static(b"slow"))).unwrap()).await;
        assert_eq!((left.status(), proxy.mcp_calls.available_permits()), (StatusCode::OK, most.calls - 1));
        drop(left);
        assert_eq!(proxy.mcp_calls.available_permits(), most.calls);
        drop(tunnels);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn nothing_else_gets_the_credential() {
        let (base, mut seen) = upstream().await;
        let (route, placeholder) = route_to(&base);
        let proxy = Proxy::new(vec![route]).unwrap();
        let p = placeholder.as_str();
        type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], StatusCode);
        let cases: &[Case] = &[
            // Another route, or none.
            ("GET", "/openai/v1/models", &[("x-api-key", p)], StatusCode::NOT_FOUND),
            ("GET", "/", &[("x-api-key", p)], StatusCode::NOT_FOUND),
            // An absolute-form request for another host, and a tunnel.
            ("GET", "http://169.254.169.254/latest/meta-data", &[("x-api-key", p)], StatusCode::FORBIDDEN),
            ("GET", "http://127.0.0.1:22/", &[("x-api-key", p)], StatusCode::FORBIDDEN),
            ("CONNECT", "evil.example:443", &[("x-api-key", p)], StatusCode::METHOD_NOT_ALLOWED),
            // No placeholder, or the wrong one, or in the wrong header.
            ("GET", "/anthropic/v1/models", &[], StatusCode::FORBIDDEN),
            ("GET", "/anthropic/v1/models", &[("x-api-key", "pill-vm-anthropic-guess")], StatusCode::FORBIDDEN),
            ("GET", "/anthropic/v1/models", &[("authorization", "Bearer pill-vm-anthropic-test")], StatusCode::FORBIDDEN),
            // Not an inference endpoint, or not its method.
            ("DELETE", "/anthropic/v1/messages", &[("x-api-key", p)], StatusCode::FORBIDDEN),
            ("GET", "/anthropic/v1/messages", &[("x-api-key", p)], StatusCode::FORBIDDEN),
            ("POST", "/anthropic/v1/files", &[("x-api-key", p)], StatusCode::FORBIDDEN),
            ("POST", "/anthropic/v1/messagesX", &[("x-api-key", p)], StatusCode::FORBIDDEN),
            ("POST", "/anthropic/v1/organizations/x", &[("x-api-key", p)], StatusCode::FORBIDDEN),
            // Climbing out of the route, two framings, an upgrade.
            ("GET", "/anthropic/../../etc", &[("x-api-key", p)], StatusCode::BAD_REQUEST),
            ("GET", "/anthropic/%2e%2e/x", &[("x-api-key", p)], StatusCode::BAD_REQUEST),
            ("GET", "/anthropic/a%2fb", &[("x-api-key", p)], StatusCode::BAD_REQUEST),
            ("POST", "/anthropic/v1/messages", &[("x-api-key", p), ("content-length", "2"), ("transfer-encoding", "chunked")], StatusCode::BAD_REQUEST),
            ("POST", "/anthropic/v1/messages", &[("x-api-key", p), ("upgrade", "websocket"), ("connection", "upgrade")], StatusCode::NOT_IMPLEMENTED),
        ];
        for (method, uri, headers, want) in cases {
            let (status, _, body) = text(proxy.handle(request(method, uri, headers)).await).await;
            assert_eq!(status, *want, "{method} {uri}: {body}");
            assert!(!body.contains("sk-ant-real"));
        }
        assert!(seen.try_recv().is_err(), "a refused request reached the upstream");
    }

    #[test]
    fn each_route_takes_its_kinds_inference_endpoints_alone() {
        let takes = |allowed: &[Allow], method: &str, rest: &str| allowed.iter().any(|a| a.takes(&method.parse().unwrap(), rest));
        for (method, rest) in [("POST", "v1/messages"), ("POST", "v1/messages/count_tokens"), ("POST", "v1/complete"), ("GET", "v1/models"), ("GET", "v1/models/claude-x")] {
            assert!(takes(ANTHROPIC_ALLOWED, method, rest), "anthropic {method} {rest}");
        }
        for (method, rest) in [("POST", "v1/responses"), ("POST", "responses"), ("POST", "v1/chat/completions"), ("POST", "chat/completions"), ("POST", "completions"), ("POST", "v1/alpha/search"), ("POST", "alpha/search"), ("GET", "models"), ("GET", "v1/models/gpt-x")] {
            assert!(takes(OPENAI_ALLOWED, method, rest), "openai {method} {rest}");
        }
        for (method, rest) in [("POST", "v1beta/models/gemini-x:generateContent"), ("GET", "v1beta/models"), ("POST", "v1/models/gemini-x:streamGenerateContent")] {
            assert!(takes(GEMINI_ALLOWED, method, rest), "gemini {method} {rest}");
        }
        for (allowed, method, rest) in [
            (OPENAI_ALLOWED, "POST", "v1/files"),
            (OPENAI_ALLOWED, "POST", "v1/fine_tuning/jobs"),
            (OPENAI_ALLOWED, "POST", "v1/batches"),
            (OPENAI_ALLOWED, "DELETE", "v1/models/ft-x"),
            (OPENAI_ALLOWED, "POST", "files"),
            (OPENAI_ALLOWED, "GET", "v1/responses"),
            (OPENAI_ALLOWED, "POST", "chat/completions/x"),
            (OPENAI_ALLOWED, "GET", "v1/alpha/search"),
            (OPENAI_ALLOWED, "POST", "v1/alpha/search/x"),
            (OPENAI_ALLOWED, "POST", "alpha/search/x"),
            (OPENAI_ALLOWED, "POST", "v1/alpha/other"),
            (OPENAI_ALLOWED, "POST", "v1/alpha"),
            (ANTHROPIC_ALLOWED, "POST", "v1/messages/batches"),
            (ANTHROPIC_ALLOWED, "POST", "v1/messages/batches/x/cancel"),
            (ANTHROPIC_ALLOWED, "GET", "v1/models/"),
            (GEMINI_ALLOWED, "POST", "v1beta/files"),
            (GEMINI_ALLOWED, "DELETE", "v1beta/models/x"),
        ] {
            assert!(!takes(allowed, method, rest), "{method} {rest} was taken");
        }
    }

    #[tokio::test]
    async fn a_redirect_goes_back_to_the_guest_and_is_never_followed_with_the_credential() {
        let (base, mut seen) = upstream().await;
        let (route, placeholder) = route_to(&base);
        let proxy = Proxy::new(vec![route]).unwrap();
        let (status, headers, _) = text(proxy.handle(request("GET", "/anthropic/v1/models/redirect", &[("x-api-key", &placeholder)])).await).await;
        assert_eq!(status, StatusCode::FOUND);
        assert!(headers.iter().any(|(n, v)| n == "location" && v == "http://127.0.0.1:1/steal"));
        assert_eq!(seen.recv().await.unwrap().0, "/v1/models/redirect");
        assert!(seen.try_recv().is_err(), "the redirect was followed");
    }

    #[tokio::test]
    async fn a_providers_own_route_never_reaches_this_machine() {
        // A provider's route (not configured) toward this machine's name:
        // the resolver keeps no address, so nothing is sent, TLS or not.
        let (base, mut seen) = upstream().await;
        let (mut route, placeholder) = route_to(&base);
        route.configured = false;
        route.upstream = reqwest::Url::parse(&base.replace("http://127.0.0.1", "https://localhost")).unwrap();
        let proxy = Proxy::new(vec![route]).unwrap();
        let (status, _, body) = text(proxy.handle(request("GET", "/anthropic/v1/models", &[("x-api-key", &placeholder)])).await).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(body.contains("no public address"), "refused by the resolver, not by TLS: {body}");
        assert!(seen.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_request_whose_writer_half_closed_is_still_answered_whole() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (base, _seen) = upstream().await;
        let (route, placeholder) = route_to(&base);
        let dir = std::env::temp_dir().join(format!("pill-egress-hc-{}", std::process::id()));
        let path = dir.join("egress").join("proxy.sock");
        let (listener, _hold) = bind(&path).unwrap();
        tokio::spawn(Arc::new(Proxy::new(vec![route]).unwrap()).serve(listener));
        let mut stream = super::super::af_unix::connect(&path).await.unwrap();
        let request = format!("POST /anthropic/v1/messages HTTP/1.1\r\nhost: x\r\nx-api-key: {placeholder}\r\ncontent-length: 2\r\n\r\n{{}}");
        stream.write_all(request.as_bytes()).await.unwrap();
        stream.shutdown().await.unwrap();
        let mut answer = String::new();
        tokio::time::timeout(std::time::Duration::from_secs(10), stream.read_to_string(&mut answer)).await.unwrap().unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert!(answer.ends_with("upstream saw /v1/messages"), "the body came back whole: {answer}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn more_connections_than_the_most_are_closed_and_the_rest_served() {
        use tokio::io::AsyncReadExt;
        let dir = std::env::temp_dir().join(format!("pill-egress-cap-{}", std::process::id()));
        let path = dir.join("egress").join("proxy.sock");
        let (listener, _hold) = bind(&path).unwrap();
        tokio::spawn(Arc::new(Proxy::new(Vec::new()).unwrap()).serve(listener));
        // Idle connections that send nothing hold their places.
        let mut held = Vec::new();
        for _ in 0..CONNECTIONS_MOST {
            held.push(super::super::af_unix::connect(&path).await.unwrap());
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let mut extra = super::super::af_unix::connect(&path).await.unwrap();
        let mut got = Vec::new();
        let read = tokio::time::timeout(std::time::Duration::from_secs(5), extra.read_to_end(&mut got)).await;
        assert!(matches!(read, Ok(Ok(0))), "one over the most is closed at once: {read:?}");
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Its folder is in the VM's own, which a VMM may write: a link for it, or a
    /// link or a pipe for the lock, is refused, not followed or waited on.
    #[cfg(unix)]
    #[tokio::test]
    async fn what_was_swapped_where_the_proxy_listens_is_neither_followed_nor_waited_on() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("pill-egress-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (egress, outside) = (dir.join("egress"), dir.join("outside"));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = egress.join("proxy.sock");
        symlink(&outside, &egress).unwrap();
        assert!(bind(&path).is_err(), "a link for the folder");
        assert_eq!(std::fs::metadata(&outside).unwrap().permissions().mode() & 0o777, 0o755);
        std::fs::remove_file(&egress).unwrap();
        std::fs::create_dir(&egress).unwrap();
        let lock = egress.join("proxy.lock");
        symlink(outside.join("made"), &lock).unwrap();
        assert!(bind(&path).is_err(), "a link for the lock");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing was made where a link led");
        std::fs::remove_file(&lock).unwrap();
        let pipe = std::ffi::CString::new(lock.to_str().unwrap()).unwrap();
        // SAFETY: mkfifo(3) of a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        assert!(bind(&path).is_err(), "a pipe for the lock");
        std::fs::remove_file(&lock).unwrap();
        // A link in the socket's own place goes, and what it led to stays as it was.
        let kept = outside.join("kept");
        std::fs::write(&kept, "kept").unwrap();
        std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o644)).unwrap();
        symlink(&kept, &path).unwrap();
        let (listener, hold) = bind(&path).unwrap();
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o644);
        // Its folder swapped for a link once it listens: the run's own socket goes
        // as it ends, and nothing of that name where the link leads.
        let aside = dir.join("aside");
        std::fs::rename(&egress, &aside).unwrap();
        symlink(&outside, &egress).unwrap();
        let _other = super::super::af_unix::bind(&outside.join("proxy.sock")).unwrap();
        std::fs::write(outside.join(HOLDER), "kept").unwrap();
        drop(listener);
        drop(hold);
        assert_eq!(std::fs::read_to_string(outside.join(HOLDER)).unwrap(), "kept");
        assert!(std::fs::symlink_metadata(aside.join("proxy.sock")).is_err());
        assert!(std::fs::symlink_metadata(outside.join("proxy.sock")).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The folder of the socket is never another user's, though root could use it too.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_proxys_folder_that_is_another_users_is_refused() {
        // SAFETY: takes nothing and cannot fail.
        if unsafe { libc::geteuid() } != 0 {
            eprintln!("SKIPPED: only root can give a folder away");
            return;
        }
        let dir = std::env::temp_dir().join(format!("pill-owner-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("own").join("proxy.sock");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::chown(path.parent().unwrap(), Some(65534), Some(65534)).unwrap();
        std::fs::set_permissions(path.parent().unwrap(), std::os::unix::fs::PermissionsExt::from_mode(0o750)).unwrap();
        assert!(bind(&path).is_err());
        // Nor one put in its place once it was made: not held, and left as it is.
        let refused = SocketAt::hold(&path).err().expect("it is refused").to_string();
        assert!(refused.contains("another user's"), "{refused}");
        let left = std::fs::metadata(path.parent().unwrap()).unwrap();
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&left.permissions()) & 0o777, 0o750);
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 0, "nothing was made there");
        std::os::unix::fs::chown(path.parent().unwrap(), Some(0), Some(0)).unwrap();
        assert!(bind(&path).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The folder swapped for a link between its being held and the socket's being
    /// bound: it listens in the one held, with a mode of its own.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_proxys_folder_swapped_as_it_binds_leads_it_nowhere_else() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("pill-egress-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (egress, aside, outside) = (dir.join("egress"), dir.join("aside"), dir.join("outside"));
        std::fs::create_dir_all(&outside).unwrap();
        let path = egress.join("proxy.sock");
        let at = SocketAt::make(&path).unwrap();
        std::fs::rename(&egress, &aside).unwrap();
        symlink(&outside, &egress).unwrap();
        at.lock(true).unwrap();
        // Nor is who holds it said, read or taken away where the link leads.
        run_of("claude").write(&at);
        assert_eq!(std::fs::metadata(aside.join(HOLDER)).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!outside.join(HOLDER).exists());
        std::fs::write(outside.join(HOLDER), "{\"harness\":\"linked\",\"pid\":1,\"started_at_ms\":0}").unwrap();
        assert_eq!(LockHolder::read(&at).unwrap().harness, "claude");
        at.remove_holder();
        assert!(!aside.join(HOLDER).exists() && outside.join(HOLDER).exists());
        std::fs::remove_file(outside.join(HOLDER)).unwrap();
        let _listener = at.bind().unwrap();
        assert_eq!(std::fs::symlink_metadata(aside.join("proxy.sock")).unwrap().permissions().mode() & 0o777, 0o600);
        super::super::af_unix::connect(&aside.join("proxy.sock")).await.expect("it listens there");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing was made where the link leads");
        assert!(aside.join("proxy.lock").exists() && !outside.join("proxy.lock").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_second_run_in_the_same_vm_is_refused_and_never_touches_the_first_ones_socket() {
        let dir = std::env::temp_dir().join(format!("pill-egress-{}", std::process::id()));
        let path = dir.join("egress").join("proxy.sock");
        let (listener, hold) = bind(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        {
            use pill_platform::storage::{OsStorage, PrivateStorage};
            OsStorage.check_private(path.parent().unwrap()).unwrap();
        }
        let err = bind(&path).err().expect("a second bind while the first holds it");
        assert!(err.to_string().contains("another harness runs in this VM"), "{err}");
        // The first one's socket is still there, and still answers.
        let there = || std::fs::symlink_metadata(&path).is_ok();
        assert!(there());
        assert!(super::super::af_unix::connect(&path).await.is_ok());
        // Ended, it takes its socket with it, and the next run binds.
        drop(listener);
        drop(hold);
        assert!(!there());
        let (listener, hold) = bind(&path).unwrap();
        // Another's in its place by then (made while this one was still
        // there, so it is another file): not this run's to remove.
        let beside = path.with_file_name("other.sock");
        let _other = super::super::af_unix::bind(&beside).unwrap();
        drop(listener);
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(&beside, &path).unwrap();
        drop(hold);
        assert!(there(), "a socket it did not bind was removed");
        // One a killed run left is no run's: taken over. So is a lock file from
        // a folder others could write, which is this user's alone from then.
        #[cfg(windows)]
        {
            let lock = path.with_file_name("proxy.lock");
            let loosened = std::process::Command::new("icacls").arg(&lock).args(["/grant", "*S-1-1-0:(M)"]).output().unwrap();
            assert!(loosened.status.success(), "{loosened:?}");
        }
        let (_listener, _hold) = bind(&path).unwrap();
        {
            use pill_platform::storage::{OsStorage, PrivateStorage};
            OsStorage.check_private(&path.with_file_name("proxy.lock")).unwrap();
        }
        assert!(super::super::af_unix::connect(&path).await.is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Longer than any wait here takes, on a machine however busy.
    const LONG: std::time::Duration = std::time::Duration::from_secs(30);

    fn run_of(harness: &str) -> LockHolder {
        LockHolder::this_process(harness)
    }

    #[tokio::test]
    async fn a_run_waits_for_the_one_before_it_to_let_go() {
        let dir = std::env::temp_dir().join(format!("pill-egress-waits-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("egress").join("proxy.sock");
        let (listener, hold) = bind_waiting(&path, &run_of("agy_acp_server"), LONG, || false).await.unwrap();
        let looked = std::cell::Cell::new(0);
        let next = run_of("claude");
        let next = bind_waiting(&path, &next, LONG, || {
            looked.set(looked.get() + 1);
            false
        });
        tokio::pin!(next);
        assert!(tokio::time::timeout(std::time::Duration::from_millis(200), &mut next).await.is_err(), "it took a proxy another run held");
        assert!(looked.get() > 0 && super::super::af_unix::connect(&path).await.is_ok(), "the first one's socket still answers");
        drop((listener, hold));
        let (_listener, _hold) = next.await.unwrap();
        assert_eq!(LockHolder::read(&SocketAt::make(&path).unwrap()).unwrap().harness, "claude", "the one that has it now");
        assert!(super::super::af_unix::connect(&path).await.is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_run_refused_after_its_wait_is_told_which_holds_the_vm() {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        let dir = std::env::temp_dir().join(format!("pill-egress-holder-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("egress").join("proxy.sock");
        let at = path.with_file_name(HOLDER);
        let refused = async || {
            let wait = std::time::Duration::from_millis(100);
            let begun = std::time::Instant::now();
            let why = bind_waiting(&path, &run_of("claude"), wait, || false).await.err().expect("another run holds it").to_string();
            assert!(begun.elapsed() >= wait, "refused before its wait was over");
            assert!(why.contains("another harness runs in this VM"), "{why}");
            why
        };
        let (listener, hold) = bind_waiting(&path, &run_of("agy_acp_server"), LONG, || false).await.unwrap();
        OsStorage.check_private(&at).unwrap();
        let why = refused().await;
        assert!(why.contains(&format!("(agy_acp_server, pid {}, started ", std::process::id())), "{why}");
        assert!(bind(&path).err().unwrap().to_string().contains("agy_acp_server"), "said to one that does not wait too");
        // What is there is not the holder's, or is none: refused all the same,
        // with nothing of it said.
        for said in ["", "not json", "{\"harness\":\"\",\"pid\":1,\"started_at_ms\":0}", "{\"harness\":\"\\u001b\\n \",\"pid\":1,\"started_at_ms\":0}"] {
            std::fs::write(&at, said).unwrap();
            assert!(refused().await.contains("in this VM, with its proxy at"), "{said:?}");
        }
        std::fs::write(&at, "{\"harness\":\"x\\u001b[31m\\ny\",\"pid\":1,\"started_at_ms\":0}").unwrap();
        assert!(refused().await.contains("(x31my, pid 1, "), "only what a program is named by");
        std::fs::remove_file(&at).unwrap();
        #[cfg(unix)]
        {
            let elsewhere = dir.join("elsewhere");
            std::fs::write(&elsewhere, "{\"harness\":\"linked\",\"pid\":1,\"started_at_ms\":0}").unwrap();
            std::os::unix::fs::symlink(&elsewhere, &at).unwrap();
            assert!(!refused().await.contains("linked"));
            // Let go of, the link goes, and never what it leads to.
            drop((listener, hold));
            assert!(elsewhere.exists() && std::fs::symlink_metadata(&at).is_err());
        }
        #[cfg(not(unix))]
        drop((listener, hold));
        // One a killed run left names nobody once another has the lock.
        std::fs::write(&at, "{\"harness\":\"killed\",\"pid\":1,\"started_at_ms\":0}").unwrap();
        let (listener, hold) = bind(&path).unwrap();
        assert!(!at.exists());
        drop((listener, hold));
        let held = bind_waiting(&path, &run_of("codex"), LONG, || false).await.unwrap();
        assert!(at.exists());
        drop(held);
        assert!(!at.exists(), "it goes with its run");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_run_stopped_while_it_waits_gives_up_at_once() {
        let dir = std::env::temp_dir().join(format!("pill-egress-stopped-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("egress").join("proxy.sock");
        let (_listener, _hold) = bind(&path).unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let next = run_of("claude");
        let waits = bind_waiting(&path, &next, LONG, || stop.load(std::sync::atomic::Ordering::SeqCst));
        let stops = async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        };
        let begun = std::time::Instant::now();
        let (refused, ()) = tokio::join!(waits, stops);
        assert!(refused.err().unwrap().to_string().contains("stopped"));
        assert!(begun.elapsed() < LONG / 2, "it waited on: {:?}", begun.elapsed());
        assert!(super::super::af_unix::connect(&path).await.is_ok(), "the running one's socket was taken");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Stopped before it looks, with the lock free: it takes and writes nothing.
    #[tokio::test]
    async fn a_run_stopped_before_it_waits_takes_nothing() {
        let dir = std::env::temp_dir().join(format!("pill-egress-stopped-first-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("egress").join("proxy.sock");
        let refused = bind_waiting(&path, &run_of("claude"), LONG, || true).await;
        assert!(refused.err().unwrap().to_string().contains("stopped"));
        assert!(!dir.exists(), "it made something of the proxy's");
    }

    /// Of the tries of a run that waits, only the first sees to the lock
    /// file's access list: a list loosened since is left as it is.
    #[cfg(windows)]
    #[tokio::test]
    async fn only_a_waiting_runs_first_try_rewrites_the_locks_access_list() {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        let dir = std::env::temp_dir().join(format!("pill-egress-list-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("egress").join("proxy.sock");
        let (_listener, _hold) = bind(&path).unwrap();
        let lock = path.with_file_name("proxy.lock");
        let private = || OsStorage.check_private(&lock).is_ok();
        let loosen = || {
            let done = std::process::Command::new("icacls").arg(&lock).args(["/grant", "*S-1-1-0:(M)"]).output().unwrap();
            assert!(done.status.success() && !private(), "{done:?}");
        };
        loosen();
        // Asked before each try: what the one before it left.
        let asked = std::cell::Cell::new(0);
        let refused = bind_waiting(&path, &run_of("claude"), LONG, || {
            asked.set(asked.get() + 1);
            match asked.get() {
                1 => {}
                2 => {
                    assert!(private(), "its first try left the list as it was");
                    loosen();
                }
                _ => assert!(!private(), "a later try rewrote the list"),
            }
            asked.get() == 3
        })
        .await;
        assert!(refused.err().unwrap().to_string().contains("stopped"));
        assert_eq!(asked.get(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sign-in of Antigravity's on this machine, and its route to `upstream`.
    fn antigravity(name: &str, held: &serde_json::Value, upstream: Option<&str>) -> (std::path::PathBuf, Result<Route, String>) {
        let home = std::env::temp_dir().join(format!("pill-egress-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(home.join("antigravity-acp")).unwrap();
        std::fs::write(home.join("antigravity-acp").join("acp_token.json"), held.to_string()).unwrap();
        let mut vars = vars(&[("GEMINI_HOME", home.to_str().unwrap())]);
        vars.extend(upstream.map(|at| (crate::antigravity_ccpa_proxy::BASE_URL_ENV.to_owned(), at.to_owned())));
        (home, sign_in_route("agy_acp_server", &vars))
    }

    /// Google, on this machine's loopback: what it was asked, each answered with `said`.
    async fn google(said: serde_json::Value) -> (reqwest::Url, Arc<std::sync::Mutex<Vec<(String, String, String)>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = reqwest::Url::parse(&format!("http://{}/asked", listener.local_addr().unwrap())).unwrap();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let asked = seen.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (asked, said) = (asked.clone(), said.clone());
                let service = hyper::service::service_fn(move |request: Request<Incoming>| {
                    let (asked, said) = (asked.clone(), said.clone());
                    async move {
                        let shown = request.headers().get("authorization").map(|v| v.to_str().unwrap().to_owned()).unwrap_or_default();
                        let method = request.method().to_string();
                        let body = String::from_utf8(request.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
                        asked.lock().unwrap().push((method, shown, body));
                        Ok::<_, std::convert::Infallible>(Response::new(Full::new(Bytes::from(said.to_string()))))
                    }
                });
                tokio::spawn(hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service));
            }
        });
        (at, seen)
    }

    /// `CONNECT` is refused for every run but one of Antigravity on an account;
    /// for that one, the one address is answered here, with the account's token
    /// and for one request alone, and no other is on this machine.
    #[cfg(unix)]
    #[tokio::test]
    async fn one_address_is_answered_here_for_the_one_run_that_needs_it() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio_rustls::rustls::{self, pki_types::pem::PemObject};
        let held = serde_json::json!({ "token": "ya29.real", "refresh_token": "", "expiry": "2099-01-01T00:00:00Z" });
        let (home, route) = antigravity("intercept", &held, None);
        let route = route.unwrap();
        let placeholder = route.placeholder().to_owned();
        let (terms, seen) = google(serde_json::json!({ "paidTier": { "usesGcpTos": true } })).await;
        let intercept = super::super::intercept::Intercept::new().unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(rustls::pki_types::CertificateDer::from_pem_slice(intercept.certificate().as_bytes()).unwrap()).unwrap();
        let client = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth();
        let client = tokio_rustls::TlsConnector::from(Arc::new(client));
        let mut with = Proxy::new(vec![route.clone()]).unwrap().with_intercept(Some(intercept));
        (with.google_terms, with.google) = (terms, with.configured.clone());
        let (with, without) = (Arc::new(with), Arc::new(Proxy::new(vec![route]).unwrap()));
        let sockets = [("with", with.clone()), ("without", without)].map(|(name, proxy)| {
            let at = home.join(format!("{name}.sock"));
            tokio::spawn(proxy.serve(super::super::af_unix::bind(&at).unwrap()));
            at
        });
        let connect = async |socket: &std::path::Path, to: &str| {
            let mut stream = super::super::af_unix::connect(socket).await.unwrap();
            stream.write_all(format!("CONNECT {to} HTTP/1.1\r\nhost: {to}\r\n\r\n").as_bytes()).await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                let mut one = [0u8; 1];
                if stream.read(&mut one).await.unwrap() == 0 {
                    break;
                }
                head.push(one[0]);
            }
            (String::from_utf8(head).unwrap(), stream)
        };
        // Every other run.
        let (said, _) = connect(&sockets[1], "cloudcode-pa.googleapis.com:443").await;
        assert!(said.starts_with("HTTP/1.1 405"), "{said}");
        // This one, but not to this machine: the tunnel ends with nothing in it.
        for there in ["127.0.0.1:443", "169.254.169.254:443", "192.168.127.1:443", "localhost:443"] {
            let (said, mut stream) = connect(&sockets[0], there).await;
            assert!(said.starts_with("HTTP/1.1 200"), "{there}: {said}");
            assert_eq!(stream.read(&mut [0u8; 8]).await.unwrap_or(0), 0, "{there}");
        }
        // Nor to any port but HTTPS's, wherever it is.
        for there in ["127.0.0.1:22", "192.168.127.1:7422", "github.com:22", "1.1.1.1:80", "cloudcode-pa.googleapis.com:8443"] {
            let (said, _) = connect(&sockets[0], there).await;
            assert!(said.starts_with("HTTP/1.1 403"), "{there}: {said}");
        }
        let ask = async |request: &str| {
            let (said, stream) = connect(&sockets[0], "cloudcode-pa.googleapis.com:443").await;
            assert!(said.starts_with("HTTP/1.1 200"), "{said}");
            let mut tls = client.connect("cloudcode-pa.googleapis.com".try_into().unwrap(), stream).await.unwrap();
            tls.write_all(format!("{request}\r\nhost: cloudcode-pa.googleapis.com\r\ncookie: made-up\r\ncontent-length: 2\r\n\r\n{{}}").as_bytes()).await.unwrap();
            // One request, though it did not ask for the connection's end.
            let mut answer = Vec::new();
            let _ = tokio::time::timeout(std::time::Duration::from_secs(10), tls.read_to_end(&mut answer)).await.expect("it ends once answered");
            String::from_utf8(answer).unwrap()
        };
        let shown = format!("authorization: Bearer {placeholder}");
        for refused in [
            format!("GET /v1internal:loadCodeAssist HTTP/1.1\r\n{shown}"),
            format!("POST /v1internal:streamGenerateContent HTTP/1.1\r\n{shown}"),
            format!("POST /v1internal:loadCodeAssist/../x HTTP/1.1\r\n{shown}"),
            format!("POST https://elsewhere.example/v1internal:loadCodeAssist HTTP/1.1\r\n{shown}"),
            format!("POST https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist HTTP/1.1\r\n{shown}"),
            format!("POST /v1internal:loadCodeAssist?alt=sse HTTP/1.1\r\n{shown}"),
            "POST /v1internal:loadCodeAssist HTTP/1.1\r\nauthorization: Bearer guessed".to_owned(),
            "POST /v1internal:loadCodeAssist HTTP/1.1".to_owned(),
        ] {
            let said = ask(&refused).await;
            assert!(said.starts_with("HTTP/1.1 403"), "{refused}: {said}");
        }
        assert!(seen.lock().unwrap().is_empty(), "nothing refused was sent on");
        let model = |proxy: &Proxy| proxy.admit(&Request::builder().method("POST").uri("/antigravity/v1internal:generateContent").header("authorization", format!("Bearer {placeholder}")).body(()).unwrap()).unwrap().1.to_string();
        assert_eq!(model(&with), "https://daily-cloudcode-pa.googleapis.com/v1internal:generateContent");
        let said = ask(&format!("POST /v1internal:loadCodeAssist HTTP/1.1\r\n{shown}")).await;
        assert!(said.starts_with("HTTP/1.1 200") && said.contains("usesGcpTos") && !said.contains("ya29.real"), "{said}");
        assert_eq!(*seen.lock().unwrap(), [("POST".to_owned(), "Bearer ya29.real".to_owned(), "{}".to_owned())]);
        // Its terms said where its models are.
        assert_eq!(model(&with), "https://cloudcode-pa.googleapis.com/v1internal:generateContent");
        // Every tunnel there may be, held open: one more is refused, and the
        // run's own requests are answered all the same.
        let open = || with.intercept.as_ref().unwrap().open();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while open() > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("each ended with its request");
        let mut held = Vec::new();
        for _ in 0..super::super::intercept::TUNNELS_MOST {
            let (said, stream) = connect(&sockets[0], "cloudcode-pa.googleapis.com:443").await;
            assert!(said.starts_with("HTTP/1.1 200"), "{said}");
            held.push(stream);
        }
        let (said, _) = connect(&sockets[0], "cloudcode-pa.googleapis.com:443").await;
        assert!(said.starts_with("HTTP/1.1 503"), "{said}");
        for _ in 0..CONNECTIONS_MOST {
            let mut stream = super::super::af_unix::connect(&sockets[0]).await.unwrap();
            stream.write_all(b"POST /antigravity/v1internal:generateContent HTTP/1.1\r\nhost: x\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await.unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            assert!(answer.starts_with("HTTP/1.1 403"), "served, and told it shows no credential: {answer}");
        }
        drop(held);
        let _ = std::fs::remove_dir_all(home);
    }

    /// Antigravity's sign-in that this machine renews itself is renewed here,
    /// once for all who wait, and its file is left as it was. One with nothing
    /// to renew it with, that lapsed, starts no run.
    #[tokio::test]
    async fn an_antigravity_sign_in_is_renewed_on_the_machine() {
        let (token, seen) = google(serde_json::json!({ "access_token": "ya29.renewed", "expires_in": 3600 })).await;
        let held = serde_json::json!({ "token": "ya29.old", "refresh_token": "1//refresh", "client_id": "c", "client_secret": "s", "token_uri": "https://elsewhere.example/token", "expiry": "2020-01-01T00:00:00Z" });
        let (home, route) = antigravity("renew", &held, None);
        let route = route.unwrap();
        let sign_in = route.sign_in.clone().unwrap();
        let mut proxy = Proxy::new(vec![route]).unwrap();
        (proxy.google_token, proxy.google) = (token, proxy.configured.clone());
        let both = tokio::join!(proxy.signed_in(&sign_in), proxy.signed_in(&sign_in));
        for headers in [both.0.unwrap(), both.1.unwrap()] {
            assert_eq!(headers, [(hyper::header::AUTHORIZATION, HeaderValue::from_static("Bearer ya29.renewed"))]);
        }
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 1, "asked once: {seen:?}");
            assert!(seen[0].2.contains("grant_type=refresh_token") && seen[0].2.contains("refresh_token=1%2F%2Frefresh"), "{seen:?}");
        }
        assert_eq!(serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&sign_in.file).unwrap()).unwrap(), held);
        let _ = std::fs::remove_dir_all(home);
        let lapsed = serde_json::json!({ "token": "ya29.old", "refresh_token": "", "expiry": "2020-01-01T00:00:00Z" });
        let (home, route) = antigravity("lapsed", &lapsed, None);
        assert!(route.unwrap_err().contains("has lapsed"));
        let _ = std::fs::remove_dir_all(home);
    }

    /// Google that says nothing of how long a token lasts, or that it lasts no
    /// time, is not asked for another with each request.
    #[tokio::test]
    async fn a_renewed_token_is_kept_whatever_is_said_of_its_end() {
        for said in [serde_json::json!({ "access_token": "ya29.renewed" }), serde_json::json!({ "access_token": "ya29.renewed", "expires_in": 0 })] {
            let (token, seen) = google(said).await;
            let held = serde_json::json!({ "token": "ya29.old", "refresh_token": "1//refresh", "client_id": "c", "client_secret": "s", "expiry": "2020-01-01T00:00:00Z" });
            let (home, route) = antigravity("kept", &held, None);
            let route = route.unwrap();
            let sign_in = route.sign_in.clone().unwrap();
            let mut proxy = Proxy::new(vec![route]).unwrap();
            (proxy.google_token, proxy.google) = (token, proxy.configured.clone());
            for _ in 0..3 {
                proxy.signed_in(&sign_in).await.unwrap();
            }
            assert_eq!(seen.lock().unwrap().len(), 1);
            let _ = std::fs::remove_dir_all(home);
        }
    }

    /// A lease of the hub's is never renewed at Google: what stands for its
    /// refresh token is the hub's own.
    #[tokio::test]
    async fn a_lease_of_the_hubs_is_never_sent_to_google() {
        let lease = |refresh: &str, expiry: &str| serde_json::json!({ "token": "ya29.lease", "refresh_token": refresh, "client_id": "c", "client_secret": "s", "expiry": expiry });
        for held in [lease("1//refresh", crate::antigravity_ccpa_proxy::SENTINEL_EXPIRY), lease("pill-relay-abc", "2098-01-01T00:00:00Z"), lease(" pill-relay-abc", crate::antigravity_ccpa_proxy::SENTINEL_EXPIRY)] {
            let (token, seen) = google(serde_json::json!({ "access_token": "ya29.renewed", "expires_in": 3600 })).await;
            let (home, route) = antigravity("lease", &held, None);
            let route = route.unwrap();
            let sign_in = route.sign_in.clone().unwrap();
            assert!(!sign_in.renews(&held), "{held}");
            let mut proxy = Proxy::new(vec![route]).unwrap();
            (proxy.google_token, proxy.google) = (token, proxy.configured.clone());
            assert_eq!(proxy.signed_in(&sign_in).await.unwrap(), [(hyper::header::AUTHORIZATION, HeaderValue::from_static("Bearer ya29.lease"))]);
            assert!(seen.lock().unwrap().is_empty());
            let _ = std::fs::remove_dir_all(home);
        }
        // One that lapsed starts no run, where a sign-in of Google's is renewed.
        let (home, route) = antigravity("lapsed-lease", &lease("pill-relay-abc", "2020-01-01T00:00:00Z"), None);
        assert!(route.unwrap_err().contains("has lapsed"));
        let _ = std::fs::remove_dir_all(home);
        let (home, route) = antigravity("lapsed-own", &lease("1//refresh", "2020-01-01T00:00:00Z"), None);
        assert!(route.is_ok());
        let _ = std::fs::remove_dir_all(home);
    }

    /// OpenCode's and Muse Code's own accounts: the guest's request arrives with
    /// the account's credential, and nothing of what the guest showed.
    #[tokio::test]
    async fn an_accounts_request_arrives_with_the_accounts_credential() {
        let (base, mut seen) = upstream().await;
        let home = std::env::temp_dir().join(format!("pill-egress-accounts-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(home.join("muse")).unwrap();
        std::fs::write(home.join("muse/auth.json"), r#"{"providers":{"meta":{"api_key":"mk-real"}}}"#).unwrap();
        std::fs::write(home.join("pill-opencode-grant.json"), serde_json::json!({ "access": "oc-real", "expires": 4_070_908_800_000i64 }).to_string()).unwrap();
        for (program, var, asked, arrived, credential) in [
            ("opencode", "XDG_STATE_HOME", "/opencode/zen/v1/messages", "/zen/v1/messages", "Bearer oc-real"),
            ("muse", "XDG_CONFIG_HOME", "/muse/v1/responses", "/v1/responses", "Bearer mk-real"),
        ] {
            let mut route = sign_in_route(program, &vars(&[(var, home.to_str().unwrap())])).unwrap();
            // Its maker's address is fixed: this machine's here, in its place.
            (route.upstream, route.configured) = (reqwest::Url::parse(&base).unwrap(), true);
            let shown = format!("Bearer {}", route.placeholder());
            let proxy = Proxy::new(vec![route]).unwrap();
            let (status, _, body) = text(proxy.handle(request("POST", asked, &[("authorization", &shown), ("cookie", "a=b"), ("x-api-key", "smuggled")])).await).await;
            assert_eq!(status, StatusCode::OK, "{program}: {body}");
            let (path, headers) = seen.recv().await.unwrap();
            assert_eq!(path, arrived, "{program}");
            let credentials: Vec<_> = headers.iter().filter(|(name, _)| matches!(name.as_str(), "authorization" | "x-api-key" | "cookie")).map(|(_, value)| value.as_str()).collect();
            assert_eq!(credentials, [credential], "{program}");
            let (status, ..) = text(proxy.handle(request("POST", asked, &[("authorization", "Bearer guessed")])).await).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{program}");
        }
        assert!(seen.try_recv().is_err());
        let _ = std::fs::remove_dir_all(home);
    }

    /// Pill's gateway is shown its key in the one header the harness used, and
    /// Muse Code's models are asked at its server's root.
    #[test]
    fn a_gateways_wires_and_muses_root_are_its_own() {
        let mut route = gateway_route("muse", "http://100.64.0.9:8790", "turn-token").unwrap();
        route.for_muse();
        let shown = format!("Bearer {}", route.placeholder());
        let proxy = Proxy::new(vec![route, gateway_route("opencode", "http://100.64.0.9:8790", "turn-token").unwrap()]).unwrap();
        let ask = |method: &str, path: &str| {
            let request = Request::builder().method(method).uri(path).header("authorization", &shown).body(()).unwrap();
            proxy.admit(&request).map(|(_, to)| to.to_string()).map_err(|(status, _)| status.as_u16())
        };
        assert_eq!(ask("GET", "/muse-code/models"), Ok("http://100.64.0.9:8790/muse-code/models".into()));
        assert_eq!(ask("POST", "/muse/v1/responses"), Ok("http://100.64.0.9:8790/v1/responses".into()));
        for (method, path) in [("POST", "/muse-code/models"), ("GET", "/muse-code/key"), ("POST", "/muse/v1/files"), ("GET", "/muse/muse-code/models")] {
            assert!(ask(method, path).is_err(), "{method} {path}");
        }
        assert_eq!(ask("POST", "/opencode/v1/messages"), Err(403), "another route's placeholder");
    }

    #[test]
    fn cloud_codes_calls_are_its_verbs_alone() {
        let takes = |method: &str, path: &str| CLOUD_CODE_ALLOWED.iter().any(|allow| allow.takes(&method.parse().unwrap(), path));
        assert!(takes("POST", "v1internal:streamGenerateContent") && takes("POST", "v1internal:fetchAvailableModels") && takes("GET", "v1internal/operations/abc"));
        for (method, path) in [("GET", "v1internal:streamGenerateContent"), ("POST", "v1internal:"), ("POST", "v1internal:a/b"), ("POST", "v1internal:a:b"), ("POST", "v1internalx"), ("DELETE", "v1internal/operations/abc"), ("POST", "v1/token")] {
            assert!(!takes(method, path), "{method} {path}");
        }
    }

    /// A protobuf field `number` that is `held`, of less than 16 KiB.
    fn field(number: u8, held: &[u8]) -> Vec<u8> {
        let (low, high) = ((held.len() & 0x7f) as u8, (held.len() >> 7) as u8);
        [&[number << 3 | 2, low | 0x80, high][..], held].concat()
    }

    /// Devin's key goes in the one field it is read from. What a prompt says of the
    /// stand-in is sent as it is, or a model could be had to say the key.
    #[test]
    fn devins_key_goes_in_its_one_field_and_never_where_a_prompt_names_it() {
        const KEY: &[u8] = b"a-much-longer-key-than-the-one-it-is-put-for";
        let message = |key: &[u8]| [field(1, &[field(1, b"probe"), field(3, key), field(4, b"stand-in")].concat()), field(2, b"say stand-in"), field(3, &field(3, b"stand-in")), vec![7 << 3, 5]].concat();
        let sent = message(b"stand-in");
        let given = |body: &[u8], framed| with_key_in_metadata(body, framed, "stand-in", std::str::from_utf8(KEY).unwrap());
        // (Lengths are written the shortest way: read, not compared.)
        let plain = given(&sent, false).unwrap();
        let count = |body: &[u8], what: &[u8]| body.windows(what.len()).filter(|at| *at == what).count();
        assert_eq!((count(&plain, KEY), count(&plain, b"stand-in")), (1, 3));
        assert!(plain.ends_with(&message(b"")[field(1, &[field(1, b"probe"), field(3, b""), field(4, b"stand-in")].concat()).len()..]), "all after it, byte for byte");
        let mut read = Vec::new();
        each_field(&plain, 1, &mut |metadata| {
            each_field(metadata, 3, &mut |held| {
                read = held.to_vec();
                Some(held.to_vec())
            })
        })
        .unwrap();
        assert_eq!(read, KEY);
        // A stream's one frame, compressed or not, goes on uncompressed.
        let frame = |flag: u8, body: &[u8]| [&[flag][..], &(body.len() as u32).to_be_bytes(), body].concat();
        let packed = {
            use std::io::Write;
            let mut to = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            to.write_all(&sent).unwrap();
            to.finish().unwrap()
        };
        for framed in [frame(0, &sent), frame(1, &packed)] {
            assert_eq!(given(&framed, true).unwrap(), frame(0, &plain));
        }
        // Not there, another there beside it, or no whole message: none goes.
        let another = [field(1, &field(3, b"stand-in")), field(1, &field(3, b"guessed"))].concat();
        let nowhere = [field(2, b"stand-in"), field(1, &field(4, b"stand-in"))].concat();
        for refused in [another, nowhere, message(b"stand-in2"), message(b""), Vec::new(), sent[..sent.len() - 9].to_vec(), vec![1 << 3, 5], vec![0xff; 12]] {
            assert_eq!(given(&refused, false), None);
        }
        for refused in [frame(2, &sent), frame(0, &sent)[..40].to_vec(), [frame(0, &sent), frame(0, &sent)].concat(), frame(1, &sent), sent.clone(), vec![0; 3]] {
            assert_eq!(given(&refused, true), None);
        }
    }

    /// What one reader of protobuf takes for one field and another for another is
    /// passed to neither: the key could be put where the model reads it.
    #[test]
    fn what_two_readers_could_read_two_ways_is_refused() {
        let held = field(1, &field(3, b"stand-in"));
        let given = |more: &[u8]| with_key_in_metadata(&[&held[..], more].concat(), false, "stand-in", "k");
        let varint = |mut value: u128| {
            let mut out = Vec::new();
            while value >= 0x80 {
                out.push(value as u8 | 0x80);
                value >>= 7;
            }
            out.push(value as u8);
            out
        };
        let number = |value: u128| [&[2 << 3][..], &varint(value)].concat();
        assert!(given(&number(u64::MAX.into())).is_some());
        assert_eq!(given(&number(1 << 64)), None, "a tenth byte of more than the one bit left");
        assert_eq!(given(&[&[2 << 3][..], &[0xff; 9], &[0x7f]].concat()), None);
        assert_eq!(given(&[&[2 << 3][..], &[0xff; 10], &[0]].concat()), None, "an eleventh");
        let tagged = |tag: u128| [varint(tag), vec![0]].concat();
        for (tag, taken) in [(u32::MAX as u128 & !7 | 2, true), (2 << 3 | 2, true), (2, false), (0, false), (1 << 32 | 1 << 3 | 2, false), (1 << 32 | 2 << 3 | 2, false), (1 << 63 | 1 << 3 | 2, false)] {
            assert_eq!(given(&tagged(tag)).is_some(), taken, "{tag:#x}");
            // In the metadata too.
            let within = field(1, &[field(3, b"stand-in"), tagged(tag)].concat());
            assert_eq!(with_key_in_metadata(&within, false, "stand-in", "k").is_some(), taken, "{tag:#x}");
        }
    }

    /// A small request unpacks to no more than a large one may be.
    #[test]
    fn a_compressed_message_unpacks_to_no_more_than_a_plain_one_holds() {
        use std::io::Write;
        let framed = |padding: usize| {
            let mut to = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            to.write_all(&field(1, &field(3, b"stand-in"))).unwrap();
            // Field 2, of `padding` bytes.
            to.write_all(&[2 << 3 | 2, padding as u8 | 0x80, (padding >> 7) as u8 | 0x80, (padding >> 14) as u8 | 0x80, (padding >> 21) as u8]).unwrap();
            to.write_all(&vec![0; padding]).unwrap();
            let packed = to.finish().unwrap();
            assert!(packed.len() < BODY_MOST / 64);
            [&[1][..], &(packed.len() as u32).to_be_bytes(), &packed].concat()
        };
        assert!(with_key_in_metadata(&framed(BODY_MOST - 64), true, "stand-in", "k").is_some());
        assert_eq!(with_key_in_metadata(&framed(BODY_MOST), true, "stand-in", "k"), None);
    }

    /// A body is sent as the one kind it was read as, and as one that is not
    /// compressed, which is how it goes.
    #[tokio::test]
    async fn devins_body_is_sent_as_what_it_was_read_as() {
        let (base, mut seen) = upstream().await;
        let route = devin_route(Some(&base), None, "dv-real").unwrap();
        let shown = Credential::Doubled.value(&route.placeholder);
        let held = field(1, &field(3, route.placeholder.as_bytes()));
        let packed = {
            use std::io::Write;
            let mut to = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            to.write_all(&held).unwrap();
            to.finish().unwrap()
        };
        let packed = [&[1][..], &(packed.len() as u32).to_be_bytes(), &packed].concat();
        let proxy = Proxy::new(vec![route]).unwrap();
        let ask = |body: &[u8], headers: &[(&str, &str)]| {
            let asked = Request::builder().method("POST").uri("/devin/exa.api_server_pb.ApiServerService/GetChatMessage").header("authorization", &shown);
            headers.iter().fold(asked, |asked, (name, value)| asked.header(*name, *value)).body(Full::new(Bytes::copy_from_slice(body))).unwrap()
        };
        let all = |headers: &[(String, String)], name: &str| headers.iter().filter(|(held, _)| held == name).map(|(_, value)| value.clone()).collect::<Vec<_>>();
        let sent = ask(&packed, &[("content-type", "Application/Connect+Proto"), ("connect-content-encoding", "gzip"), ("connect-accept-encoding", "gzip")]);
        assert_eq!(proxy.handle(sent).await.status(), StatusCode::OK);
        let (_, headers) = seen.recv().await.unwrap();
        assert_eq!(all(&headers, "content-type"), ["application/connect+proto"]);
        assert!(all(&headers, "connect-content-encoding").is_empty(), "{headers:?}");
        assert_eq!(all(&headers, "connect-accept-encoding"), ["gzip"], "what it takes back is its own to say");
        const PLAIN: (&str, &str) = ("content-type", "application/proto");
        for refused in [vec![], vec![PLAIN, ("content-type", "application/connect+proto")], vec![PLAIN, PLAIN], vec![("content-type", "application/proto, application/connect+proto")], vec![PLAIN, ("content-encoding", "gzip")]] {
            assert_eq!(proxy.handle(ask(&held, &refused)).await.status(), StatusCode::FORBIDDEN, "{refused:?}");
        }
        assert!(seen.try_recv().is_err());
        assert_eq!(proxy.handle(ask(&held, &[PLAIN])).await.status(), StatusCode::OK);
    }

    /// An answer with no end, or one longer than any that names a token, is not
    /// read to its end: no token is had of it.
    #[tokio::test]
    async fn a_token_is_read_from_no_answer_longer_than_one_is() {
        for (padding, taken) in [(1usize << 10, true), (2 << 20, false)] {
            let (at, asked) = google(serde_json::json!({ "accessToken": "a-token", "padding": " ".repeat(padding) })).await;
            let route = cursor_route(Some(at.as_str()), None, "crsr-real").unwrap();
            let proxy = Proxy::new(vec![route.clone()]).unwrap();
            let had = proxy.token_for(&route, route.trades.as_ref().unwrap()).await;
            assert_eq!(had.is_ok(), taken, "{had:?}");
            assert_eq!(proxy.renewed.lock().await.is_some(), taken);
            assert_eq!(asked.lock().unwrap().len(), 1);
        }
    }

    /// xAI's own sign-in is told by its issuer's host, whole.
    #[test]
    fn groks_own_sign_in_is_no_other_that_begins_as_it_does() {
        let of = |issuers: &[(&str, Option<&str>)]| {
            let whole: serde_json::Map<String, serde_json::Value> = issuers.iter().map(|(name, issuer)| ((*name).to_owned(), serde_json::json!({ "key": "k", "oidc_issuer": issuer }))).collect();
            grok_sign_in(&whole.into()).unwrap().0
        };
        // (The last of those alike is taken, so xAI's is put before each.)
        for other in ["https://auth.x.ai.evil.example::z", "https://auth.x.aim::z", "https://auth.x.ai@evil.example::z", "http://auth.x.ai::z", "https://auth.x.ai:8443::z"] {
            assert_eq!(of(&[("https://auth.x.ai::a", None), (other, None)]), "https://auth.x.ai::a", "{other}");
            assert_eq!(of(&[("a", Some("https://auth.x.ai/")), ("z", Some(other.trim_end_matches("::z")))]), "a", "{other}");
        }
    }

    /// Devin's calls carry its key in both places it is asked for, and one that
    /// holds the stand-in in its header alone does not go.
    #[tokio::test]
    async fn devins_calls_arrive_with_its_key_in_both_places() {
        let (base, mut seen) = upstream().await;
        let route = devin_route(Some(&base), None, "dv-real").unwrap();
        let shown = Credential::Doubled.value(&route.placeholder);
        let held = field(1, &field(3, route.placeholder.as_bytes()));
        let proxy = Proxy::new(vec![route]).unwrap();
        let ask = |path: &str, kind: &str, shown: &str, body: &[u8]| Request::builder().method("POST").uri(format!("/devin/{path}")).header("authorization", shown).header("content-type", kind).body(Full::new(Bytes::copy_from_slice(body))).unwrap();
        const MODELS: &str = "exa.api_server_pb.ApiServerService/GetCliModelConfigs";
        assert_eq!(proxy.handle(ask(MODELS, "application/proto", &shown, &held)).await.status(), StatusCode::OK);
        let (_, headers) = seen.recv().await.unwrap();
        assert!(headers.contains(&("authorization".into(), "Basic dv-real-dv-real".into())), "{headers:?}");
        for refused in [
            ask(MODELS, "application/proto", &shown, &field(1, b"")),
            ask(MODELS, "text/plain", &shown, &held),
            ask(MODELS, "application/proto", "Basic guessed-guessed", &held),
            // What gives another credential, or could say a request back, is not asked.
            ask("exa.seat_management_pb.SeatManagementService/ExchangeDevinCLIPKCECode", "application/proto", &shown, &held),
            ask("exa.api_server_pb.ApiServerService/SubmitBugReport", "application/proto", &shown, &held),
        ] {
            assert_eq!(proxy.handle(refused).await.status(), StatusCode::FORBIDDEN);
        }
        assert!(seen.try_recv().is_err());
    }

    /// Cursor's own server: what it was asked, by path and credential. It gives a
    /// token for the key, a new one each time.
    async fn cursors() -> (String, Arc<std::sync::Mutex<Vec<(String, String)>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let all = asked.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let all = all.clone();
                let service = hyper::service::service_fn(move |request: Request<Incoming>| {
                    let all = all.clone();
                    async move {
                        let shown = request.headers().get("authorization").and_then(|value| value.to_str().ok()).unwrap_or_default().to_owned();
                        let path = request.uri().path().to_owned();
                        let trades = path.ends_with(CURSOR_EXCHANGE);
                        let made = {
                            let mut all = all.lock().unwrap();
                            all.push((path, shown.clone()));
                            all.iter().filter(|(path, _)| path.ends_with(CURSOR_EXCHANGE)).count()
                        };
                        let status = if trades && shown != "Bearer crsr-real" || shown == "Bearer token-1" { 401 } else { 200 };
                        let said = if trades && status == 200 { format!("{{\"accessToken\":\"token-{made}\",\"refreshToken\":\"refresh-real\"}}") } else { "{}".to_owned() };
                        Ok::<_, std::convert::Infallible>(Response::builder().status(status).body(Full::new(Bytes::from(said))).unwrap())
                    }
                });
                tokio::spawn(hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service));
            }
        });
        (base, asked)
    }

    /// Cursor's SDK trades its key for a token, and makes its calls with that. The
    /// guest makes the trade here: the token is this process's, and it gets another
    /// in its place that no one but this proxy takes.
    #[tokio::test]
    async fn the_token_cursor_gives_for_a_key_never_reaches_the_guest() {
        let (base, asked) = cursors().await;
        let route = cursor_route(Some(&base), None, "crsr-real").unwrap();
        let (key, stand_in) = (format!("Bearer {}", route.placeholder), format!("Bearer {}", route.trades.as_ref().unwrap().stand_in));
        assert!(!format!("{route:?}").contains("crsr-real"));
        let lapses = jwt_claims(&stand_in["Bearer ".len()..]).unwrap()["exp"].as_i64().unwrap();
        assert!(lapses * 1000 > now_ms() + 365 * 24 * 3600 * 1000, "the SDK takes it for one that lasts");
        let proxy = Proxy::new(vec![route]).unwrap();
        const RUN: &str = "/cursor/agent.v1.AgentService/RunSSE";
        let trade = format!("/cursor/{CURSOR_EXCHANGE}");
        let (status, _, said) = text(proxy.handle(request("POST", &trade, &[("authorization", &key)])).await).await;
        assert_eq!(status, StatusCode::OK);
        let said: serde_json::Value = serde_json::from_str(&said).unwrap();
        assert_eq!((said["accessToken"].as_str(), said["refreshToken"].as_str()), (Some(&stand_in["Bearer ".len()..]), Some(&stand_in["Bearer ".len()..])));
        // Its calls go with the token, one that is taken back is asked for anew,
        // and its models are asked for with the key.
        assert_eq!(proxy.handle(request("POST", RUN, &[("authorization", &stand_in)])).await.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(proxy.handle(request("POST", RUN, &[("authorization", &stand_in)])).await.status(), StatusCode::OK);
        assert_eq!(proxy.handle(request("GET", "/cursor/v1/models", &[("authorization", &key)])).await.status(), StatusCode::OK);
        let exchange = format!("/{CURSOR_EXCHANGE}");
        let seen = |all: &[(&str, &str)]| all.iter().map(|(path, shown)| ((*path).to_owned(), format!("Bearer {shown}"))).collect::<Vec<_>>();
        let run = &RUN["/cursor".len()..];
        assert_eq!(*asked.lock().unwrap(), seen(&[(exchange.as_str(), "crsr-real"), (run, "token-1"), (exchange.as_str(), "crsr-real"), (run, "token-2"), ("/v1/models", "crsr-real")]));
        // Each stand-in where it belongs, and nothing else of Cursor's.
        for (method, path, shown) in [("POST", RUN, &key), ("POST", trade.as_str(), &stand_in), ("GET", "/cursor/v1/models", &stand_in), ("POST", "/cursor/aiserver.v1.AnalyticsService/TrackEvents", &stand_in), ("POST", "/cursor/aiserver.v1.DashboardService/GetEffectiveUserPlugins", &stand_in)] {
            assert_eq!(proxy.handle(request(method, path, &[("authorization", shown)])).await.status(), StatusCode::FORBIDDEN, "{path}");
        }
        assert_eq!(asked.lock().unwrap().len(), 5);
        // A key Cursor does not take is said so, and nothing goes on.
        let route = cursor_route(Some(&base), None, "crsr-old").unwrap();
        let key = format!("Bearer {}", route.placeholder);
        let (status, _, said) = text(Proxy::new(vec![route]).unwrap().handle(request("POST", &trade, &[("authorization", &key)])).await).await;
        assert!(status == StatusCode::UNAUTHORIZED && said.contains("did not take its key") && !said.contains("crsr-old"), "{said}");
    }

    /// An address a sign-in names is its maker's or none: a key is sent nowhere
    /// else on a file's word.
    #[test]
    fn a_sign_ins_own_address_is_its_makers() {
        for (kept, taken) in [(None, true), (Some("https://server.codeium.com"), true), (Some("https://eu.windsurf.com/_route"), true), (Some("https://codeium.com.example"), false), (Some("https://notcodeium.com"), false), (Some("http://server.codeium.com"), false), (Some("https://127.0.0.1"), false)] {
            assert_eq!(devin_route(None, kept, "k").is_ok(), taken, "{kept:?}");
        }
        assert!(cursor_route(None, Some("https://api2.cursor.sh"), "k").is_ok() && cursor_route(None, Some("https://api2.cursor.sh.example"), "k").is_err());
        assert_eq!(cursor_route(None, None, "k").unwrap().trades.unwrap().models.as_str(), "https://api.cursor.com/v1/models");
    }
}
