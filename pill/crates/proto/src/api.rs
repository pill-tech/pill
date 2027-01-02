//! API providers, and how each harness is signed in.
//!
//! An API provider is an account of kind `key` that carries [`ApiProvider`]:
//! a preset (Anthropic API, OpenAI API, OpenRouter, OpenCode Zen) or a custom
//! base URL (a router of the member's own, such as CLIProxyAPI),
//! the wire format it speaks and the model ids it serves. Its key is kept by
//! the hub, never in a row: the account names the secret it is kept under.
//!
//! Each harness has one auth ([`harness_auth`]): its own official account
//! (Claude Code, Codex, Antigravity), signed in once at the hub, or one API
//! provider. There is no pool of accounts and nothing routes between them;
//! a member who wants several accounts runs a router of their own and adds
//! it as a custom provider.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::Millis;
use crate::rows::{request_format, Account, AccountKind, AccountState, Routing};

/// The wire format an API provider speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApiWire {
    /// Anthropic's Messages API (`{base}/v1/messages`): Claude Code, and
    /// OpenCode on an Anthropic-format provider.
    #[default]
    Anthropic,
    /// OpenAI's Responses API (`{base}/v1/responses`), as OpenAI and the
    /// servers compatible with it speak it: Codex, and OpenCode.
    OpenaiCompatible,
    /// Google's Gemini API (`{base}/v1beta/models/<model>:streamGenerateContent`),
    /// as Google and the routers that serve it speak it: Antigravity.
    Gemini,
}

impl ApiWire {
    /// The gateway's name for the format.
    pub fn format(self) -> &'static str {
        match self {
            ApiWire::Anthropic => "messages",
            ApiWire::OpenaiCompatible => "responses",
            ApiWire::Gemini => "gemini",
        }
    }

    /// The wire a gateway format is, where it is one an API provider speaks.
    pub fn of_format(format: &str) -> Option<ApiWire> {
        match request_format(format).as_str() {
            "messages" => Some(ApiWire::Anthropic),
            "responses" => Some(ApiWire::OpenaiCompatible),
            "gemini" => Some(ApiWire::Gemini),
            _ => None,
        }
    }
}

/// Where an API provider comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApiPreset {
    /// Anthropic's own API, for Claude.
    Anthropic,
    /// OpenAI's own API, for Codex and GPT.
    Openai,
    /// OpenRouter: Claude, GPT or any model it routes, in either wire.
    Openrouter,
    /// OpenCode Zen: OpenCode's provider routing, in either wire.
    Opencode,
    /// Meta's own API (`api.meta.ai`), for Muse Code's models over OpenAI's
    /// Responses API.
    Meta,
    /// A base URL and wire of the member's own.
    #[default]
    Custom,
}

/// What a preset fixes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PresetInfo {
    pub preset: ApiPreset,
    /// The name shown where the member gives none.
    pub label: &'static str,
    /// The wires it speaks, each with its base URL: the first is its own.
    /// Empty for a custom provider: the member gives both.
    pub wires: Vec<(ApiWire, &'static str)>,
    /// The harnesses it serves where the member links none.
    pub harnesses: Vec<&'static str>,
    /// Model ids offered where the member adds none, by wire.
    pub models: Vec<(ApiWire, &'static str)>,
    /// Where the member makes a key.
    pub keys_at: Option<&'static str>,
}

/// Every preset, custom last.
pub const PRESETS: &[ApiPreset] = &[ApiPreset::Anthropic, ApiPreset::Openai, ApiPreset::Openrouter, ApiPreset::Opencode, ApiPreset::Meta, ApiPreset::Custom];

/// What a preset fixes: its base URL for each wire it speaks, its harnesses
/// and its suggested models. A preset's key only ever goes to its own base
/// URL: the URL is never the member's to change but for a custom provider.
pub fn preset(preset: ApiPreset) -> PresetInfo {
    use ApiWire::*;
    match preset {
        ApiPreset::Anthropic => PresetInfo {
            preset,
            label: "Anthropic API",
            wires: vec![(Anthropic, "https://api.anthropic.com")],
            harnesses: vec!["claude-code", "opencode", "pi"],
            models: vec![(Anthropic, "claude-opus-5-6"), (Anthropic, "claude-sonnet-5-6"), (Anthropic, "claude-haiku-5-5")],
            keys_at: Some("https://console.anthropic.com/settings/keys"),
        },
        ApiPreset::Openai => PresetInfo {
            preset,
            label: "OpenAI API",
            wires: vec![(OpenaiCompatible, "https://api.openai.com")],
            harnesses: vec!["codex", "opencode", "codex-security", "pi"],
            models: vec![(OpenaiCompatible, "gpt-6-sol"), (OpenaiCompatible, "gpt-6-luna")],
            keys_at: Some("https://platform.openai.com/api-keys"),
        },
        ApiPreset::Openrouter => PresetInfo {
            preset,
            label: "OpenRouter",
            wires: vec![(Anthropic, "https://openrouter.ai/api"), (OpenaiCompatible, "https://openrouter.ai/api")],
            harnesses: vec!["claude-code", "codex", "opencode", "pi"],
            models: vec![(Anthropic, "anthropic/claude-opus-5.6"), (Anthropic, "anthropic/claude-sonnet-5.6"), (OpenaiCompatible, "openai/gpt-6-sol")],
            keys_at: Some("https://openrouter.ai/settings/keys"),
        },
        ApiPreset::Opencode => PresetInfo {
            preset,
            label: "OpenCode Zen",
            wires: vec![(Anthropic, "https://opencode.ai/zen"), (OpenaiCompatible, "https://opencode.ai/zen")],
            harnesses: vec!["opencode", "claude-code", "codex", "pi"],
            models: vec![(Anthropic, "claude-sonnet-5-6"), (OpenaiCompatible, "gpt-6-sol")],
            keys_at: Some("https://opencode.ai/auth"),
        },
        // Linked to OpenCode and Pi alone where the member links none: a Meta
        // key added for either never moves a Muse Code signed in on its own
        // account onto metered API. The member links Muse Code by name.
        ApiPreset::Meta => PresetInfo {
            preset,
            label: "Meta API",
            wires: vec![(OpenaiCompatible, "https://api.meta.ai")],
            harnesses: vec!["opencode", "pi"],
            models: vec![
                (OpenaiCompatible, "muse-wonder-1.0"),
                (OpenaiCompatible, "muse-wonder-full-1.0"),
                (OpenaiCompatible, "muse-ember-1.1"),
                (OpenaiCompatible, "muse-spark-1.3"),
            ],
            keys_at: Some("https://dev.meta.ai"),
        },
        ApiPreset::Custom => PresetInfo { preset, label: "Custom provider", wires: Vec::new(), harnesses: Vec::new(), models: Vec::new(), keys_at: None },
    }
}

impl PresetInfo {
    /// Its base URL for `wire`, where it speaks it.
    pub fn base_for(&self, wire: ApiWire) -> Option<&'static str> {
        self.wires.iter().find(|(w, _)| *w == wire).map(|(_, base)| *base)
    }

    /// The wire it speaks where none is named: its first.
    pub fn first_wire(&self) -> Option<ApiWire> {
        self.wires.first().map(|(w, _)| *w)
    }
}

/// The most model ids one provider serves.
pub const API_MODELS_MOST: usize = 200;
/// The most harnesses one provider is linked to.
pub const API_HARNESSES_MOST: usize = 16;
/// The longest a provider's label is.
pub const API_LABEL_MOST: usize = 80;

/// What makes a `key` account an API provider. No secret: the key is the
/// hub's, kept under the account's `credential`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiProvider {
    pub preset: ApiPreset,
    /// The name it is shown by.
    pub label: String,
    pub wire: ApiWire,
    /// The harnesses it serves, by id (`claude-code`, `codex`, `opencode`).
    /// Empty: any harness that speaks its wire.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub harnesses: Vec<String>,
    /// How its key fared the last time the hub tried it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tested: Option<ApiTested>,
}

/// How a provider's key fared when the hub tried it at its base URL.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiTested {
    pub at: Millis,
    pub ok: bool,
    /// Why not, in words; never the key, never the provider's whole answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    /// Model ids it serves that its list did not have, where it lists them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

/// Whether a host is this machine's own.
fn loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    host == "localhost" || host == "::1" || host.starts_with("127.") && host.split('.').count() == 4 && host.split('.').all(|p| p.parse::<u8>().is_ok())
}

/// The host (an IPv6 address without its brackets) and port a URL's
/// authority names, with no user name or password in it, or why it is none.
/// The one reading of them for every address saved: nothing but a port
/// follows a bracketed host's `]`, a port is 1 to 65535, and a host is a
/// name or an address. A client that reads what is refused here more loosely
/// dials elsewhere than it says (`[::1]junk` as `::1`, `host:99999` at the
/// scheme's own port). An IPv6 address may name its zone (`fe80::1%2`), and
/// a name may end in a dot.
fn host_and_port(authority: &str) -> Result<(&str, Option<u16>), &'static str> {
    if authority.is_empty() {
        return Err("it names no host");
    }
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let (host, after) = inner.split_once(']').ok_or("its host is not closed")?;
        let (ip, zone) = host.split_once('%').map_or((host, None), |(ip, zone)| (ip, Some(zone)));
        let zone_reads = zone.is_none_or(|zone| !zone.is_empty() && zone.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~' | '%')));
        if ip.parse::<std::net::Ipv6Addr>().is_err() || !zone_reads {
            return Err("its host is not an IPv6 address");
        }
        match after {
            "" => (host, None),
            _ => (host, Some(after.strip_prefix(':').ok_or("its port is not a port")?)),
        }
    } else {
        let (host, port) = authority.split_once(':').map_or((authority, None), |(host, port)| (host, Some(port)));
        if host.is_empty() {
            return Err("it names no host");
        }
        if !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')) {
            return Err("its host is not a host name");
        }
        // Every part of a host name has something in it (`a..b`, `.tail`).
        if host.strip_suffix('.').unwrap_or(host).split('.').any(|label| label.chars().all(|c| c == '-')) {
            return Err("its host has an empty part");
        }
        (host, port)
    };
    let port = match port {
        // Digits alone: `parse` takes a `+` too.
        Some(port) => Some(port.parse::<u16>().ok().filter(|p| *p != 0 && port.chars().all(|c| c.is_ascii_digit())).ok_or("its port is not a port")?),
        None => None,
    };
    Ok((host, port))
}

/// Whether an account's address (`account.add`, `account.update`) can be
/// read as a base URL, or why not: `http://` or `https://`, no whitespace,
/// and a host and port that read as [`check_base_url`]'s do. Looser than it
/// in what an account may be reached at (plain `http://` to any host, a user
/// name), which these commands have always taken. What is refused is never
/// said back, as it may carry a password.
pub fn check_account_address(address: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("an account's address is a base URL, such as https://models.example/v1{why}"));
    let address = address.trim();
    let Some(rest) = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://")) else { return bad("") };
    if address.contains(char::is_whitespace) {
        return bad("");
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    match host_and_port(authority) {
        Ok(_) => Ok(()),
        Err(why) => bad(&format!(": {why}")),
    }
}

/// A custom provider's base URL, checked and made plain (no trailing `/`).
/// `https://` to any host; plain `http://` only to this machine
/// (`127.0.0.1`, `localhost`, `[::1]`) or a tailnet `.tail` name, whose
/// traffic the tailnet carries encrypted. Never a user name or password in
/// it, a query or a fragment, whitespace, another scheme, or a host or port
/// that is not one ([`host_and_port`]).
pub fn check_base_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    let bad = |why: &str| Err(format!("`{}` is not a provider's base URL: {why}", url.chars().take(120).collect::<String>()));
    if url.is_empty() {
        return Err("give the provider's base URL, such as https://models.example".into());
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return bad("it holds a space");
    }
    let (scheme, rest) = match url.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => return bad("it begins with https://"),
    };
    if rest.contains('?') || rest.contains('#') {
        return bad("a base URL has no query or fragment");
    }
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return bad("a base URL carries no user name or password");
    }
    let host = match host_and_port(authority) {
        Ok((host, _)) => host,
        Err(why) => return bad(why),
    };
    let lower = host.to_ascii_lowercase();
    match scheme.as_str() {
        "https" => {}
        "http" if loopback(&lower) || lower.ends_with(".tail") => {}
        "http" => return bad("plain http:// is only for this machine (127.0.0.1, localhost) or a .tail name: use https://"),
        _ => return bad("it begins with https://"),
    }
    Ok(format!("{scheme}://{}", rest.trim_end_matches('/')))
}

// ------------------------------------------------------------- pill-router

/// A host plain `http://` may go to: this machine (loopback, `localhost`,
/// `*.localhost`), a private network (10/8, 172.16/12, 192.168/16, IPv6
/// fc00::/7), or the tailnet: Tailscale gives its machines addresses in
/// 100.64.0.0/10 (carrier-grade NAT space, never routed on the internet)
/// and names under `*.ts.net` (and `*.tail` here). Brackets around an IPv6
/// address are taken off first.
pub fn near_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".ts.net") || host.ends_with(".tail") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            let [a, b, ..] = ip.octets();
            ip.is_loopback() || ip.is_private() || (a == 100 && (64..128).contains(&b))
        }
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}

/// pill-router's address, checked and made plain (trimmed, no `/` at its
/// end). The one check for every way the hub is told of pill-router: the
/// workspace's connection (`pill_router.connect` / `.update`) and the
/// environment (`PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL`), so the two never
/// drift. `https://` to any host; plain `http://` only to this machine, a
/// private network or the tailnet ([`near_host`]): the tokens it leases
/// must never cross the internet in the clear. Never a user name or
/// password, a query or a fragment, whitespace, an empty host or an empty
/// part of one, a port that is not one, another scheme, or more than
/// [`PILL_ROUTER_URL_MOST`] characters. An address carrying a user name or
/// password is never said back, not even in part: what is refused is
/// written to logs.
pub fn check_pill_router_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    // An `@` anywhere before a query or fragment may be a user name or
    // password: never said back. Read over the whole address, not just its
    // host part, so a malformed one with the `@` after a `/`
    // (`https:/user:pw@h`, `https:///user:pw@h`) is never echoed either.
    let before_query = url.split(['?', '#']).next().unwrap_or_default();
    let userinfo = before_query.contains('@');
    // Said back, where it is, only up to any query or fragment: a key put in
    // one (`?key=sk-…`) is never echoed or logged.
    let cut = if before_query.len() < url.len() { "…" } else { "" };
    let shown: String = if userinfo { "the address given".to_owned() } else { format!("`{}{cut}`", before_query.chars().filter(|c| !c.is_control()).take(120).collect::<String>()) };
    let bad = |why: &str| Err(format!("{shown} is not an address pill-router can be reached at: {why}"));
    if url.is_empty() {
        return Err("give pill-router's address, such as https://router.example or http://127.0.0.1:8317".into());
    }
    if userinfo {
        return bad("it carries no user name or password");
    }
    if url.len() > PILL_ROUTER_URL_MOST {
        return bad(&format!("it is longer than {PILL_ROUTER_URL_MOST} characters"));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return bad("it holds a space or a control character");
    }
    let Some((scheme, rest)) = url.split_once("://") else { return bad("it begins with https:// or http://") };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return bad("it begins with https:// or http://");
    }
    if rest.contains('?') || rest.contains('#') {
        return bad("it carries no query or fragment");
    }
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return bad("it carries no user name or password");
    }
    let host = match host_and_port(authority) {
        Ok((host, _)) => host,
        Err(why) => return bad(why),
    };
    // Stricter than a provider's: an IPv6 address names no zone, and a name
    // does not end in a dot.
    if host.contains('%') {
        return bad("its host is not an IPv6 address");
    }
    if host.ends_with('.') {
        return bad("its host has an empty part");
    }
    if scheme == "http" && !near_host(host) {
        return bad("plain http:// is only for this machine, a private network or the tailnet (100.64.0.0/10, *.ts.net, *.tail): use https://");
    }
    Ok(format!("{scheme}://{}", rest.trim_end_matches('/')))
}

/// The longest address pill-router is given.
pub const PILL_ROUTER_URL_MOST: usize = 2048;

/// The most models pill-router's list keeps.
pub const PILL_ROUTER_MODELS_MOST: usize = 500;
/// The most aliases, wires or harnesses one routed model names.
pub const PILL_ROUTER_LIST_MOST: usize = 32;

/// A wire pill-router serves a model in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PillRouterWire {
    /// Anthropic's Messages API.
    Anthropic,
    /// OpenAI's Responses API.
    OpenaiResponses,
    /// OpenAI's chat completions.
    OpenaiChat,
    /// Antigravity's account, leased as a grant (`/v1/grants/antigravity`).
    AntigravityGrant,
}

/// How pill-router answered the last time the hub looked. Never its key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterStatus {
    pub ok: bool,
    pub checked_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Whether its model endpoints refuse a caller with no key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_plane_protected: Option<bool>,
    /// Whether it leases Antigravity's account.
    #[serde(default)]
    pub antigravity_broker: bool,
    /// Whether it says what it can do (`/v1/capabilities`).
    #[serde(default)]
    pub capabilities_endpoint: bool,
    /// The version of the usage reports of a lease its grant broker takes
    /// (`outcome: "usage"` on `/v1/grants/antigravity/feedback`), as
    /// `/v1/capabilities` says: 0 for none (an older router refuses them,
    /// and none is sent), 1 or more for the contract it speaks.
    #[serde(default)]
    pub grant_feedback_usage: u32,
    /// Why not, in words; never the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    /// Its Sound MCP server, where `/v1/capabilities` names one this hub
    /// speaks ([`PillRouterSound::checked`]); none for a router without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<PillRouterSound>,
}

impl PillRouterStatus {
    /// Its Sound MCP server, for a turn to be given it: pill-router
    /// answered the last look, and an account can take a render now.
    pub fn sound_now(&self) -> Option<&PillRouterSound> {
        self.sound_held().filter(|sound| self.ok && sound.available)
    }

    /// Its Sound MCP server, for a turn that has it already: as last named,
    /// whether or not an account can take a new render now or the last look
    /// failed. What was rendered can still be asked for.
    pub fn sound_held(&self) -> Option<&PillRouterSound> {
        self.sound.as_ref().filter(|sound| sound.is_valid())
    }
}

/// The one version of pill-router's Sound contract this hub speaks.
pub const PILL_ROUTER_SOUND_VERSION: u32 = 1;
/// The longest path a Sound MCP server is named at.
pub const PILL_ROUTER_SOUND_PATH_MOST: usize = 200;

/// pill-router's Sound MCP server (OpenAI's sound generation), as
/// `/v1/capabilities` names it (`sound`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterSound {
    /// The version of its contract.
    pub version: u32,
    /// Where it is, as a path at pill-router's own address
    /// ([`sound_path_ok`]).
    pub mcp: String,
    /// Whether an account can take a new render now; what was rendered can
    /// be asked for either way.
    pub available: bool,
}

impl PillRouterSound {
    /// Whether it is of the version this hub speaks, at a path it calls.
    pub fn is_valid(&self) -> bool {
        self.version == PILL_ROUTER_SOUND_VERSION && sound_path_ok(&self.mcp)
    }

    /// It, where [`Self::is_valid`]; else none (fail closed).
    pub fn checked(self) -> Option<PillRouterSound> {
        self.is_valid().then_some(self)
    }
}

/// Whether a path pill-router names is one the hub may ask at its address:
/// from the root, of plain segments (letters, digits, `.`, `_`, `-`, `~`)
/// alone. So never another scheme or host, `.` or `..`, an empty segment,
/// a query, a fragment, an escape, a space or a control character.
pub fn sound_path_ok(path: &str) -> bool {
    path.len() <= PILL_ROUTER_SOUND_PATH_MOST
        && path.strip_prefix('/').is_some_and(|rest| {
            rest.split('/').all(|segment| !matches!(segment, "" | "." | "..") && segment.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'~')))
        })
}

/// A model pill-router routes, as the hub last synced it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterModel {
    /// Its canonical id at pill-router.
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wires: Vec<PillRouterWire>,
    /// The harnesses it runs in, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub harnesses: Vec<String>,
    /// Whether pill-router can serve it now.
    #[serde(default = "yes")]
    pub available: bool,
    /// Whether it takes tools over HTTP.
    #[serde(default)]
    pub http_tools_supported: bool,
    /// The member's choice: off, it is not offered. New models are on.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// The efforts it is offered at, in [`crate::catalog::EFFORT_ORDER`],
    /// each once ([`known_efforts`]): Antigravity's grant broker lists a
    /// model once per effort (`gemini-4-neon-high`, `gemini-4-neon-low`),
    /// kept here as its base name at those. Empty: none said, and the
    /// model's row keeps its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    /// The speeds (service tiers) it is offered at, canonical and in
    /// [`crate::catalog::SPEED_ORDER`] ([`known_speeds`]): `["standard"]`
    /// where pill-router knows it runs at `standard` alone. Empty: not
    /// known (an older pill-router, or a route with no known target).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<String>,
    /// The speed its upstream runs at when none is named, as pill-router
    /// reports it: for the catalog alone. Never applied to a pick: a turn
    /// that names no speed runs at `standard`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_speed: Option<String>,
    /// What it takes as input beside text, as `/v1/capabilities` says
    /// (`input`, made plain by [`PillRouterInput::normalized`]). None: a
    /// pill-router from before it said so, judged as before (images by the
    /// model's family, nothing else).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<PillRouterInput>,
    /// The kinds of tier pill-router has set up to serve it (`subscription`,
    /// `api`), in its route's tier order, each once, as `/v1/capabilities`
    /// says ([`known_tier_kinds`]): `["subscription", "api"]` is a
    /// subscription first with an API key behind it. Set up, not usable this
    /// minute: a tier rate-limited, out of quota or cooling down still
    /// counts, and `available` says whether it serves now (a mixed route
    /// whose subscription is refused says `["api"]`, unavailable). The one
    /// word on where it is served from ([`PillRouterModel::api_backed`],
    /// [`PillRouterModel::subscription_backed`]). Empty: none set up, or
    /// unknown (an older pill-router that said neither `tier_kinds` nor
    /// its input's tiers).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tier_kinds: Vec<String>,
}

/// The kinds of tier a pill-router model may be served on.
pub const PILL_ROUTER_TIER_KINDS: &[&str] = &["subscription", "api"];

/// The known tier kinds among `given` ([`PILL_ROUTER_TIER_KINDS`]), in the
/// order given, each once, in lowercase; any other word is passed over.
pub fn known_tier_kinds<'a>(given: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for kind in given.into_iter().map(|k| k.trim().to_ascii_lowercase()) {
        if PILL_ROUTER_TIER_KINDS.contains(&kind.as_str()) && !out.contains(&kind) {
            out.push(kind);
        }
    }
    out
}


/// The canonical input modalities, in their order.
pub const INPUT_MODALITIES: &[&str] = &["text", "image", "pdf", "audio", "video"];
/// The most MIME types kept for one modality.
pub const PILL_ROUTER_MIME_MOST: usize = 32;
/// The longest MIME type, tier label or tier source kept.
pub const PILL_ROUTER_LABEL_MOST: usize = 100;

/// What a model pill-router routes takes as input (`/v1/capabilities`
/// `input`), shared with pill-router (`routing/multimodal-input`).
/// Deny by default: a modality not in [`PillRouterInput::modalities`] is
/// never sent natively on it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterInput {
    /// What it takes, the union of its tiers' (`text`, `image`, `pdf`,
    /// `audio`, `video`), each once in [`INPUT_MODALITIES`]' order.
    /// `document` is read as `pdf`; any other word is passed over.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modalities: Vec<String>,
    #[serde(default, skip_serializing_if = "PillRouterInputLimits::is_empty")]
    pub limits: PillRouterInputLimits,
    /// The MIME types it takes, by modality, where pill-router names them:
    /// a modality it names none for takes the family's default list.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mime: BTreeMap<String, Vec<String>>,
    /// Each tier's own, for people (badges, Settings): never routed by.
    /// `advertised` (a harness's hint) is never kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<PillRouterInputTier>,
}

/// How much pill-router takes inline in one request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterInputLimits {
    /// The most raw bytes of media in one request (its body limit × 3/4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_max_bytes: Option<u64>,
    /// The most media parts in one request, where it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_parts: Option<u32>,
}

impl PillRouterInputLimits {
    pub fn is_empty(&self) -> bool {
        *self == PillRouterInputLimits::default()
    }
}

/// One tier of a routed model, as pill-router summarises it. `provider` is
/// an opaque label (`api:gemini`, `claude_code`), never an account or
/// provider id: nothing is keyed or joined on it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterInputTier {
    /// `subscription` or `api` (any other kept as said).
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialect: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modalities: Vec<String>,
    /// `config`, `probe` or `static`, or a later one: opaque.
    #[serde(default)]
    pub source: String,
}

/// Canonical modalities among `given`, each once, in [`INPUT_MODALITIES`]'
/// order ([`crate::catalog::canonical_modality`]).
pub fn canonical_modalities<'a>(given: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let said: Vec<&'static str> = given.into_iter().filter_map(crate::catalog::canonical_modality).collect();
    INPUT_MODALITIES.iter().filter(|m| said.contains(m)).map(|m| (*m).to_owned()).collect()
}

/// A label kept trimmed, without control characters, at most
/// [`PILL_ROUTER_LABEL_MOST`] characters. Control characters go first,
/// so one that hid whitespace (`"\u{7} x"`) leaves none at either end.
fn label(text: &str) -> String {
    let plain: String = text.chars().filter(|c| !c.is_control()).collect();
    let cut: String = plain.trim().chars().take(PILL_ROUTER_LABEL_MOST).collect();
    cut.trim_end().to_owned()
}

impl PillRouterInput {
    /// Made plain: canonical modalities; limits of 0 dropped; MIME lists
    /// only for canonical media modalities, lowercased, each once, at most
    /// [`PILL_ROUTER_MIME_MOST`]; at most [`PILL_ROUTER_LIST_MOST`] tiers,
    /// their labels trimmed. What pill-router said is never widened.
    pub fn normalized(&self) -> PillRouterInput {
        let mut mime: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (modality, list) in &self.mime {
            let Some(modality) = crate::catalog::canonical_modality(modality).filter(|m| *m != "text") else { continue };
            let entry = mime.entry(modality.to_owned()).or_default();
            for m in list.iter().map(|m| label(m).to_ascii_lowercase()).filter(|m| m.contains('/') && !m.chars().any(char::is_whitespace)) {
                if !entry.contains(&m) && entry.len() < PILL_ROUTER_MIME_MOST {
                    entry.push(m);
                }
            }
        }
        mime.retain(|_, list| !list.is_empty());
        PillRouterInput {
            modalities: canonical_modalities(self.modalities.iter().map(String::as_str)),
            limits: PillRouterInputLimits { inline_max_bytes: self.limits.inline_max_bytes.filter(|n| *n > 0), max_parts: self.limits.max_parts.filter(|n| *n > 0) },
            mime,
            tiers: self
                .tiers
                .iter()
                .take(PILL_ROUTER_LIST_MOST)
                .map(|t| PillRouterInputTier {
                    kind: label(&t.kind),
                    provider: label(&t.provider),
                    dialect: t.dialect.as_deref().map(label).filter(|d| !d.is_empty()),
                    modalities: canonical_modalities(t.modalities.iter().map(String::as_str)),
                    source: label(&t.source),
                })
                .collect(),
        }
    }

    /// Whether it takes `modality` (a canonical name).
    pub fn takes(&self, modality: &str) -> bool {
        self.modalities.iter().any(|m| m == modality)
    }

    /// The MIME types it names for `modality`, if any.
    pub fn mimes(&self, modality: &str) -> Option<&[String]> {
        self.mime.get(modality).map(Vec::as_slice).filter(|l| !l.is_empty())
    }
}

/// The effort levels Claude's `capabilities.effort` may name.
const CLAUDE_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// `capabilities.<key>.supported` of a Claude `/v1/models` entry
/// (`image_input`, `pdf_input`, `thinking`, `effort`). None: not said. Read
/// alike for a Claude sign-in (the hub's discovery) and an Anthropic API key
/// (the gateway's trial).
pub fn claude_capability(entry: &serde_json::Value, key: &str) -> Option<bool> {
    entry.get("capabilities")?.get(key)?.get("supported")?.as_bool()
}

/// The levels of a Claude entry's `capabilities.effort` (`{"supported":
/// true, "low": {"supported": true}, ..}`) it takes: each known level whose
/// own leaf says so, in order ([`known_efforts`]). `Some` and empty: it says
/// it takes none (`"supported": false`), whatever its leaves say. None: not
/// said (no `effort`, no `supported`, or no known level named), so its
/// family's stand ([`crate::catalog::family_efforts`]).
pub fn claude_efforts(entry: &serde_json::Value) -> Option<Vec<String>> {
    let effort = entry.get("capabilities")?.get("effort")?;
    if !effort.get("supported")?.as_bool()? {
        return Some(Vec::new());
    }
    let said = CLAUDE_EFFORTS
        .into_iter()
        .filter(|level| effort.get(*level).and_then(|l| l.get("supported")).and_then(serde_json::Value::as_bool) == Some(true));
    Some(known_efforts(said)).filter(|levels| !levels.is_empty())
}

/// The known efforts among `given`, in [`crate::catalog::EFFORT_ORDER`]'s
/// order and spelling, each once; any other word is passed over.
pub fn known_efforts<'a>(given: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut ranks: Vec<usize> = given.into_iter().filter_map(crate::catalog::effort_rank).collect();
    ranks.sort_unstable();
    ranks.dedup();
    ranks.into_iter().map(|rank| crate::catalog::EFFORT_ORDER[rank].to_owned()).collect()
}

/// The known speeds among `given`, canonical ([`crate::catalog::normalize_speed`])
/// and in [`crate::catalog::SPEED_ORDER`]'s order, each once; any other
/// word is passed over. Empty: none known (not `["standard"]`, a model
/// known to run at `standard` alone).
pub fn known_speeds<'a>(given: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut ranks: Vec<usize> = given.into_iter().filter_map(crate::catalog::speed_rank).collect();
    ranks.sort_unstable();
    ranks.dedup();
    ranks.into_iter().map(|rank| crate::catalog::SPEED_ORDER[rank].to_owned()).collect()
}

/// The speed a turn asks of a model offering `offered`, for a pick of
/// `want`: None (`standard`, the model's own) for none, for `standard`, for
/// a word of no known speed, and on a model whose speeds are not known
/// (`offered` empty: an older pill-router, or a provider that said
/// nothing), so nothing faster is ever asked where it may not be served.
/// Else the fastest offered at or below `want` and above `standard`
/// (`ultrafast` on `standard` and `fast` asks `fast`; on `standard` alone,
/// none), or `flex` itself where `flex` is asked and offered. Never a
/// speed faster than the one picked.
pub fn clamp_speed(want: Option<&str>, offered: &[String]) -> Option<String> {
    use crate::catalog::{speed_rank, SPEED_ORDER, STANDARD_SPEED};
    let want = speed_rank(want?)?;
    let standard = speed_rank(STANDARD_SPEED)?;
    if want == standard {
        return None;
    }
    let ranks: Vec<usize> = offered.iter().filter_map(|s| speed_rank(s)).collect();
    let rank = if want < standard {
        ranks.contains(&want).then_some(want)
    } else {
        ranks.into_iter().filter(|rank| *rank > standard && *rank <= want).max()
    }?;
    Some(SPEED_ORDER[rank].to_owned())
}

/// Whether `harness` can send a turn at `speed` (canonical): `standard` in
/// any; Codex and Codex Security every other too (their service tier),
/// Claude Code `fast` alone (its fast mode). No other harness takes one. A
/// pick is checked by it as it is written, and a turn's speed is sent by it
/// (`runner::speed_option`).
pub fn harness_takes_speed(harness: &str, speed: &str) -> bool {
    speed == crate::catalog::STANDARD_SPEED
        || match harness_id(harness).as_str() {
            "codex" | CODEX_SECURITY => true,
            "claude-code" => speed == "fast",
            _ => false,
        }
}

/// The workspace's connection to pill-router: where it is, whether it is
/// on, whether the hub holds a key for it, how it answered and what it
/// routes. The key is the hub's (`pill-router:key` in its own store),
/// never in the record: only whether there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouter {
    /// Its address, checked ([`check_pill_router_url`]).
    pub url: String,
    /// Off: nothing runs on it, and nothing falls back in its stead.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Whether the hub holds a key for it.
    #[serde(default)]
    pub has_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<PillRouterStatus>,
    /// Its models, by canonical id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<String, PillRouterModel>,
}

fn yes() -> bool {
    true
}

/// Why a pill-router command is refused while none is connected.
pub const PILL_ROUTER_NOT_CONNECTED: &str = "pill-router is not connected: connect it in Settings → Harnesses first";

/// Why a turn on pill-router is refused now: it is not connected, or it
/// is switched off. None where it is connected and on.
pub fn pill_router_refusal(pill_router: Option<&PillRouter>) -> Option<String> {
    match pill_router {
        None => Some("pill-router is not connected: connect it in Settings → Harnesses, or choose another way to sign in".into()),
        Some(pr) if !pr.enabled => Some("pill-router is switched off: turn it on in Settings → Harnesses".into()),
        Some(_) => None,
    }
}

/// The provider the gateway's views of pill-router name ([`PILL_ROUTER_GATEWAY_ACCOUNTS`]).
pub const PILL_ROUTER_PROVIDER: &str = "pill-router";
/// The name the hub keeps pill-router's key under, in its own store.
pub const PILL_ROUTER_SECRET_NAME: &str = "pill-router:key";
/// The gateway's view of pill-router in Anthropic's Messages API.
pub const PILL_ROUTER_GATEWAY_ANTHROPIC: &str = "pill-router:anthropic";
/// The gateway's view of pill-router in OpenAI's Responses API (which
/// serves chat completions too).
pub const PILL_ROUTER_GATEWAY_OPENAI_RESPONSES: &str = "pill-router:openai-responses";
/// The gateway's view of pill-router in OpenAI's chat completions, for the
/// models it serves there and not in the Responses API.
pub const PILL_ROUTER_GATEWAY_OPENAI_CHAT: &str = "pill-router:openai-chat";
/// The gateway's view of pill-router's Antigravity grant broker: a sign-in
/// (Antigravity runs on an account leased from it, never through the
/// gateway), there so the models the broker leases are up while Antigravity
/// is on pill-router. Never sent a request, so it is none of
/// [`PILL_ROUTER_GATEWAY_ACCOUNTS`].
pub const PILL_ROUTER_GATEWAY_ANTIGRAVITY: &str = "pill-router:antigravity";
/// Every view of pill-router the gateway sends requests through (one per
/// HTTP wire): no account row of the record's, made by the hub from the
/// workspace's pill-router alone. Antigravity's view
/// ([`PILL_ROUTER_GATEWAY_ANTIGRAVITY`]) is given to the gateway besides,
/// but takes no request.
pub const PILL_ROUTER_GATEWAY_ACCOUNTS: &[&str] = &[PILL_ROUTER_GATEWAY_ANTHROPIC, PILL_ROUTER_GATEWAY_OPENAI_RESPONSES, PILL_ROUTER_GATEWAY_OPENAI_CHAT];

/// Whether an account's name is one of pill-router's views, or would pass
/// for one (`pill-router:`, any case): never a name an account row takes.
pub fn pill_router_view_name(name: &str) -> bool {
    let prefix = "pill-router:";
    name.trim().get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

impl PillRouterWire {
    /// Whether a harness reaches it over HTTP through the gateway: every
    /// wire but Antigravity's leased account.
    pub fn http(self) -> bool {
        !matches!(self, PillRouterWire::AntigravityGrant)
    }
}

impl PillRouterModel {
    /// Whether pill-router serves it on an API key (an `api` tier).
    pub fn api_backed(&self) -> bool {
        self.tier_kinds.iter().any(|k| k == "api")
    }

    /// Whether pill-router serves it on a subscription's account (a
    /// `subscription` tier).
    pub fn subscription_backed(&self) -> bool {
        self.tier_kinds.iter().any(|k| k == "subscription")
    }

    /// Whether every tier pill-router says it serves it on (`input`'s
    /// `tiers`) is an API key speaking chat completions (`openai_chat`):
    /// its other wires are pill-router's translations then. False where it
    /// says no tier (an older pill-router), or any is a subscription, which
    /// names no dialect.
    pub fn chat_only_upstream(&self) -> bool {
        self.input.as_ref().is_some_and(|input| {
            !input.tiers.is_empty()
                && input.tiers.iter().all(|tier| tier.kind.trim().eq_ignore_ascii_case("api") && tier.dialect.as_deref().is_some_and(|d| d.trim().eq_ignore_ascii_case("openai_chat")))
        })
    }

    /// The request format a harness that speaks any of them sends it
    /// through the gateway: chat completions where it is served there and
    /// its upstreams speak nothing else
    /// ([`PillRouterModel::chat_only_upstream`]), so nothing is translated
    /// on the way; else Anthropic's Messages API where it is served there,
    /// else OpenAI's Responses API, else chat completions. None where it is
    /// served over no HTTP wire (Antigravity's leased account alone).
    pub fn format(&self) -> Option<&'static str> {
        let has = |wire: PillRouterWire| self.wires.contains(&wire);
        if has(PillRouterWire::OpenaiChat) && self.chat_only_upstream() {
            Some("chat")
        } else if has(PillRouterWire::Anthropic) {
            Some("messages")
        } else if has(PillRouterWire::OpenaiResponses) {
            Some("responses")
        } else if has(PillRouterWire::OpenaiChat) {
            Some("chat")
        } else {
            None
        }
    }

    /// The format `harness` sends its requests for it in, through the
    /// gateway: Claude Code's Messages API, Codex's and Muse Code's
    /// Responses API, and for the rest the model's own ([`PillRouterModel::format`]). None where it
    /// sends none it is served in ([`PillRouterModel::speaks_with`]).
    pub fn format_for(&self, harness: &str) -> Option<&'static str> {
        if !self.speaks_with(harness) {
            return None;
        }
        match harness_id(harness).as_str() {
            "claude-code" => Some("messages"),
            "codex" | CODEX_SECURITY | "muse" => Some("responses"),
            _ => self.format(),
        }
    }

    /// Whether `harness` can send its requests for it in a wire pill-router
    /// serves it in, through the gateway: Claude Code sends Anthropic's
    /// Messages API alone, Codex and Muse Code OpenAI's Responses API alone;
    /// OpenCode, Pi and the rest that reach the gateway send whichever the
    /// model is served in (each format its own provider). Antigravity (a
    /// leased account) and a harness that never reaches the gateway
    /// ([`pill_router_unreachable`]) send none. Codex Security sends the
    /// Responses API alone, and never to a model pill-router serves on
    /// Antigravity's leased account or one of Antigravity's or Gemini's
    /// ([`pill_router_model_blocked_for_codex_security`]).
    pub fn speaks_with(&self, harness: &str) -> bool {
        let id = harness_id(harness);
        if id == "antigravity" || pill_router_unreachable(&id).is_some() {
            return false;
        }
        let has = |wire: PillRouterWire| self.wires.contains(&wire);
        match id.as_str() {
            "claude-code" => has(PillRouterWire::Anthropic),
            CODEX_SECURITY => has(PillRouterWire::OpenaiResponses) && !pill_router_model_blocked_for_codex_security(self),
            "codex" | "muse" => has(PillRouterWire::OpenaiResponses),
            _ => self.wires.iter().any(|w| w.http()),
        }
    }
}

/// Harnesses whose settings never point them at the gateway (no `{address}`
/// or `{token}`), so pill-router can serve them nothing. None shipped now:
/// Muse Code reaches it over OpenAI's Responses API
/// (`endpoint_transport.base_url` with `META_API_KEY={token}`).
pub const PILL_ROUTER_UNREACHABLE: &[&str] = &[];

/// Whether `harness` (as written anywhere) never reaches the gateway
/// ([`PILL_ROUTER_UNREACHABLE`]): neither pill-router nor any API provider
/// can serve it, and it runs on its own sign-in alone.
pub fn gateway_unreachable(harness: &str) -> bool {
    PILL_ROUTER_UNREACHABLE.contains(&harness_id(harness).as_str())
}

/// Harnesses whose models a node lists from the harness on its own machine
/// and sends the hub ([`crate::wire::NodeFrame::HarnessModels`]): Muse Code
/// (`model/list`), Codex (its models cache) and Claude Code (its
/// `initialize` answer), each signed in on the node. What they list is the
/// harness's own models ([`harness_native_models`]). Antigravity lists its
/// models only by opening a session, so it does not. Apart from
/// [`PILL_ROUTER_UNREACHABLE`], so a harness that comes to reach the
/// gateway keeps listing its models.
pub const NODE_MODEL_DISCOVERY_HARNESSES: &[&str] = &["muse", "codex", "claude-code"];

/// Whether `harness` (as written anywhere) lists its models from a node's
/// machine ([`NODE_MODEL_DISCOVERY_HARNESSES`]).
pub fn discovers_models_on_nodes(harness: &str) -> bool {
    NODE_MODEL_DISCOVERY_HARNESSES.contains(&harness_id(harness).as_str())
}

/// Why `harness` can never run on pill-router, where it cannot: its
/// settings never point it at the gateway ([`PILL_ROUTER_UNREACHABLE`]).
pub fn pill_router_unreachable(harness: &str) -> Option<String> {
    let id = harness_id(harness);
    PILL_ROUTER_UNREACHABLE
        .contains(&id.as_str())
        .then(|| format!("`{id}` runs on its own sign-in and never reaches the gateway, so pill-router cannot serve it: keep it on its own account"))
}

/// The harnesses put on pill-router that reach it through the gateway, by
/// id, sorted: every one chosen for it but Antigravity (a leased account)
/// and one that never reaches the gateway. pill-router's views, and the
/// formats its models are served in, are only for these.
pub fn pill_router_gateway_harnesses(routing: &Routing) -> Vec<String> {
    // A multi-source harness with its sources chosen goes by them alone
    // (pill-router among several); any other by its one auth.
    let single = routing
        .harnesses
        .iter()
        .filter(|(harness, auth)| auth.mode == AuthMode::PillRouter && chosen_sources(harness, routing).is_none())
        .map(|(harness, _)| harness_id(harness));
    let several = routing.harness_sources.iter().filter(|(harness, sources)| sources.pill_router && is_multi_source_harness(harness)).map(|(harness, _)| harness_id(harness));
    let mut out: Vec<String> = single.chain(several).filter(|id| id != "antigravity" && pill_router_unreachable(id).is_none()).collect();
    out.sort();
    out.dedup();
    out
}

/// Whether `harness` may run `model`, one pill-router routes: Antigravity
/// those its grant broker leases (`AntigravityGrant`) and no other, since it
/// reaches pill-router over no HTTP wire; otherwise, where pill-router names
/// harnesses for it, only those; else any but another maker's harness
/// ([`runs_model_id`]). Whether it is available now is no part of it: a
/// model out of quota for a while is still the role's, and is never swapped
/// for another.
pub fn pill_router_model_runs_in(harness: &str, model: &PillRouterModel) -> bool {
    let id = harness_id(harness);
    // Antigravity runs on pill-router through the grant broker alone: a
    // model it leases is Antigravity's whatever maker's it is and whatever
    // else it is listed for; one it does not lease never is, even where
    // pill-router names Antigravity for it.
    if id == "antigravity" {
        return model.wires.contains(&PillRouterWire::AntigravityGrant);
    }
    // Codex Security never runs a model Antigravity's broker leases, or one
    // of Antigravity's, Gemini's or another maker's than OpenAI's, whatever
    // harnesses pill-router names for it (the owner's anti-ban rule).
    if id == CODEX_SECURITY && pill_router_model_blocked_for_codex_security(model) {
        return false;
    }
    if !model.harnesses.is_empty() {
        return model.harnesses.iter().any(|h| harness_id(h) == id);
    }
    runs_model_id(&id, &model.id)
}

/// The model pill-router routes as `model`, by its canonical id: the one
/// name the workspace's model rows, the gateway's views, the models a turn
/// is told and their formats all go by. An alias names no model here.
pub fn pill_router_model<'a>(pill_router: &'a PillRouter, model: &str) -> Option<&'a PillRouterModel> {
    pill_router.models.get(model.trim())
}

/// Whether the workspace's pill-router serves `model` to `harness` now: it
/// is connected and on, routes the model (by its canonical id) and the
/// member left it on, the harness may run it
/// ([`pill_router_model_runs_in`]), and it can send its requests for it
/// ([`PillRouterModel::speaks_with`]; Antigravity runs it on a leased
/// account). Never judged by whether the model is available this minute.
pub fn pill_router_serves(pill_router: Option<&PillRouter>, model: &str, harness: &str) -> bool {
    let Some(pr) = pill_router.filter(|pr| pr.enabled) else { return false };
    pill_router_model(pr, model).is_some_and(|m| m.enabled && pill_router_model_runs_in(harness, m) && (harness_id(harness) == "antigravity" || m.speaks_with(harness)))
}

/// The makers' harnesses that may run another maker's model where the
/// source they are on gives it them ([`source_grants`]).
pub const SOURCE_GRANTED_HARNESSES: &[&str] = &["antigravity", "muse"];

/// Whether `harness` is Antigravity or Muse Code put on pill-router and
/// pill-router serves it `model` ([`pill_router_serves_for`]): one its grant
/// broker leases Antigravity ([`PillRouterWire::AntigravityGrant`]), or one
/// it names Muse Code for, over the Responses API. Such a model runs there
/// whatever maker's it is, so the maker's-family gate ([`runs_family`]) is
/// lifted for it alone. Every other harness, and either of these on its own
/// account or a pill-router that does not serve it the model (one that has
/// synced nothing yet among them), stays held to its family.
///
/// A harness's own choice of the model on pill-router
/// ([`Routing::harness_models`]) is honoured: one it turned off is granted
/// it no more.
pub fn pill_router_grants(harness: &str, model: &str, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    SOURCE_GRANTED_HARNESSES.contains(&harness_id(harness).as_str()) && harness_auth(harness, routing, accounts) == EffectiveAuth::PillRouter && pill_router_serves_for(pill_router, model, harness, routing)
}

/// Whether `harness` is Muse Code put on an API provider that is there: it
/// runs whatever maker's models the provider serves it, so the
/// maker's-family gate ([`runs_family`]) is lifted. Which those are is the
/// provider's to say, asked besides.
pub fn api_provider_grants(harness: &str, routing: &Routing, accounts: &[Account]) -> bool {
    harness_id(harness) == "muse" && matches!(harness_auth(harness, routing, accounts), EffectiveAuth::Api { provider: Some(_) })
}

/// Whether the source `harness` is on lifts the maker's-family gate
/// ([`runs_family`]) for `model`: pill-router ([`pill_router_grants`]) or an
/// API provider ([`api_provider_grants`]).
pub fn source_grants(harness: &str, model: &str, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    pill_router_grants(harness, model, routing, accounts, pill_router) || api_provider_grants(harness, routing, accounts)
}

/// Whether the member put Antigravity on pill-router (`routing.harnesses`,
/// by any name it goes by), whatever else is signed in.
fn antigravity_on_pill_router(routing: &Routing) -> bool {
    routing.harnesses.iter().any(|(h, auth)| harness_id(h) == "antigravity" && auth.mode == AuthMode::PillRouter)
}

/// Whether the workspace's pill-router takes the place of the account the
/// hub leases from a grant broker it is told of at start
/// (`pill-router-antigravity`): it is connected and on, its last look said
/// it leases Antigravity's account (`antigravity_broker`), it has listed at
/// least one model its broker leases ([`PillRouterWire::AntigravityGrant`],
/// so the models the leased row served stay up on it rather than go off
/// before its first look lands), and the member put Antigravity on it. Then
/// one Antigravity account shows, pill-router's, never a second provider
/// beside it.
pub fn pill_router_supersedes_leased(pill_router: Option<&PillRouter>, routing: &Routing) -> bool {
    let Some(pr) = pill_router.filter(|pr| pr.enabled) else { return false };
    pr.status.as_ref().is_some_and(|s| s.antigravity_broker)
        && pr.models.values().any(|m| m.wires.contains(&PillRouterWire::AntigravityGrant))
        && antigravity_on_pill_router(routing)
}

/// Whether the workspace's pill-router claims Antigravity: connected and
/// on, with Antigravity put on it. Wider than
/// [`pill_router_supersedes_leased`]: a look under way (its address just
/// changed, its status and models not back yet) keeps the claim, so the
/// hub never makes the leased account again in the meantime.
pub fn pill_router_claims_antigravity(pill_router: Option<&PillRouter>, routing: &Routing) -> bool {
    pill_router.is_some_and(|pr| pr.enabled) && antigravity_on_pill_router(routing)
}

/// Whether pill-router does not serve `model` to `harness`, one put on it
/// ([`pill_router_serves`]): it runs only what pill-router serves it.
/// Antigravity on a pill-router that has synced no models yet runs on its
/// leased account as it would on its own: nothing narrows it.
pub fn pill_router_refuses(harness: &str, model: &str, pill_router: Option<&PillRouter>) -> bool {
    let unsynced = pill_router.is_none_or(|pr| pr.models.is_empty());
    if harness_id(harness) == "antigravity" && unsynced {
        return false;
    }
    !pill_router_serves(pill_router, model, harness)
}

/// Whether `harness` may run the model `row`, as everything that pairs a
/// model with a harness reads it: by its names or its maker's family
/// ([`model_runs_in`]), or, where no harness has a name for it, because the
/// source it is on gives it the model whatever maker's ([`source_grants`]:
/// Antigravity and Muse Code on pill-router, Muse Code on an API provider).
/// The one answer threads,
/// Dictation's cleanup, built-in roles and the hub's system jobs share.
///
/// Never a model the harness has turned off on the source it runs on now
/// ([`harness_allows_model_on_source`]): a shared provider's models are
/// switched on and off for each harness on it alone.
pub fn model_runs_in_on(row: &crate::rows::Model, harness: &str, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    let linked = |account: &str| row.accounts.iter().any(|a| a == account);
    (model_runs_in(row, harness, accounts) || (row.names.harnesses.is_empty() && source_grants(harness, &row.name, routing, accounts, pill_router)))
        && harness_allows_model_linked(harness, &row.name, &linked, routing, accounts, pill_router)
}

// ------------------------------------------------ per-harness model toggles

/// The most models one `harness.set_models` sets at once.
pub const HARNESS_MODELS_BATCH_MOST: usize = 500;
/// The most models a harness keeps a choice of on one source.
pub const HARNESS_MODELS_PER_SOURCE_MOST: usize = 500;
/// The source of a harness on its own sign-in ([`EffectiveAuth::Account`]).
pub const SOURCE_ACCOUNT: &str = "account";
/// The source of a harness on the workspace's pill-router.
pub const SOURCE_PILL_ROUTER: &str = "pill_router";
/// What starts the source of a harness on an API provider: `api:<its account's name>`.
pub const SOURCE_API_PREFIX: &str = "api:";

/// The source key of the API provider `provider` (by its account's name).
pub fn api_source_key(provider: &str) -> String {
    format!("{SOURCE_API_PREFIX}{provider}")
}

/// The API provider a source key names, where it names one.
pub fn api_source_provider(source: &str) -> Option<&str> {
    source.strip_prefix(SOURCE_API_PREFIX)
}

/// The source `harness` runs its models on, as [`Routing::harness_models`]
/// keys it, for its auth as it stands: its own sign-in (`account`, also
/// for one with nothing set up that keeps a sign-in of its own on the
/// node), pill-router (`pill_router`), or an API provider
/// (`api:<provider>`). None where it has nothing to run on: on API with no
/// provider chosen (removed, or none yet), or Pi with none set
/// up ([`api_only`]).
pub fn source_key_for_auth(harness: &str, auth: &EffectiveAuth) -> Option<String> {
    match auth {
        EffectiveAuth::Account { .. } => Some(SOURCE_ACCOUNT.to_owned()),
        EffectiveAuth::Api { provider: Some(provider) } => Some(api_source_key(provider)),
        EffectiveAuth::Api { provider: None } => None,
        EffectiveAuth::PillRouter => Some(SOURCE_PILL_ROUTER.to_owned()),
        EffectiveAuth::NotSetUp => (!api_only(harness)).then(|| SOURCE_ACCOUNT.to_owned()),
    }
}

/// [`source_key_for_auth`] for `harness` as the workspace has it now.
pub fn harness_source_key(harness: &str, routing: &Routing, accounts: &[Account]) -> Option<String> {
    source_key_for_auth(harness, &harness_auth(harness, routing, accounts))
}

/// The harness's own word on `model` on `source` ([`Routing::harness_models`]),
/// where it has one: the harness however it is written, the model trimmed.
pub fn harness_model_override(routing: &Routing, harness: &str, source: &str, model: &str) -> Option<bool> {
    let id = harness_id(harness);
    let model = model.trim();
    routing
        .harness_models
        .iter()
        .filter(|(h, _)| harness_id(h) == id)
        .find_map(|(_, sources)| sources.get(source).and_then(|models| models.get(model)).copied())
}

/// Whether an API provider's own switch has `model` on: as its catalog has
/// it where it lists the model; else whether it serves it at all (its
/// `models`: an account of old with no catalog, or a model a member linked
/// to it by hand, `model.update { accounts }`). A model it neither lists
/// nor serves is not on.
pub fn account_model_default(account: &Account, model: &str) -> bool {
    let model = model.trim();
    account.catalog.models.get(model).map_or_else(|| account.models.contains_key(model), |m| m.enabled)
}

/// Whether a sign-in's own switch has `model` on: off only where its
/// catalog lists it off by a member's choice. One it does not list (a model
/// its node keeps, or one named by hand elsewhere) is left to what else
/// decides it, and so is one off because its provider refused it there
/// ([`crate::catalog::CatalogModel::refused`]): that is the sign-in's
/// refusal, said as such ([`off_own_sign_in`]), never a switch.
fn sign_in_model_default(account: &Account, model: &str) -> bool {
    account.catalog.models.get(model.trim()).is_none_or(|m| m.enabled || m.refused.is_some())
}

/// Whether pill-router's model `m` is on for `harness` until the harness
/// says otherwise ([`Routing::harness_models`]): the member's switch of it
/// there ([`PillRouterModel::enabled`]) and, for Muse Code, either a
/// subscription among the tiers pill-router says it has
/// ([`PillRouterModel::subscription_backed`]) or Meta's own family, which
/// Muse Code runs wherever it is served. Any other (another maker's, or of
/// no maker's family: GLM) served by API key alone waits to be turned on. This goes by the tiers said, never by which
/// of them a request ends up on: a model with both may still be served, and
/// billed, by the key. A pill-router that says no model's tiers (one from
/// before `tier_kinds`) leaves the switch to decide. `pr` is all of
/// pill-router, never some of its models: whether it says any tier is read
/// across them.
pub fn pill_router_model_default_for(pr: &PillRouter, harness: &str, m: &PillRouterModel) -> bool {
    m.enabled && (harness_id(harness) != "muse" || m.subscription_backed() || crate::catalog::model_family(&m.id) == Some("muse") || pr.models.values().all(|x| x.tier_kinds.is_empty()))
}

/// Whether `model` is on for `harness` on `source`: the harness's own word
/// where it has one ([`harness_model_override`]); else the source's switch,
/// shared by every harness on it: a sign-in's catalog
/// ([`sign_in_model_default`]; none at the hub, as for Muse Code's own, is
/// on), an API provider's ([`account_model_default`]; one gone, none), and
/// pill-router's ([`pill_router_model_default_for`]; one it routes no model
/// of, on, so a pill-router that synced nothing yet narrows nothing here).
pub fn harness_model_enabled(harness: &str, source: &str, model: &str, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    harness_model_enabled_linked(harness, source, model, &|_| false, routing, accounts, pill_router)
}

/// [`harness_model_enabled`], with `linked` saying which accounts the
/// model's row names as serving it (its `accounts`): one an API provider
/// does not list in its catalog is on there where the row links it, as the
/// record's `serves_model` has it.
pub fn harness_model_enabled_linked(harness: &str, source: &str, model: &str, linked: &dyn Fn(&str) -> bool, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    if let Some(on) = harness_model_override(routing, harness, source, model) {
        return on;
    }
    if source == SOURCE_PILL_ROUTER {
        return pill_router.is_none_or(|pr| pill_router_model(pr, model).is_none_or(|m| pill_router_model_default_for(pr, harness, m)));
    }
    if let Some(provider) = api_source_provider(source) {
        // A provider that lists no models serves whatever it is asked:
        // nothing there is off.
        return accounts.iter().find(|a| a.name == provider).is_some_and(|a| {
            let listed = a.catalog.models.contains_key(model.trim());
            (a.models.is_empty() && a.catalog.models.is_empty()) || account_model_default(a, model) || (!listed && linked(&a.name))
        });
    }
    // A multi-source harness's own account is its sign-in whichever of its
    // sources stands for it now.
    let own = if is_multi_source_harness(harness) { own_sign_in_name(harness, accounts) } else { harness_auth(harness, routing, accounts).account().map(str::to_owned) };
    match own {
        Some(name) => accounts.iter().find(|a| a.name == name).is_none_or(|a| sign_in_model_default(a, model)),
        None => true,
    }
}

/// Whether `harness` may run `model` on the source it runs on now
/// ([`harness_source_key`]), as far as the per-harness switches go
/// ([`harness_model_enabled`]). A harness with nothing to run on is not
/// narrowed here: what it runs on refuses it in its own words. With no
/// harness's choice kept, each source's own switch decides, as it always
/// did.
pub fn harness_allows_model_on_source(harness: &str, model: &str, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    harness_allows_model_linked(harness, model, &|_| false, routing, accounts, pill_router)
}

/// [`harness_allows_model_on_source`], with `linked` as
/// [`harness_model_enabled_linked`] takes it.
pub fn harness_allows_model_linked(harness: &str, model: &str, linked: &dyn Fn(&str) -> bool, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    if chosen_sources(harness, routing).is_some() {
        // Several sources: allowed where any of them that offers the model
        // (or cannot say) has it on for this harness; where none offers it,
        // as its first source has it.
        let keys = active_source_keys(harness, routing, accounts);
        let Some(first) = keys.first() else { return true };
        let offering: Vec<&String> = keys.iter().filter(|key| source_offers(harness, key, model, linked, routing, accounts, pill_router) != Some(false)).collect();
        if offering.is_empty() {
            return harness_model_enabled_linked(harness, first, model, linked, routing, accounts, pill_router);
        }
        return offering.into_iter().any(|key| harness_model_enabled_linked(harness, key, model, linked, routing, accounts, pill_router));
    }
    match harness_source_key(harness, routing, accounts) {
        Some(source) => harness_model_enabled_linked(harness, &source, model, linked, routing, accounts, pill_router),
        None => true,
    }
}

/// [`pill_router_serves`], with each harness's own choice of pill-router's
/// models ([`Routing::harness_models`] under `pill_router`): a model the
/// harness turned on is served it though the member turned it off for the
/// rest, and one it turned off is not though it is on for the rest. With no
/// choice of its own, [`pill_router_model_default_for`].
pub fn pill_router_serves_for(pill_router: Option<&PillRouter>, model: &str, harness: &str, routing: &Routing) -> bool {
    let Some(pr) = pill_router.filter(|pr| pr.enabled) else { return false };
    pill_router_model(pr, model).is_some_and(|m| {
        let on = harness_model_override(routing, harness, SOURCE_PILL_ROUTER, &m.id).unwrap_or_else(|| pill_router_model_default_for(pr, harness, m));
        on && pill_router_model_runs_in(harness, m) && (harness_id(harness) == "antigravity" || m.speaks_with(harness))
    })
}

/// [`pill_router_refuses`], with each harness's own choice of pill-router's
/// models ([`pill_router_serves_for`]).
pub fn pill_router_refuses_for(harness: &str, model: &str, pill_router: Option<&PillRouter>, routing: &Routing) -> bool {
    let unsynced = pill_router.is_none_or(|pr| pr.models.is_empty());
    if harness_id(harness) == "antigravity" && unsynced {
        return false;
    }
    !pill_router_serves_for(pill_router, model, harness, routing)
}

// ------------------------------------------------ multi-source harnesses

/// Harnesses that run on several sources at once (`harness.set_sources`):
/// OpenCode (its own account, pill-router and any API providers) and Pi
/// (pill-router and any API providers; it has no account). Each keeps its
/// own models per source ([`Routing::harness_models`]), all offered side by
/// side, and a turn runs on the one its thread chose ([`resolve_turn_auth`]).
pub const MULTI_SOURCE_HARNESSES: &[&str] = &["opencode", "pi"];

/// The AI labs' own harnesses: each runs on one source alone (its own
/// account, one API provider or pill-router; never several), and only the
/// models the harness itself lists where that bounds it
/// ([`harness_native_models`], [`native_bound_applies`]).
pub const AI_LAB_HARNESSES: &[&str] = &["claude-code", "codex", CODEX_SECURITY, "muse", "antigravity"];

/// The sign-in providers of [`AI_LAB_HARNESSES`]: a model is never added to
/// one of these by hand, as the harness lists its own.
pub const AI_LAB_SIGN_IN_PROVIDERS: &[&str] = &["claude", "codex", "muse", "google-antigravity"];

/// The most API providers one multi-source harness runs on at once.
pub const HARNESS_SOURCES_PROVIDERS_MOST: usize = 32;

/// Whether `harness` (as written anywhere) runs on several sources at once
/// ([`MULTI_SOURCE_HARNESSES`]).
pub fn is_multi_source_harness(harness: &str) -> bool {
    MULTI_SOURCE_HARNESSES.contains(&harness_id(harness).as_str())
}

/// Whether `harness` (as written anywhere) is an AI lab's own
/// ([`AI_LAB_HARNESSES`]).
pub fn is_ai_lab_harness(harness: &str) -> bool {
    AI_LAB_HARNESSES.contains(&harness_id(harness).as_str())
}

/// Whether an account is the sign-in of an AI lab's harness
/// ([`AI_LAB_SIGN_IN_PROVIDERS`]): its models are the harness's to list.
pub fn is_ai_lab_sign_in(account: &Account) -> bool {
    account.kind == AccountKind::SignIn && AI_LAB_SIGN_IN_PROVIDERS.iter().any(|p| provider_is(&account.provider, p))
}

/// Why `harness.set_sources` is refused for `harness`: it is not one that
/// runs on several sources ([`MULTI_SOURCE_HARNESSES`]).
pub fn several_sources_refusal(harness: &str) -> Option<String> {
    (!is_multi_source_harness(harness)).then(|| {
        let name = harness_display_name(harness);
        if is_ai_lab_harness(harness) {
            format!("{name} runs on one source at a time: its own account, one API provider or pill-router (harness.set_auth)")
        } else {
            format!("only OpenCode and Pi run on several sources at once; {name} takes one (harness.set_auth)")
        }
    })
}

/// A multi-source harness's sources, as the member chose them
/// (`harness.set_sources`): its own account, pill-router and API providers,
/// any of them at once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MultiHarnessSources {
    /// Its own account (OpenCode): the hub's sign-in, or its node's own.
    #[serde(default)]
    pub account: bool,
    /// The workspace's pill-router.
    #[serde(default)]
    pub pill_router: bool,
    /// API providers, by their accounts' names, in the order chosen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<String>,
}

impl MultiHarnessSources {
    /// Whether none is chosen.
    pub fn is_empty(&self) -> bool {
        !self.account && !self.pill_router && self.providers.is_empty()
    }

    /// The source keys chosen ([`Routing::harness_models`]'s), in the order
    /// a turn tries them: `account`, `pill_router`, then `api:<provider>`
    /// for each provider in order.
    pub fn source_keys(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.account {
            out.push(SOURCE_ACCOUNT.to_owned());
        }
        if self.pill_router {
            out.push(SOURCE_PILL_ROUTER.to_owned());
        }
        out.extend(self.providers.iter().map(|p| api_source_key(p)));
        out
    }
}

/// The sources a multi-source harness has chosen ([`Routing::harness_sources`]),
/// the harness however it is written; none for any other harness, or one
/// that goes by its one auth still.
pub fn chosen_sources<'a>(harness: &str, routing: &'a Routing) -> Option<&'a MultiHarnessSources> {
    if routing.harness_sources.is_empty() || !is_multi_source_harness(harness) {
        return None;
    }
    let id = harness_id(harness);
    routing.harness_sources.iter().find(|(h, _)| harness_id(h) == id).map(|(_, sources)| sources)
}

/// The name of `harness`'s own sign-in at the hub, where it has one.
pub fn own_sign_in_name(harness: &str, accounts: &[Account]) -> Option<String> {
    harness_kind(harness).account.and_then(|p| sign_in_of(accounts, p)).map(|a| a.name.clone())
}

/// A multi-source harness's chosen sources as auths, in order: its own
/// account (Pi has none), pill-router, then each API provider that is
/// still there and can serve it (one removed is passed over).
fn explicit_sources(harness: &str, sources: &MultiHarnessSources, accounts: &[Account]) -> Vec<EffectiveAuth> {
    let id = harness_id(harness);
    let mut out = Vec::new();
    if sources.account && !api_only(&id) {
        out.push(EffectiveAuth::Account { account: own_sign_in_name(&id, accounts) });
    }
    if sources.pill_router {
        out.push(EffectiveAuth::PillRouter);
    }
    for provider in &sources.providers {
        if accounts.iter().any(|a| &a.name == provider && provider_fits(a, &id)) && !out.iter().any(|auth| auth.api() == Some(provider.as_str())) {
            out.push(EffectiveAuth::Api { provider: Some(provider.clone()) });
        }
    }
    out
}

/// Every source `harness` runs on now, in the order a turn tries them.
///
/// A single-source harness (every AI lab's, and a multi-source one with no
/// several sources chosen) has 0 or 1: its [`harness_auth`] where that
/// names something it runs on ([`source_key_for_auth`]). So a workspace
/// from before, with OpenCode or Pi on one auth in `routing.harnesses` (or
/// OpenCode on its signed-in account by default), reads as it always did.
/// A multi-source harness with its sources chosen
/// ([`Routing::harness_sources`]) has each of them that is there.
pub fn effective_sources(harness: &str, routing: &Routing, accounts: &[Account]) -> Vec<EffectiveAuth> {
    if let Some(sources) = chosen_sources(harness, routing) {
        return explicit_sources(harness, sources, accounts);
    }
    let auth = single_harness_auth(harness, routing, accounts);
    match source_key_for_auth(harness, &auth) {
        Some(_) => vec![auth],
        None => Vec::new(),
    }
}

/// [`effective_sources`] as source keys ([`source_key_for_auth`]), each once.
pub fn active_source_keys(harness: &str, routing: &Routing, accounts: &[Account]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in effective_sources(harness, routing, accounts).iter().filter_map(|auth| source_key_for_auth(harness, auth)) {
        if !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

/// Whether the source `source` of `harness` offers `model`: `Some(true)`
/// where it serves it (pill-router routes it to the harness; an API
/// provider lists or serves it, or lists nothing and serves what it is
/// asked; the harness's sign-in at the hub lists or serves it),
/// `Some(false)` where it does not, and `None` where it cannot say (the
/// harness's own account with no sign-in at the hub, its node's own, or a
/// sign-in that lists nothing yet). `linked` says which accounts the model's row links.
pub fn source_offers(harness: &str, source: &str, model: &str, linked: &dyn Fn(&str) -> bool, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> Option<bool> {
    let model = model.trim();
    let lists = |a: &Account| (a.models.is_empty() && a.catalog.models.is_empty()) || a.catalog.models.contains_key(model) || a.models.contains_key(model) || linked(&a.name);
    if source == SOURCE_PILL_ROUTER {
        return Some(pill_router_serves_for(pill_router, model, harness, routing));
    }
    if let Some(provider) = api_source_provider(source) {
        return Some(accounts.iter().find(|a| a.name == provider).is_some_and(lists));
    }
    if source == SOURCE_ACCOUNT {
        // A sign-in that lists nothing yet says nothing of what it serves.
        return match own_sign_in_name(harness, accounts).and_then(|name| accounts.iter().find(|a| a.name == name)) {
            Some(own) if own.models.is_empty() && own.catalog.models.is_empty() => linked(&own.name).then_some(true),
            Some(own) => Some(lists(own)),
            None => None,
        };
    }
    Some(false)
}

/// The auth a turn of `harness` on `model` runs on.
///
/// A single-source harness: its [`harness_auth`], always. A multi-source
/// harness ([`MULTI_SOURCE_HARNESSES`]) on several sources: the one its
/// thread chose (`preferred_source`: `account`, `pill_router` or
/// `api:<provider>`) where that is among them and, for `model`, does not
/// refuse it ([`source_offers`]) and has it on for the harness; else, in
/// order (`account`, `pill_router`, then providers as listed), the first
/// that offers the model and has it on, one ready now
/// ([`auth_ready_with`]'s) before one switched off or not connected, then
/// one that may offer it (its own account where the hub holds no sign-in
/// of it); else its first source that is ready, else its first. With
/// none, its [`harness_auth`] (which says why nothing runs).
///
/// With the model's row at hand, ask [`resolve_turn_auth_of`]: only the row
/// says that the harness's own account runs a model its list leaves out.
pub fn resolve_turn_auth(harness: &str, model: Option<&str>, preferred_source: Option<&str>, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> EffectiveAuth {
    resolve_turn_auth_of(harness, None, model, preferred_source, routing, accounts, pill_router)
}

/// [`resolve_turn_auth`], with the record's row of the model (`row`; none
/// where it has none). The harness's own account, where it is on and runs
/// the row though its list leaves it out ([`own_account_runs`]), comes
/// before a source that serves the model but is switched off. Where the
/// account does not run it, the turn still resolves to the one switched
/// off, and is refused naming it.
pub fn resolve_turn_auth_of(harness: &str, row: Option<&crate::rows::Model>, model: Option<&str>, preferred_source: Option<&str>, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> EffectiveAuth {
    if !is_multi_source_harness(harness) {
        return harness_auth(harness, routing, accounts);
    }
    let keyed: Vec<(String, EffectiveAuth)> = effective_sources(harness, routing, accounts).into_iter().filter_map(|auth| source_key_for_auth(harness, &auth).map(|key| (key, auth))).collect();
    if keyed.is_empty() {
        return harness_auth(harness, routing, accounts);
    }
    let id = harness_id(harness);
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    let none = |_: &str| false;
    let on = |key: &str| model.is_none_or(|model| harness_model_enabled(harness, key, model, routing, accounts, pill_router));
    let offers = |key: &str| model.map_or(Some(true), |model| source_offers(harness, key, model, &none, routing, accounts, pill_router));
    let ready = |auth: &EffectiveAuth| source_ready(&id, auth, accounts, pill_router);
    if let Some(preferred) = preferred_source.map(str::trim).filter(|p| !p.is_empty()) {
        if let Some((_, auth)) = keyed.iter().find(|(key, _)| key == preferred && offers(key) != Some(false) && on(key)) {
            return auth.clone();
        }
    }
    type Pass<'p> = &'p dyn Fn(&str, &EffectiveAuth) -> bool;
    let passes: [Pass<'_>; 5] = [
        &|key, auth| offers(key) == Some(true) && on(key) && ready(auth),
        &|key, auth| offers(key).is_none() && on(key) && ready(auth),
        &|key, auth| key == SOURCE_ACCOUNT && ready(auth) && row.is_some_and(|row| own_account_runs(harness, row, routing, accounts, pill_router)),
        &|key, _| offers(key) == Some(true) && on(key),
        &|key, _| offers(key).is_none() && on(key),
    ];
    if model.is_some() {
        for pass in passes {
            if let Some((_, auth)) = keyed.iter().find(|(key, auth)| pass(key, auth)) {
                return auth.clone();
            }
        }
    }
    keyed.iter().find(|(_, auth)| ready(auth)).or(keyed.first()).map(|(_, auth)| auth.clone()).unwrap_or(EffectiveAuth::NotSetUp)
}

/// Whether a multi-source harness's own account, its sign-in at the hub,
/// runs `row` as the record holds it (its `could_run`), though the account's
/// list may leave it out: the row names the harness, or names none and no
/// account that is on serves it; the harness has it on there; and the
/// sign-in is not known to refuse it ([`own_sign_in_bars`]). Never one
/// switched off everywhere: accounts know it and none that is on serves it.
fn own_account_runs(harness: &str, row: &crate::rows::Model, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    let id = harness_id(harness);
    let linked = |a: &str| row.accounts.iter().any(|n| n == a);
    let serves = |a: &Account| linked(&a.name) || a.models.contains_key(&row.name);
    // One that serves only a member's own turns never counts, as the
    // record's lists leave it out.
    let gateway = || accounts.iter().filter(|a| !a.serves.own_turns());
    let served = gateway().any(|a| a.state != AccountState::Off && serves(a));
    let known = gateway().any(|a| serves(a) || a.catalog.models.get(&row.name).is_some_and(|m| m.refused.is_none()));
    if known && !served {
        return false;
    }
    let named = row.harnesses();
    let may = if named.is_empty() { !served } else { named.iter().any(|h| harness_id(h) == id) };
    may && harness_model_enabled_linked(harness, SOURCE_ACCOUNT, &row.name, &linked, routing, accounts, pill_router) && !own_sign_in_bars(harness, row, routing, accounts, pill_router)
}

/// Whether the source `source` of `harness` may run `model` for it: it is
/// among the harness's sources now, does not refuse the model
/// ([`source_offers`]) and has it on for the harness
/// ([`harness_model_enabled`]). What a thread's or a role's chosen source
/// is held to.
pub fn source_runs_model(harness: &str, source: &str, model: &str, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    let none = |_: &str| false;
    active_source_keys(harness, routing, accounts).iter().any(|key| key == source)
        && source_offers(harness, source, model, &none, routing, accounts, pill_router) != Some(false)
        && harness_model_enabled(harness, source, model, routing, accounts, pill_router)
}

/// [`resolve_turn_auth`]'s source key ([`source_key_for_auth`]).
pub fn resolve_turn_source(harness: &str, model: Option<&str>, preferred_source: Option<&str>, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> Option<String> {
    source_key_for_auth(harness, &resolve_turn_auth(harness, model, preferred_source, routing, accounts, pill_router))
}

/// `routing` as one turn of `harness` on `model` reads it: a multi-source
/// harness on several sources ([`Routing::harness_sources`]) put on the
/// one the turn resolves to ([`resolve_turn_auth`]) alone, so everything
/// that asks how the harness is signed in for this turn (its grant, the
/// gateway's views, its limits) reads that one source. Any other harness,
/// or one with nothing chosen, reads `routing` as it is.
///
/// With the model's row at hand, ask [`routing_for_turn_of`].
pub fn routing_for_turn<'a>(harness: &str, model: Option<&str>, preferred_source: Option<&str>, routing: &'a Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> std::borrow::Cow<'a, Routing> {
    routing_for_turn_of(harness, None, model, preferred_source, routing, accounts, pill_router)
}

/// [`routing_for_turn`], with the record's row of the model
/// ([`resolve_turn_auth_of`]). Everything that reads one turn's routing asks
/// with its row, so all of it reads the same source.
pub fn routing_for_turn_of<'a>(harness: &str, row: Option<&crate::rows::Model>, model: Option<&str>, preferred_source: Option<&str>, routing: &'a Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> std::borrow::Cow<'a, Routing> {
    if chosen_sources(harness, routing).is_none() {
        return std::borrow::Cow::Borrowed(routing);
    }
    let auth = resolve_turn_auth_of(harness, row, model, preferred_source, routing, accounts, pill_router);
    let id = harness_id(harness);
    let mut narrowed = routing.clone();
    narrowed.harness_sources.retain(|h, _| harness_id(h) != id);
    narrowed.harnesses.retain(|h, _| harness_id(h) != id);
    let one = match auth {
        EffectiveAuth::Account { .. } => Some(HarnessAuth { mode: AuthMode::Account, provider: None }),
        EffectiveAuth::Api { provider } => Some(HarnessAuth { mode: AuthMode::Api, provider }),
        EffectiveAuth::PillRouter => Some(HarnessAuth { mode: AuthMode::PillRouter, provider: None }),
        EffectiveAuth::NotSetUp => None,
    };
    if let Some(one) = one {
        narrowed.harnesses.insert(id, one);
    }
    std::borrow::Cow::Owned(narrowed)
}

/// Whether a turn of `harness` on `turn` (its routing narrowed to one
/// source: [`routing_for_turn`]) leaves what the hub granted its node where
/// it is: a multi-source harness's turn on another source than its own
/// account, while its account is still one of its sources in `full`, keeps
/// it for its next turn there.
pub fn keeps_account_grant(harness: &str, full: &Routing, turn: &Routing, accounts: &[Account]) -> bool {
    chosen_sources(harness, full).is_some()
        && harness_auth(harness, turn, accounts).account().is_none()
        && effective_sources(harness, full, accounts).iter().any(|auth| matches!(auth, EffectiveAuth::Account { .. }))
}

/// The source a turn of `row` on `model` is pinned to: the thread's own
/// (`source`, chosen with its model), else its role's where the thread's
/// model is its role's; only for the model it was chosen with, never a
/// fallback's turn on another model (that goes to the first of the
/// harness's sources that serves it). What a turn's routing and its seat
/// at the gateway both read.
pub fn pinned_source(row: &crate::rows::Thread, role: Option<&crate::rows::Role>, model: Option<&str>) -> Option<String> {
    let same = |chosen: Option<&str>| model.is_some() && model.map(str::trim) == chosen.map(str::trim);
    let thread_pin = row.source.clone().filter(|_| row.chosen && same(row.model.as_deref()));
    let role_pin = role.filter(|r| !row.chosen && same(r.model.as_deref())).and_then(|r| r.source.clone());
    thread_pin.or(role_pin)
}

/// Whether a row of Codex's model list (its `/models`, or the models cache
/// its CLI keeps of it) is hidden from Codex's pickers, failing closed: it is
/// shown only where its `visibility` is left out or is `list` (any case),
/// and neither `is_hidden` nor `hidden` is true. Any other word (`hide`,
/// `none`, a word from a later Codex, a `null`) hides it. The one rule the
/// hub's look at a Codex sign-in and a node's look at its cache share.
pub fn codex_model_hidden(row: &serde_json::Value) -> bool {
    let listed = match row.get("visibility") {
        None => true,
        Some(serde_json::Value::String(visibility)) => visibility.eq_ignore_ascii_case("list"),
        Some(_) => false,
    };
    !listed || row.get("is_hidden") == Some(&serde_json::Value::Bool(true)) || row.get("hidden") == Some(&serde_json::Value::Bool(true))
}

/// Whether `source` names a source key at all: `account`, `pill_router` or
/// `api:<provider>` with a provider named.
pub fn source_key_valid(source: &str) -> bool {
    source == SOURCE_ACCOUNT || source == SOURCE_PILL_ROUTER || api_source_provider(source).is_some_and(|p| !p.trim().is_empty())
}

/// Whether `harness` runs on pill-router alone: its one auth is pill-router,
/// or pill-router is the only one of its several sources. A multi-source
/// harness with pill-router beside its account or a provider is not.
pub fn only_on_pill_router(harness: &str, routing: &Routing) -> bool {
    if let Some(sources) = chosen_sources(harness, routing) {
        return sources.pill_router && !sources.account && sources.providers.is_empty();
    }
    let id = harness_id(harness);
    routing.harnesses.iter().any(|(name, auth)| auth.mode == AuthMode::PillRouter && harness_id(name) == id)
}

/// The harness whose own list bounds `harness`'s models: itself, or Codex
/// for Codex Security (Codex with OpenAI's security plugin, on Codex's
/// sign-in and models).
fn native_list_harness(harness: &str) -> String {
    let id = harness_id(harness);
    if id == CODEX_SECURITY {
        "codex".to_owned()
    } else {
        id
    }
}

/// The models an AI lab's harness ([`AI_LAB_HARNESSES`]) lists itself, by
/// every name it knows them by: those its nodes listed from the harness
/// (model rows it brought, [`crate::rows::Model::from_harness`], or any it
/// lists, [`crate::rows::Model::listed_by`]), and with them those its
/// sign-in at the hub listed on its last look
/// ([`crate::catalog::Discovery::ok`]), so a node's list kept from before
/// never freezes it. None for another harness, or one with neither yet:
/// nothing bounds it then, so a harness is never left with no model while
/// its list is still to come.
pub fn harness_native_models(harness: &str, models: &[crate::rows::Model], accounts: &[Account]) -> Option<std::collections::BTreeSet<String>> {
    if !is_ai_lab_harness(harness) {
        return None;
    }
    let lister = native_list_harness(harness);
    let mut out = std::collections::BTreeSet::new();
    for row in models.iter().filter(|row| row.from_harness.as_deref().is_some_and(|h| harness_id(h) == lister) || row.listed_by.iter().any(|h| harness_id(h) == lister)) {
        out.insert(row.name.trim().to_owned());
        out.extend(row.names.harnesses.iter().filter(|n| harness_id(&n.harness) == lister).map(|n| n.name.trim().to_owned()));
    }
    // Its sign-in's list, where its last look listed them: every model the
    // harness's own account serves now, so a node's list kept from before
    // (a node gone, or a harness moved off its account) never freezes it.
    let own = harness_kind(&lister).account.and_then(|p| sign_in_of(accounts, p));
    if let Some(own) = own.filter(|own| own.catalog.discovery.as_ref().is_some_and(|d| d.ok)) {
        for (name, entry) in &own.catalog.models {
            out.insert(name.trim().to_owned());
            if !entry.id.trim().is_empty() {
                out.insert(entry.id.trim().to_owned());
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Whether an AI lab's harness may run `model` (served as `id`, where a
/// provider names it so) off its own account: the harness lists it
/// ([`harness_native_models`]), by the model's name, the id it is served
/// as, or the harness's own name for it. Any other harness, and one whose
/// list is still to come, may.
pub fn harness_native_allows(harness: &str, model: &str, id: Option<&str>, models: &[crate::rows::Model], accounts: &[Account]) -> bool {
    let Some(native) = harness_native_models(harness, models, accounts) else { return true };
    let row = models.iter().find(|row| row.name == model.trim());
    native_allows_in(harness, &native, model, id, row)
}

/// [`harness_native_allows`] against a list already worked out
/// ([`harness_native_models`]), with the model's row where there is one.
pub fn native_allows_in(harness: &str, native: &std::collections::BTreeSet<String>, model: &str, id: Option<&str>, row: Option<&crate::rows::Model>) -> bool {
    let lister = native_list_harness(harness);
    let model = model.trim();
    let own_names = row.into_iter().flat_map(|row| row.names.harnesses.iter()).filter(|n| harness_id(&n.harness) == lister || harness_id(&n.harness) == harness_id(harness)).map(|n| n.name.trim());
    std::iter::once(model).chain(id.map(str::trim)).chain(own_names).any(|name| !name.is_empty() && native.contains(name))
}

/// [`native_allows_in`] for a model pill-router routes: by its canonical id
/// or any of its aliases.
pub fn pill_router_native_allows(harness: &str, native: &std::collections::BTreeSet<String>, model: &PillRouterModel, models: &[crate::rows::Model]) -> bool {
    let row = models.iter().find(|row| row.name == model.id);
    native_allows_in(harness, native, &model.id, None, row) || model.aliases.iter().any(|alias| native_allows_in(harness, native, alias, None, None))
}

/// Whether the auth `auth` bounds `harness`'s models by its own list
/// ([`harness_native_allows`]): an AI lab's harness on an API provider or
/// pill-router. On its own account its sign-in says what it runs.
/// Antigravity on pill-router runs on an Antigravity account leased from
/// its grant broker: the broker's list is Antigravity's own, so it is not
/// bounded again here. Muse Code is bounded by neither: it lists Meta's
/// models alone, and off its own account runs what pill-router names it for
/// or its API provider serves.
pub fn native_bound_applies(harness: &str, auth: &EffectiveAuth) -> bool {
    let id = harness_id(harness);
    id != "muse" && is_ai_lab_harness(&id) && match auth {
        EffectiveAuth::Api { .. } => true,
        EffectiveAuth::PillRouter => id != "antigravity",
        _ => false,
    }
}

/// Where the hub keeps, for a while, a provider's key the member pastes in
/// a thread's ask (TP-3): one name per ask (`staging:key:r<rev>`), kept by
/// the hub for itself (no job, routine, `secret_ref` or channel check
/// reaches it), read once as the member's yes adds the provider, and let
/// go however the ask ends. Not among the names an ask's `secret` part is
/// refused ([`crate::ask::SECRET_RESERVED_PREFIXES`]): the record raises
/// the part, and the hub takes a paste under it only for that ask.
pub const KEY_STAGING_PREFIX: &str = "staging:key:";

/// Whether a kept secret's name is a staged provider key ([`KEY_STAGING_PREFIX`]).
pub fn key_staging(name: &str) -> bool {
    name.trim().starts_with(KEY_STAGING_PREFIX)
}

/// Where a provider is reached and in which wire: a preset's own base URL
/// for the wire named (its first where none is), never another; a custom
/// provider's base URL, checked, in the wire it names.
pub fn resolve(preset_of: ApiPreset, base_url: Option<&str>, wire: Option<ApiWire>) -> Result<(String, ApiWire), String> {
    let info = preset(preset_of);
    let given = base_url.map(str::trim).filter(|b| !b.is_empty());
    if preset_of == ApiPreset::Custom {
        let Some(base) = given else { return Err("a custom provider names its base URL".into()) };
        let Some(wire) = wire else { return Err("a custom provider names its wire: `anthropic`, `openai_compatible` or `gemini`".into()) };
        return Ok((check_base_url(base)?, wire));
    }
    let wire = wire.or(info.first_wire()).unwrap_or_default();
    let Some(own) = info.base_for(wire) else {
        return Err(format!("{} does not speak the `{}` wire", info.label, serde_json::to_value(wire).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()));
    };
    if let Some(base) = given {
        if check_base_url(base)?.trim_end_matches('/') != own {
            return Err(format!("{}'s key goes only to {own}: add a custom provider for another base URL", info.label));
        }
    }
    Ok((own.to_owned(), wire))
}

/// The provider name an API provider's account goes by.
pub fn provider_of(preset_of: ApiPreset) -> &'static str {
    match preset_of {
        ApiPreset::Anthropic => "api-anthropic",
        ApiPreset::Openai => "api-openai",
        ApiPreset::Openrouter => "api-openrouter",
        ApiPreset::Opencode => "api-opencode",
        ApiPreset::Meta => "api-meta",
        ApiPreset::Custom => "api-custom",
    }
}

/// Harness ids, checked: a few short ids, each of letters, digits and dashes.
pub fn check_harnesses(harnesses: &[String]) -> Result<Vec<String>, String> {
    if harnesses.len() > API_HARNESSES_MOST {
        return Err(format!("a provider serves at most {API_HARNESSES_MOST} harnesses"));
    }
    let mut out: Vec<String> = Vec::new();
    for h in harnesses {
        let h = h.trim().to_ascii_lowercase();
        if h.is_empty() || h.len() > 40 || !h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') {
            return Err(format!("`{}` is not a harness id", h.chars().take(40).collect::<String>()));
        }
        if harness_retired(&h) {
            return Err(format!("`{h}` (Gemini CLI) is no longer supported: Google's models run on Antigravity"));
        }
        if !out.contains(&h) {
            out.push(h);
        }
    }
    Ok(out)
}

/// A model id at a provider: no whitespace, not empty, not too long.
pub fn check_model_id(id: &str) -> Result<String, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("a model id is empty".into());
    }
    if id.len() > 200 || id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("`{}` is not a model id", id.chars().take(60).collect::<String>()));
    }
    Ok(id.to_owned())
}

// ------------------------------------------------------------- harness auth

/// How a harness is signed in: its one official account, or one of the
/// hub's API providers. There is one of each harness, never a pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    /// Its own sign-in: the hub's account for Claude Code, Codex, Antigravity, Muse Code and OpenCode (granted per turn), or the node's own when none is at the hub.
    ///
    /// The harness's own sign-in. Claude Code, Codex, Antigravity and
    /// OpenCode run straight against their provider with a short-lived
    /// grant the hub hands each node before a turn, from the account signed
    /// in once at the hub (Muse Code on an API key the hub mints with its
    /// sign-in; OpenCode on its console's access token alone, never the
    /// refresh token). A harness a member added, or an account harness with
    /// no account at the hub yet, runs on the sign-in its node keeps in its
    /// home (`pill-node sign-in muse`): choosing this puts one left on an
    /// API provider or pill-router back on it. Pi, on API providers alone,
    /// has none. No model request goes through the gateway.
    Account,
    /// An API provider the hub holds the key of. The harness is pointed at
    /// the gateway with the thread's token, never the key.
    Api,
    /// The workspace's pill-router: Antigravity on a leased account, any
    /// other harness through the gateway. Off or not connected, turns are
    /// refused.
    ///
    /// The workspace's pill-router ([`PillRouter`]). Antigravity runs on an
    /// account leased from it, every other harness through the gateway to
    /// it, on the models it routes. While pill-router is not connected or is
    /// switched off, the harness's turns are refused: never run on its own
    /// account or an API provider instead.
    PillRouter,
}

/// A harness's auth as the member chose it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessAuth {
    pub mode: AuthMode,
    /// The API provider, by its account's name: named for `api`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

/// What a harness can be signed in with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HarnessKind {
    /// Its id.
    pub harness: &'static str,
    /// The provider of its own account, where it has one.
    pub account: Option<&'static str>,
    /// The wires an API provider must speak to serve it. Empty: no API
    /// provider can, and it runs on its own account alone.
    pub wires: &'static [ApiWire],
}

const BOTH: &[ApiWire] = &[ApiWire::Anthropic, ApiWire::OpenaiCompatible];

/// The harnesses that have an account of their own. Any other harness
/// (Pi, one a member added, ...) can run on an Anthropic or
/// OpenAI-compatible API provider.
pub const ACCOUNT_HARNESSES: &[HarnessKind] = &[
    HarnessKind { harness: "claude-code", account: Some("claude"), wires: &[ApiWire::Anthropic] },
    HarnessKind { harness: "codex", account: Some("codex"), wires: &[ApiWire::OpenaiCompatible] },
    // Codex Security is Codex with OpenAI's security plugin: it shares
    // Codex's ChatGPT sign-in (the hub keeps the one refresh token and
    // grants each home only an access token) and speaks the Responses API
    // alone. Never a Gemini wire: [`blocked_for_codex_security`].
    HarnessKind { harness: CODEX_SECURITY, account: Some("codex"), wires: &[ApiWire::OpenaiCompatible] },
    // Antigravity signs in to the gateway itself (`auth.type: gateway`,
    // `AGY_LLM_GATEWAY_*`). On an API provider its turns run on google's
    // CLI, which speaks OpenAI's chat completions to the gateway (an
    // OpenAI-compatible provider serves them beside `/v1/responses`) or the
    // Gemini API (a provider of that wire); on its account they run on
    // `agy_acp_server`, as ever.
    HarnessKind { harness: "antigravity", account: Some("google-antigravity"), wires: &[ApiWire::OpenaiCompatible, ApiWire::Gemini] },
    // Muse Code signs in once at the hub (Meta's device code): the hub keeps
    // the sign-in and grants each node only the API key it mints with it.
    // On an API provider or pill-router it speaks OpenAI's Responses API to
    // the gateway (`endpoint_transport.base_url`, `META_API_KEY={token}`).
    HarnessKind { harness: "muse", account: Some("muse"), wires: &[ApiWire::OpenaiCompatible] },
    // OpenCode signs in once at the hub (its console's device code, with
    // the org it acts for): the hub keeps the sign-in, renews it, and grants
    // each node the access token alone, never the refresh token. On an API
    // provider or pill-router it speaks either wire to the gateway, as ever.
    HarnessKind { harness: "opencode", account: Some("opencode"), wires: BOTH },
];

/// Harnesses pill no longer runs: Gemini CLI over ACP, and the plain
/// `gemini-cli` id older hubs gave it (Google's models run on
/// Antigravity). A hub drops the rows an earlier one kept of them, and none
/// is added again.
pub const RETIRED_HARNESSES: &[&str] = &["acp.gemini", "gemini-cli"];

/// Providers whose sign-ins pill no longer keeps: Gemini CLI's own
/// (`google-gemini-cli`). Google sign-ins go through Antigravity.
pub const RETIRED_PROVIDERS: &[&str] = &["google-gemini-cli", "gemini-cli"];

/// Whether a sign-in's provider (as written anywhere) is the account of a
/// harness pill ships ([`ACCOUNT_HARNESSES`]): its harnesses are known, so
/// whether any added one runs on the sign-in can be told.
pub fn has_account_harness(provider: &str) -> bool {
    ACCOUNT_HARNESSES.iter().any(|k| k.account.is_some_and(|account| provider_is(provider, account)))
}

/// Whether an account's provider (as written anywhere) is one pill no
/// longer keeps sign-ins of.
pub fn provider_retired(provider: &str) -> bool {
    RETIRED_PROVIDERS.iter().any(|retired| provider_is(provider, retired))
}

/// Whether `harness` (as written anywhere) is one pill no longer runs.
pub fn harness_retired(harness: &str) -> bool {
    let id = harness_id(harness);
    RETIRED_HARNESSES.contains(&id.as_str())
}

fn squash(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// A harness's id as written anywhere (`Claude`, `Claude Code`,
/// `claude_code`, `ChatGPT`, `codex@0.161`): the id of an account harness,
/// or the name given, trimmed and in lowercase. The names harnesses went by
/// before (`Claude Code`, `Codex`, `Muse Code`) stay read.
pub fn harness_id(name: &str) -> String {
    let name = name.trim();
    let bare = name.split('@').next().unwrap_or_default();
    let squashed = squash(bare);
    match squashed.as_str() {
        "claude" | "claudecode" => "claude-code".into(),
        "codex" | "codexcli" | "chatgpt" => "codex".into(),
        "codexsecurity" => CODEX_SECURITY.into(),
        "antigravity" | "agy" | "googleantigravity" => "antigravity".into(),
        "muse" | "musecode" => "muse".into(),
        "acpgemini" => "acp.gemini".into(),
        _ => bare.trim().to_ascii_lowercase(),
    }
}

/// How long Antigravity's MCP client waits on one tool call before it gives
/// up (`MCP tool call to server "pill" timed out after 3m0s`): fixed in the
/// CLI, never a setting Pill passes it.
pub const ANTIGRAVITY_TOOL_CEILING: std::time::Duration = std::time::Duration::from_secs(180);

/// How long a harness waits on one tool call before it gives up on it, where
/// that is shorter than Pill may take; `None` for a harness that waits as
/// long as the node does (Claude Code, Codex: Pill sets their ceiling to
/// the engine's own) or one not known. The hub holds Memory's answer under
/// it, and the node every call it waits on.
pub fn harness_tool_ceiling(harness: &str) -> Option<std::time::Duration> {
    match harness_id(harness).as_str() {
        "antigravity" => Some(ANTIGRAVITY_TOOL_CEILING),
        _ => None,
    }
}

/// Whether a read-only run of `harness` keeps its read-only measure by the
/// driver's own means, as the engine's `zeron_harness::Harness::holds_read_only`
/// says (Claude Code, Codex, Codex Security): the one list the hub weighs a
/// read-only thread's handoff by before its node checks its engine.
pub fn holds_read_only(harness: &str) -> bool {
    matches!(harness_id(harness).as_str(), "claude-code" | "codex" | CODEX_SECURITY)
}

/// Whether `harness` can run a hub system job (Memory, Naming, Dictation
/// cleanup) bare, with no tool of any kind: Claude Code, Codex, OpenCode,
/// Pi and Antigravity, as the engine's `zeron_harness::supports_bare_runs`
/// says. Every other (Cursor, Muse, Grok, Devin, Hermes, fx, an ACP
/// registry agent) keeps built-in tools it cannot drop, and is never sent
/// one.
pub fn runs_bare(harness: &str) -> bool {
    matches!(harness_id(harness).as_str(), "claude-code" | "codex" | "opencode" | "pi" | "antigravity" | "mock")
}

/// Whether `harness` keeps a bare standby on its node for a system job
/// about to be asked (`zeron_harness::keeps_bare_standby`, kept in step,
/// checked by the node's tests): every harness that runs one bare
/// ([`runs_bare`]): Claude Code, Codex, OpenCode, Pi and Antigravity (and
/// the stand-in). A warm for any other (Muse, Cursor, the other ACP agents)
/// readies nothing (no grant leased, no seat opened).
pub fn keeps_bare_standby(harness: &str) -> bool {
    matches!(harness_id(harness).as_str(), "claude-code" | "codex" | "opencode" | "pi" | "antigravity" | "mock")
}

/// Why `harness` is never sent a system job, where it is not
/// ([`runs_bare`]).
pub fn bare_refusal(harness: &str) -> Option<String> {
    if is_codex_security(harness) {
        return Some("Codex Security runs security reviews alone and is never given system jobs. Choose Claude, ChatGPT, OpenCode, Pi or Antigravity for this job in Settings".into());
    }
    (!runs_bare(harness)).then(|| {
        format!("{harness} cannot run system jobs: it keeps tools it cannot turn off. Choose Claude, ChatGPT, OpenCode, Pi or Antigravity for this job in Settings")
    })
}

/// Codex Security's harness id (`@openai/codex-security`), as
/// [`harness_id`] gives it for `codex-security`, `codex_security`,
/// `codexsecurity` or `Codex Security`.
pub const CODEX_SECURITY: &str = "codex-security";

/// Whether `harness` (as written anywhere) is Codex Security.
pub fn is_codex_security(harness: &str) -> bool {
    harness_id(harness) == CODEX_SECURITY
}

/// Whether a model, by a name or an id (an alias, or the id an account
/// serves it as), is one Codex Security may never run: the owner's anti-ban
/// rule (an Antigravity account Codex Security reaches is banned), so it
/// fails closed on anything that may be Antigravity's or Google's:
/// - `antigravity` or `gemini` anywhere in it, in any case (`gemini4`,
///   `mygemini-pro`);
/// - the word `agy`, `google` or `gemma` (`gemma3` too), its words split at
///   anything but a letter or a digit (`agy:gpt-6-sol`, `agy_gpt-6-sol`,
///   `gpt-6-sol@agy`, `google.gemma-4`, `google/*`), while `agyle-model`
///   and `googly` are other words;
/// - another maker's family than OpenAI's ([`runs_model_id`]: Claude,
///   Gemini, Muse). A model of no maker's family (GLM, `gpt-oss`) is not
///   blocked by its name alone at an API provider, where the gateway asks
///   again of the id the account serves it as; on pill-router it is
///   ([`pill_router_model_blocked_for_codex_security`]).
pub fn blocked_for_codex_security(id: &str) -> bool {
    let lower = id.trim().to_ascii_lowercase();
    let google_word = |w: &String| w == "agy" || w == "google" || w.strip_prefix("gemma").is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()));
    lower.contains("antigravity")
        || lower.contains("gemini")
        || crate::catalog::words(&lower).iter().any(google_word)
        || !runs_model_id(CODEX_SECURITY, &lower)
}

/// Whether pill-router's `model` is one Codex Security may never run. On a
/// pooled router, where Antigravity's broker serves open-weight models
/// (`gpt-oss-*`) too, Codex Security runs OpenAI's own alone:
/// - one Antigravity's broker leases ([`PillRouterWire::AntigravityGrant`],
///   even where it is served over another wire besides, as a custom router
///   may alias a Gemini model behind an OpenAI-looking id), or one
///   pill-router lists for Antigravity;
/// - one whose id or any alias is blocked ([`blocked_for_codex_security`]);
/// - one whose id is not of OpenAI's family
///   ([`crate::catalog::model_family`] `codex`): GLM, `gpt-oss-*` and a
///   router's own names among them, though an API provider of OpenAI's
///   wire serves those to Codex Security ([`runs_family`]).
pub fn pill_router_model_blocked_for_codex_security(model: &PillRouterModel) -> bool {
    model.wires.contains(&PillRouterWire::AntigravityGrant)
        || model.harnesses.iter().any(|h| harness_id(h) == "antigravity")
        || std::iter::once(&model.id).chain(&model.aliases).any(|id| blocked_for_codex_security(id))
        || crate::catalog::model_family(&model.id) != Some("codex")
}

/// Why Codex Security may not run `model`, where it may not
/// ([`blocked_for_codex_security`]): in words a member reads.
pub fn codex_security_refusal(model: &str) -> Option<String> {
    blocked_for_codex_security(model).then(|| {
        format!("Codex Security runs OpenAI models alone and never Antigravity or Gemini ones (an Antigravity account it reaches would be banned): choose an OpenAI model such as GPT for `{}`", model.trim())
    })
}

/// What `harness` can be signed in with: an account harness's own, with the
/// wires an API provider must speak for it (Muse Code's OpenAI-compatible
/// one); else, for one that never reaches the gateway
/// ([`gateway_unreachable`]; none shipped now), nothing: it speaks no wire,
/// so no API provider fits it.
pub fn harness_kind(harness: &str) -> HarnessKind {
    let id = harness_id(harness);
    if let Some(kind) = ACCOUNT_HARNESSES.iter().copied().find(|k| k.harness == id) {
        return kind;
    }
    if gateway_unreachable(&id) {
        return HarnessKind { harness: "", account: None, wires: &[] };
    }
    HarnessKind { harness: "", account: None, wires: BOTH }
}

/// A harness's name as a person reads it, as written anywhere: `Claude` for
/// `claude-code`, `ChatGPT` for `codex`, `Muse` for `muse`, `Antigravity` for `agy`, `Codex Security` for
/// `codex-security`. One this build does not know is called what its
/// settings call it.
pub fn harness_display_name(harness: &str) -> String {
    match harness_id(harness).as_str() {
        "antigravity" => "Antigravity".into(),
        "claude-code" => "Claude".into(),
        "codex" => "ChatGPT".into(),
        CODEX_SECURITY => "Codex Security".into(),
        "opencode" => "OpenCode".into(),
        "pi" => "Pi".into(),
        "muse" => "Muse".into(),
        _ => harness.trim().to_owned(),
    }
}

/// Why a harness cannot run in a cloud sandbox: the hub's `places.targets`
/// and a sandbox server's refusal of its turn say it in the same words
/// ([`sandbox_unfit_text`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxUnfitReason {
    /// It runs only on a sign-in kept on a computer: one that never reaches
    /// Pill ([`gateway_unreachable`]: none shipped now), or one whose
    /// settings never route it through Pill and that has no account Pill
    /// can sign in (a custom harness on a sign-in of its own). Nothing Pill
    /// connects changes that.
    LocalSignInOnly,
    /// An account harness ([`harness_kind`]: Claude Code, Codex, Codex
    /// Security, Antigravity, Muse Code, OpenCode) with no sign-in from Pill.
    NeedsPillAccount,
    /// One that can be routed through Pill but is on a sign-in kept on a
    /// computer now.
    NeedsGatewayRoute,
}

impl SandboxUnfitReason {
    /// Why `harness` cannot run in a cloud sandbox, by whether its settings
    /// route it through Pill (`reaches`) and whether it is on an account
    /// with no sign-in from Pill (`needs_account`): one that never reaches
    /// Pill ([`gateway_unreachable`]), or whose settings never route it
    /// there and that has no account kind, runs only where it is signed in.
    pub fn of(harness: &str, reaches: bool, needs_account: bool) -> SandboxUnfitReason {
        let account_kind = harness_kind(harness).account.is_some();
        if gateway_unreachable(harness) || (!reaches && !account_kind) {
            SandboxUnfitReason::LocalSignInOnly
        } else if needs_account {
            SandboxUnfitReason::NeedsPillAccount
        } else {
            SandboxUnfitReason::NeedsGatewayRoute
        }
    }
}

/// Why `harness` cannot run in a cloud sandbox, in the member's words.
pub fn sandbox_unfit_text(harness: &str, reason: SandboxUnfitReason) -> String {
    let name = harness_display_name(harness);
    match reason {
        SandboxUnfitReason::LocalSignInOnly => {
            format!("{name} can't run in a cloud sandbox because it uses a sign-in on your computer. Run this thread on a computer where {name} is signed in.")
        }
        SandboxUnfitReason::NeedsPillAccount => {
            format!("{name} can't run in a cloud sandbox without a Pill sign-in. Sign it in under Settings → Harnesses, connect an API provider or pill-router, or run this thread on a computer where it's signed in.")
        }
        SandboxUnfitReason::NeedsGatewayRoute => {
            format!("{name} can't run in a cloud sandbox because it uses a sign-in on your computer. Run this thread on a computer where it's signed in, or connect it to an API provider or pill-router.")
        }
    }
}

/// Whether an account's provider is the provider `id` (`claude`, `codex`,
/// `google-antigravity`), by the names older rows use
/// too.
pub fn provider_is(provider: &str, id: &str) -> bool {
    let canon = |p: &str| match squash(p).as_str() {
        "claude" | "anthropic" => "claude".to_owned(),
        "codex" | "openai" | "chatgpt" => "codex".to_owned(),
        "googleantigravity" | "antigravity" => "google-antigravity".to_owned(),
        "muse" | "musecode" | "meta" => "muse".to_owned(),
        "opencode" | "opencodego" | "opencodezen" => "opencode".to_owned(),
        other => other.to_owned(),
    };
    canon(provider) == canon(id)
}

/// The one sign-in of a provider: one leased from a grant broker
/// ([`Account::leased`]) first, as the hub runs its turns on that; else the
/// first made, where an older record holds more than one.
pub fn sign_in_of<'a>(accounts: &'a [Account], provider: &str) -> Option<&'a Account> {
    accounts
        .iter()
        .filter(|a| a.kind == AccountKind::SignIn && !a.serves.own_turns() && provider_is(&a.provider, provider))
        .min_by(|a, b| b.leased.cmp(&a.leased).then(a.created_rev.cmp(&b.created_rev)).then(a.name.cmp(&b.name)))
}

/// Whether a sign-in runs only the models its own subscription serves it:
/// a Codex sign-in (a ChatGPT account), whose plan decides which of
/// OpenAI's models Codex may run on it. Its backend refuses any other (`The
/// 'x' model is not supported when using Codex with a ChatGPT account`)
/// though an OpenAI API key, or a router, serves it, so a harness on it is
/// never given one only those serve. Other sign-ins are not held to it.
pub fn sign_in_scopes_models(account: &Account) -> bool {
    account.kind == AccountKind::SignIn && provider_is(&account.provider, "codex")
}

/// Whether `harness` runs on a sign-in of its own at the hub
/// ([`EffectiveAuth::Account`] naming one) that is known not to serve `row`.
///
/// The sign-in is entitled to `row` where its provider never refused it
/// there ([`crate::catalog::CatalogModel::refused`]) and it serves `row`
/// (the row links it, or it serves the row's name), serves it under one of
/// the harness's own names for it, or, a sign-in whose plan decides what
/// it runs ([`sign_in_scopes_models`]), hides it from its pickers
/// ([`crate::catalog::Discovery::hidden`], while its catalog does not list
/// it switched off). Not entitled, the harness is barred from `row` where:
/// - pill-router alone made the row ([`crate::rows::Model::from_pill_router`]);
/// - pill-router, connected and on, routes it ([`pill_router_model`]) while
///   no account of the gateway's that is on serves it;
/// - the sign-in's subscription listed its models
///   ([`crate::catalog::Discovery::ok`]) and no harness has a name for the
///   row (a member who wants it there names it for the harness, or adds it
///   to the sign-in); or
/// - the sign-in serves only what its subscription serves it
///   ([`sign_in_scopes_models`]: a Codex ChatGPT account), and its provider
///   refused it there, or its subscription listed its models while another
///   account serves it (one that only lists it, off, says nothing of the
///   plan; one pill-router carries is barred above).
///
/// Then the harness would send it straight to its provider on that sign-in
/// and be refused there, whatever names it has for it. A harness that keeps
/// its own sign-in on its node, or has none at the hub, is never held to
/// it. The record (what may run a model), the hub (which harness a job on a
/// model goes to) and the client's picker (`offOwnSignIn`) all ask this
/// one.
///
/// A multi-source harness is not off it while another of its sources offers
/// it, one switched off too: a turn or a job there is refused naming what is
/// switched off. Whether the account alone would run it is
/// [`own_sign_in_bars`]'s to say.
pub fn off_own_sign_in(harness: &str, row: &crate::rows::Model, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    if chosen_sources(harness, routing).is_some() {
        // Several sources: the model runs on another of them that offers
        // it, whatever the harness's own account would say of it.
        let linked = |a: &str| row.accounts.iter().any(|n| n == a);
        let keys = active_source_keys(harness, routing, accounts);
        if !keys.iter().any(|key| key == SOURCE_ACCOUNT) {
            return false;
        }
        if keys.iter().filter(|key| *key != SOURCE_ACCOUNT).any(|key| source_offers(harness, key, &row.name, &linked, routing, accounts, pill_router) == Some(true)) {
            return false;
        }
    }
    own_sign_in_bars(harness, row, routing, accounts, pill_router)
}

/// [`off_own_sign_in`] of the sign-in alone, whatever other sources a
/// multi-source harness has beside it.
pub fn own_sign_in_bars(harness: &str, row: &crate::rows::Model, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    let serves_model = |account: &Account| row.accounts.contains(&account.name) || account.models.contains_key(&row.name);
    let Some(name) = harness_auth(harness, routing, accounts).account().map(str::to_owned) else { return false };
    let Some(own) = accounts.iter().find(|a| a.name == name && a.kind == AccountKind::SignIn) else { return false };
    let scoped = sign_in_scopes_models(own);
    let entry = own.catalog.models.get(&row.name);
    let refused = entry.is_some_and(|m| m.refused.is_some());
    if scoped && refused {
        return true;
    }
    let hidden: &[String] = own.catalog.discovery.as_ref().map(|d| d.hidden.as_slice()).unwrap_or_default();
    // Only a sign-in whose plan decides what it runs (Codex) serves what it
    // hides from its pickers: another's hidden models (Muse Code's image
    // models) are never chat models of its own.
    let hidden_counts = scoped && entry.is_none_or(|m| m.refused.is_none() && m.enabled);
    let id = harness_id(harness);
    let own_names = row.names.harnesses.iter().filter(|n| harness_id(&n.harness) == id).map(|n| n.name.trim()).filter(|n| !n.is_empty());
    let mut names = std::iter::once(row.name.as_str()).chain(own_names);
    let entitled = !refused
        && (serves_model(own) || names.any(|n| own.models.contains_key(n) || own.models.values().any(|there| there.trim() == n) || (hidden_counts && hidden.iter().any(|h| h == n))));
    if entitled {
        return false;
    }
    let listed = own.catalog.discovery.as_ref().is_some_and(|d| d.ok);
    // An account that serves only a member's own turns (`Serves::OwnTurns`)
    // never counts: the record's lists leave it out, the hub's hold it, and
    // both must read the same.
    let served_elsewhere = accounts.iter().any(|a| a.name != own.name && a.state != AccountState::Off && !a.serves.own_turns() && serves_model(a));
    let routed = pill_router.filter(|pr| pr.enabled).is_some_and(|pr| pill_router_model(pr, &row.name).is_some());
    if row.from_pill_router || (routed && !served_elsewhere) {
        return true;
    }
    if listed && row.names.harnesses.is_empty() {
        return true;
    }
    scoped && listed && served_elsewhere
}

/// The wire an API provider speaks: its own, or its format's for a key
/// account kept from before API providers were.
pub fn wire_of(account: &Account) -> Option<ApiWire> {
    match &account.api {
        Some(api) => Some(api.wire),
        None => ApiWire::of_format(&account.format),
    }
}

/// Whether an API provider can serve `harness`: a key account speaking a
/// wire the harness speaks, and never one Codex Security may not run on
/// ([`account_blocked_for_codex_security`]) for Codex Security, so a
/// Google, Gemini or Antigravity provider is never its auth.
pub fn provider_fits(account: &Account, harness: &str) -> bool {
    account.kind == AccountKind::Key
        && wire_of(account).is_some_and(|w| harness_kind(harness).wires.contains(&w))
        && !(is_codex_security(harness) && account_blocked_for_codex_security(account))
}

/// Whether an account (a sign-in, an API provider, a lease) may be
/// Antigravity's, Google's or Gemini's: by its provider, its name, the
/// wire or format it speaks, where it is reached, or being leased from
/// pill-router's grant broker (Antigravity's account alone is). Codex
/// Security never runs on one: the owner's anti-ban rule, read alike by the
/// record's and the app's lists ([`provider_fits`]) and the hub's refusals.
pub fn account_blocked_for_codex_security(account: &Account) -> bool {
    let lower = |s: &str| s.trim().to_ascii_lowercase();
    let (name, provider, address) = (lower(&account.name), lower(&account.provider), lower(&account.address));
    provider_is(&account.provider, "google-antigravity")
        || provider_is(&account.provider, "google")
        || provider_is(&account.provider, "gemini")
        || name.contains("antigravity")
        || provider.contains("antigravity")
        || provider.contains("gemini")
        || name.eq_ignore_ascii_case(PILL_ROUTER_GATEWAY_ANTIGRAVITY)
        || lower(&account.format) == "gemini"
        || account.api.as_ref().is_some_and(|p| p.wire == ApiWire::Gemini)
        || address.contains("googleapis.com")
        || address.contains("generativelanguage")
        || account.leased
}

/// A harness's auth as it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum EffectiveAuth {
    /// Its own account: the account's name, or none while it is to be
    /// signed in.
    Account {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
    },
    /// An API provider, by its account's name; none where the one chosen
    /// is gone.
    Api {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
    },
    /// The workspace's pill-router, as the member chose. Whether it is
    /// connected and on is the workspace's ([`pill_router_refusal`]), read
    /// where a turn starts: this never says it falls back to anything else.
    PillRouter,
    /// Nothing yet.
    NotSetUp,
}

impl EffectiveAuth {
    /// The API provider it runs on, where it runs on one.
    pub fn api(&self) -> Option<&str> {
        match self {
            EffectiveAuth::Api { provider } => provider.as_deref(),
            _ => None,
        }
    }

    /// The account it runs on, where it runs on its own.
    pub fn account(&self) -> Option<&str> {
        match self {
            EffectiveAuth::Account { account } => account.as_deref(),
            _ => None,
        }
    }
}

/// How `harness` is signed in: as the member chose; else its own account
/// where it has one signed in; else the first API provider (by name) that
/// names it among its harnesses and can serve it, one that is on before one
/// a member switched off (named only where every one is, so a turn is
/// refused with why rather than run on the node's own sign-in); else not
/// at all.
pub fn harness_auth(harness: &str, routing: &Routing, accounts: &[Account]) -> EffectiveAuth {
    if let Some(sources) = chosen_sources(harness, routing) {
        // A multi-source harness's several sources: its first active one
        // stands for it wherever one auth is asked for (its own account,
        // then pill-router, then its providers in order). A turn picks
        // among them all ([`resolve_turn_auth`]). None left (each provider
        // gone): on API with none, its turns refused with why.
        return explicit_sources(harness, sources, accounts).into_iter().next().unwrap_or(EffectiveAuth::Api { provider: None });
    }
    single_harness_auth(harness, routing, accounts)
}

/// [`harness_auth`] as `routing.harnesses` alone has it: the one auth of a
/// harness with no several sources chosen ([`Routing::harness_sources`]).
fn single_harness_auth(harness: &str, routing: &Routing, accounts: &[Account]) -> EffectiveAuth {
    let id = harness_id(harness);
    let kind = harness_kind(&id);
    let chosen = routing.harnesses.iter().find(|(h, _)| harness_id(h) == id).map(|(_, auth)| auth);
    let own = || kind.account.and_then(|p| sign_in_of(accounts, p)).map(|a| a.name.clone());
    match chosen {
        Some(HarnessAuth { mode: AuthMode::Account, .. }) if kind.account.is_some() => return EffectiveAuth::Account { account: own() },
        // Its own sign-in, which the node keeps, chosen by the member over
        // an API provider that names it among its harnesses.
        Some(HarnessAuth { mode: AuthMode::Account, .. }) if !api_only(&id) => return EffectiveAuth::NotSetUp,
        Some(HarnessAuth { mode: AuthMode::Api, provider }) => {
            let found = provider.as_deref().and_then(|name| accounts.iter().find(|a| a.name == name && provider_fits(a, &id)));
            return EffectiveAuth::Api { provider: found.map(|a| a.name.clone()) };
        }
        // Chosen by the member: pill-router whatever else is signed in,
        // never its own account or an API provider in its stead.
        Some(HarnessAuth { mode: AuthMode::PillRouter, .. }) => return EffectiveAuth::PillRouter,
        _ => {}
    }
    if let Some(account) = own() {
        return EffectiveAuth::Account { account: Some(account) };
    }
    let mut named: Vec<&Account> = accounts
        .iter()
        .filter(|a| a.api.as_ref().is_some_and(|api| api.harnesses.iter().any(|h| harness_id(h) == id)) && provider_fits(a, &id))
        .collect();
    named.sort_by(|a, b| (a.state == AccountState::Off).cmp(&(b.state == AccountState::Off)).then_with(|| a.name.cmp(&b.name)));
    match named.first() {
        Some(a) => EffectiveAuth::Api { provider: Some(a.name.clone()) },
        None => EffectiveAuth::NotSetUp,
    }
}

/// Harnesses that run on API providers alone (Pi): with none set up,
/// nothing runs in them. Every other harness with no account at the hub
/// (Muse Code, OpenCode, one a member added) keeps a sign-in of its own on
/// the node, which is what it runs on.
pub const API_ONLY_HARNESSES: &[&str] = &["pi"];

/// Whether `harness` runs on API providers alone.
pub fn api_only(harness: &str) -> bool {
    API_ONLY_HARNESSES.contains(&harness_id(harness).as_str())
}

/// Whether `harness` runs on a sign-in of its own that the node keeps, which
/// the hub holds no account of (Muse Code, one a member added): it is not
/// an account harness, not one that runs on API providers alone, and not
/// put on an API provider.
pub fn keeps_own_sign_in(harness: &str, routing: &Routing, accounts: &[Account]) -> bool {
    let id = harness_id(harness);
    harness_kind(&id).account.is_none() && !api_only(&id) && !matches!(harness_auth(&id, routing, accounts), EffectiveAuth::Api { .. } | EffectiveAuth::PillRouter)
}

/// Whether `harness` has something to run on, as the hub has it: the
/// account or API provider its auth names, there and not switched off; or,
/// where it names none, the sign-in its node keeps (a harness with an
/// account of its own that has none at the hub yet, and one that keeps its
/// own sign-in). A harness on API with no provider it can run on, one that
/// runs on API providers alone with none set up ([`API_ONLY_HARNESSES`]),
/// and one whose account or provider is switched off have nothing: no model
/// runs in them. On pill-router, whether pill-router is connected and on is
/// the workspace's: read with it ([`auth_ready_with`]); here, with none
/// given, a harness on pill-router has nothing to run on.
pub fn auth_ready(harness: &str, routing: &Routing, accounts: &[Account]) -> bool {
    auth_ready_with(harness, routing, accounts, None)
}

/// [`auth_ready`], with the workspace's pill-router: a harness on it, any
/// harness, is ready while it is connected and on. Antigravity runs on an
/// account leased from it, every other harness through the gateway on the
/// models it routes; whether it routes one a harness may run is the
/// model's to say ([`pill_router_serves`]). Not connected (`None`) or
/// switched off, a harness on it has nothing to run on, and never falls
/// back to anything else.
pub fn auth_ready_with(harness: &str, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    let id = harness_id(harness);
    if let Some(sources) = chosen_sources(&id, routing) {
        // Several sources: ready while any one of them is.
        return explicit_sources(&id, sources, accounts).iter().any(|auth| source_ready(&id, auth, accounts, pill_router));
    }
    source_ready(&id, &harness_auth(&id, routing, accounts), accounts, pill_router)
}

/// Whether one auth of the harness `id` has something to run on
/// ([`auth_ready_with`]).
fn source_ready(id: &str, auth: &EffectiveAuth, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    let on = |name: &str| accounts.iter().any(|a| a.name == name && a.state != AccountState::Off);
    match auth {
        EffectiveAuth::Account { account: Some(account) } => on(account),
        EffectiveAuth::Api { provider: Some(provider) } => on(provider),
        EffectiveAuth::Api { provider: None } => false,
        EffectiveAuth::PillRouter => pill_router.is_some_and(|pr| pr.enabled) && pill_router_unreachable(id).is_none(),
        EffectiveAuth::Account { account: None } | EffectiveAuth::NotSetUp => !api_only(id),
    }
}

/// Whether `harness` may run a model of `family` ([`crate::catalog::model_family`])
/// that no harness has a name for: a maker's own harness (Claude Code,
/// Codex, Antigravity, Muse Code) runs no other maker's family, so a shared
/// router that serves Claude, GPT and Gemini side by side never puts Claude
/// in Muse Code, GPT in Claude Code or Gemini in Codex. A harness of no
/// maker's (OpenCode, Pi, one a member added) runs every family, and a
/// model of no maker's family runs anywhere. A name a harness gives a model
/// ([`crate::rows::ModelNames`]) is the member's word, and always wins.
///
/// Codex Security runs OpenAI's (Codex's) family alone, like Codex, though
/// it is not the family's maker harness ([`crate::catalog::VENDOR_FAMILIES`]
/// keeps Codex alone, so a GPT job is never put in Codex Security for being
/// GPT). Which of its models are Antigravity's or Gemini's in disguise is
/// [`blocked_for_codex_security`]'s to say.
pub fn runs_family(harness: &str, family: Option<&str>) -> bool {
    let Some(family) = family else { return true };
    let id = harness_id(harness);
    if id == CODEX_SECURITY {
        return family == "codex";
    }
    match crate::catalog::vendor_of_harness(&id) {
        Some(own) => own == family,
        None => true,
    }
}

/// [`runs_family`] for a model by its id or name.
pub fn runs_model_id(harness: &str, id: &str) -> bool {
    runs_family(harness, crate::catalog::model_family(id))
}

/// The maker's family of a model row ([`crate::catalog::model_family`]): by
/// its name or a provider's name for it ([`crate::rows::Model::family`]),
/// else by the id an account the gateway may use (not one held for a
/// member's own turns) serves it as, or lists it as in its catalog. The one
/// answer the record, the hub and the turns it starts all read.
pub fn family_of(row: &crate::rows::Model, accounts: &[Account]) -> Option<&'static str> {
    row.family().or_else(|| {
        accounts.iter().filter(|a| !a.serves.own_turns()).find_map(|a| {
            let served = a.models.get(&row.name).map(|id| id.trim()).filter(|id| !id.is_empty());
            let listed = a.catalog.models.get(&row.name).map(|m| m.id.trim()).filter(|id| !id.is_empty());
            served.or(listed).and_then(crate::catalog::model_family)
        })
    })
}

/// Whether `harness` may run the model `row` by what it is: where harnesses
/// have names for it, only those ([`crate::rows::ModelNames`], the member's
/// word); else any but another maker's harness ([`runs_family`], with
/// [`family_of`] over `accounts`). Which accounts serve it, and whether the
/// harness is set up, are the caller's to ask besides.
pub fn model_runs_in(row: &crate::rows::Model, harness: &str, accounts: &[Account]) -> bool {
    let id = harness_id(harness);
    if !row.names.harnesses.is_empty() {
        return row.names.harnesses.iter().any(|n| harness_id(&n.harness) == id);
    }
    runs_family(&id, family_of(row, accounts))
}

/// Whether `harness` may run `model`, which an API provider serves as
/// `id`: by its row where `models` has one ([`model_runs_in`]), else by its
/// name, then by `id` ([`runs_family`]). What a turn on that provider is
/// told it may run, and what the gateway sends to it from that harness.
///
/// An AI Lab harness ([`AI_LAB_HARNESSES`]) runs on it only what the
/// harness itself lists ([`harness_native_allows`]), where its list bounds
/// it there ([`native_bound_applies`]).
pub fn provider_model_runs_in(harness: &str, model: &str, id: &str, models: &[crate::rows::Model], accounts: &[Account]) -> bool {
    provider_model_fits(harness, model, id, models, accounts)
        && (!native_bound_applies(harness, &EffectiveAuth::Api { provider: None }) || harness_native_allows(harness, model, Some(id), models, accounts))
}

/// [`provider_model_runs_in`] but for the harness's own list: by the
/// model's row, or its maker's family. Muse Code on a provider runs any
/// maker's ([`api_provider_grants`]), but where harnesses have names for the
/// model, only one of those. A caller that asks of many models works the
/// list out once ([`harness_native_models`], [`native_allows_in`]).
pub fn provider_model_fits(harness: &str, model: &str, id: &str, models: &[crate::rows::Model], accounts: &[Account]) -> bool {
    match models.iter().find(|row| row.name == model) {
        Some(row) if !row.names.harnesses.is_empty() => model_runs_in(row, harness, accounts),
        _ if harness_id(harness) == "muse" => true,
        Some(row) => model_runs_in(row, harness, accounts),
        None => runs_family(harness, crate::catalog::model_family(model).or_else(|| crate::catalog::model_family(id))),
    }
}

/// The harnesses, of `harnesses`, whose auth is the API provider `name`:
/// a multi-source harness's among its several ([`effective_sources`]).
pub fn served_by(name: &str, harnesses: &[String], routing: &Routing, accounts: &[Account]) -> Vec<String> {
    let mut out: Vec<String> = harnesses
        .iter()
        .filter(|h| effective_sources(h, routing, accounts).iter().any(|auth| auth.api() == Some(name)))
        .map(|h| harness_id(h))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Whether an account can take new work at `now`, and if not why and until
/// when: switched off, needing a sign-in, limited, or a window used up.
pub fn room(account: &Account, now: Millis) -> (bool, Option<String>, Option<Millis>) {
    match account.state {
        AccountState::Off => return (false, Some("switched off".into()), None),
        AccountState::SignIn => return (false, Some(account.cause.clone().unwrap_or_else(|| "needs signing in".into())), None),
        AccountState::Limited if account.until.is_none_or(|u| u > now) => {
            return (false, Some(account.cause.clone().unwrap_or_else(|| "rate-limited".into())), account.until);
        }
        _ => {}
    }
    let mut out: Option<Millis> = None;
    for window in &account.windows {
        if window.read_at.is_none() || window.resets_at.is_some_and(|r| r <= now) {
            continue;
        }
        if window.used >= 1.0 {
            out = Some(match (out, window.resets_at) {
                (Some(a), Some(b)) => a.max(b),
                (a, b) => a.or(b).unwrap_or(now),
            });
            if window.resets_at.is_none() {
                return (false, Some(format!("its {} limit is used up", window.name)), None);
            }
        }
    }
    match out {
        Some(until) => (false, Some("its usage limit is used up".into()), Some(until)),
        None => (true, None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::{Reach, Serves};

    /// Speeds read by any name a provider uses, put in order once; any
    /// other word is passed over, and none known is no list (not
    /// `["standard"]`).
    #[test]
    fn known_speeds_are_canonical_in_order_once() {
        assert_eq!(known_speeds(["priority", "default", "Fast", "turbo", " ultrafast ", "flex"]), ["flex", "standard", "fast", "ultrafast"]);
        assert_eq!(known_speeds(["standard"]), ["standard"]);
        assert!(known_speeds([]).is_empty());
        assert!(known_speeds(["turbo", ""]).is_empty());
        assert_eq!(crate::catalog::normalize_speed("PRIORITY"), Some("fast"));
        assert_eq!(crate::catalog::normalize_speed("default"), Some("standard"));
        assert_eq!(crate::catalog::normalize_speed("ultra fast"), None);
    }

    /// A pick never runs faster than chosen, nor faster than `standard`
    /// where the model's speeds are not known; `standard` is no pick.
    #[test]
    fn a_speed_is_clamped_down_never_up_and_unknown_is_standard() {
        let three = known_speeds(["standard", "fast", "ultrafast"]);
        let two = known_speeds(["standard", "fast"]);
        let one = known_speeds(["standard"]);
        let flexible = known_speeds(["flex", "standard", "fast"]);
        assert_eq!(clamp_speed(None, &three), None);
        assert_eq!(clamp_speed(Some("standard"), &three), None);
        assert_eq!(clamp_speed(Some("default"), &three), None);
        assert_eq!(clamp_speed(Some("ultrafast"), &three).as_deref(), Some("ultrafast"));
        assert_eq!(clamp_speed(Some("fast"), &three).as_deref(), Some("fast"));
        assert_eq!(clamp_speed(Some("priority"), &two).as_deref(), Some("fast"));
        assert_eq!(clamp_speed(Some("ultrafast"), &two).as_deref(), Some("fast"), "down to the fastest offered below");
        assert_eq!(clamp_speed(Some("ultrafast"), &one), None);
        assert_eq!(clamp_speed(Some("fast"), &one), None);
        assert_eq!(clamp_speed(Some("fast"), &[]), None, "unknown speeds fail safe to standard");
        assert_eq!(clamp_speed(Some("ultrafast"), &[]), None);
        // And what a harness can send, by any of its names.
        for (harness, takes) in [("codex", &["flex", "standard", "fast", "ultrafast"][..]), ("Codex Security", &["flex", "standard", "fast", "ultrafast"]), ("Claude Code", &["standard", "fast"]), ("opencode", &["standard"]), ("pi", &["standard"])] {
            let said: Vec<&str> = crate::catalog::SPEED_ORDER.iter().copied().filter(|s| harness_takes_speed(harness, s)).collect();
            assert_eq!(said, takes, "{harness}");
        }
        assert_eq!(clamp_speed(Some("turbo"), &three), None);
        assert_eq!(clamp_speed(Some("flex"), &flexible).as_deref(), Some("flex"));
        assert_eq!(clamp_speed(Some("flex"), &two), None, "flex not offered runs at standard");
        assert_eq!(clamp_speed(Some("fast"), &known_speeds(["flex"])), None, "never down past standard to flex");
    }

    /// A direct Claude account's fast-mode models by id, as zeron-harness's
    /// Claude Code catalog toggles `fastMode`; every other model none.
    #[test]
    fn claudes_fast_mode_family_speeds() {
        use crate::catalog::family_speeds;
        for id in ["claude-fable-5-2", "claude-opus-5-5", "anthropic/claude-opus-5.5", "claude-opus-4-8", "claude-opus-4-7-20260101", "claude-opus-5-5[1m]"] {
            assert_eq!(family_speeds(id), ["standard", "fast"], "{id}");
        }
        for id in ["claude-sonnet-5-5", "claude-fable-5-1", "claude-haiku-4-5", "gpt-6.3-astra", "gemini-4-neon", ""] {
            assert!(family_speeds(id).is_empty(), "{id}");
        }
    }

    /// A router model's speeds and default speed are additive: an older
    /// hub's row reads with none, and none are written where none are said.
    #[test]
    fn a_router_models_speeds_are_additive() {
        let bare: PillRouterModel = serde_json::from_value(serde_json::json!({ "id": "gpt-6-sol" })).unwrap();
        assert!(bare.speeds.is_empty() && bare.default_speed.is_none());
        let said = serde_json::to_value(&bare).unwrap();
        assert!(said.get("speeds").is_none() && said.get("default_speed").is_none());
    }
    use crate::Revision;

    /// Every provider of a shipped harness's own account has one, by any
    /// name older rows give it; a provider pill ships no harness of (a
    /// custom or retired one, an API provider) has none.
    #[test]
    fn a_provider_has_an_account_harness_by_any_of_its_names() {
        for provider in ["claude", "anthropic", "codex", "openai", "ChatGPT", "google-antigravity", "antigravity", "muse", "Muse Code", "meta", "opencode", "opencode-go", "OpenCode Zen"] {
            assert!(has_account_harness(provider), "{provider}");
        }
        for provider in ["google-gemini-cli", "gemini-cli", "openrouter", "acme", "pi", ""] {
            assert!(!has_account_harness(provider), "{provider}");
        }
    }

    /// Every harness that runs a system job bare keeps a standby for one,
    /// and only those: by any name the hub knows it by.
    #[test]
    fn every_bare_harness_and_only_one_keeps_a_standby() {
        for name in ["claude-code", "Claude Code", "codex", "opencode", "OpenCode", "pi", "antigravity", "agy", "mock"] {
            assert!(runs_bare(name) && keeps_bare_standby(name), "{name}");
        }
        for name in ["muse", "Muse Code", "cursor", "grok", "devin", "hermes", "fx", "acp.gemini", ""] {
            assert!(!runs_bare(name) && !keeps_bare_standby(name), "{name}");
        }
    }

    /// The names Claude Code, Codex and Muse Code go by on screen, and that
    /// both those and the ones before them are read as the same ids, which
    /// never changed.
    #[test]
    fn a_harness_is_read_by_its_name_on_screen_and_by_the_one_before_it() {
        for (id, name, written) in [
            ("claude-code", "Claude", ["Claude", "Claude Code", "claude_code", "claude-code"]),
            ("codex", "ChatGPT", ["ChatGPT", " chatgpt ", "Codex", "Codex CLI"]),
            ("muse", "Muse", ["Muse", "Muse Code", "muse-code", "muse"]),
            (CODEX_SECURITY, "Codex Security", ["Codex Security", "codex-security", "codex_security", "codexsecurity"]),
        ] {
            assert_eq!(harness_display_name(id), name);
            for written in written {
                assert_eq!((harness_id(written).as_str(), harness_display_name(written).as_str()), (id, name), "{written}");
            }
            // What is shown is itself read as the id.
            assert_eq!(harness_id(&harness_display_name(id)), id);
        }
        assert_eq!(harness_id("ChatGPT@0.180.0"), "codex");
        for harness in ["muse", CODEX_SECURITY] {
            let why = bare_refusal(harness).unwrap();
            assert!(why.contains("Choose Claude, ChatGPT, OpenCode, Pi or Antigravity"), "{why}");
        }
    }

    #[test]
    fn a_harness_unfit_for_a_sandbox_is_told_why_in_one_set_of_words() {
        assert_eq!(
            (harness_display_name("agy"), harness_display_name("Muse Code"), harness_display_name("claude"), harness_display_name(" hermes ")),
            ("Antigravity".to_owned(), "Muse".to_owned(), "Claude".to_owned(), "hermes".to_owned())
        );
        assert_eq!((harness_display_name("codex-security"), harness_display_name("Codex Security")), ("Codex Security".to_owned(), "Codex Security".to_owned()));
        // A harness that never reaches Pill runs only where it is signed in,
        // whatever its settings say: none is shipped now.
        for harness in PILL_ROUTER_UNREACHABLE {
            assert_eq!(SandboxUnfitReason::of(harness, true, true), SandboxUnfitReason::LocalSignInOnly, "{harness}");
        }
        // Muse Code reaches the gateway and signs in to an account Pill keeps:
        // told what Codex is.
        assert!(!gateway_unreachable("muse") && harness_kind("muse").account == Some("muse"));
        assert_eq!(SandboxUnfitReason::of("muse", true, true), SandboxUnfitReason::NeedsPillAccount);
        assert_eq!(SandboxUnfitReason::of("Muse Code", false, true), SandboxUnfitReason::NeedsPillAccount);
        assert_eq!(SandboxUnfitReason::of("muse", true, false), SandboxUnfitReason::NeedsGatewayRoute);
        assert_eq!(SandboxUnfitReason::of("muse", false, false), SandboxUnfitReason::NeedsGatewayRoute, "an account harness can be routed through Pill again");
        assert_eq!(SandboxUnfitReason::of("codex-security", true, true), SandboxUnfitReason::NeedsPillAccount);
        // A custom harness whose settings never route it through Pill: only where it is signed in.
        assert_eq!(SandboxUnfitReason::of("hermes", false, false), SandboxUnfitReason::LocalSignInOnly);
        assert_eq!(SandboxUnfitReason::of("hermes", false, true), SandboxUnfitReason::LocalSignInOnly);
        assert_eq!(SandboxUnfitReason::of("hermes", true, false), SandboxUnfitReason::NeedsGatewayRoute);
        // An account harness with no sign-in from Pill, its settings routed through Pill or not.
        assert_eq!(SandboxUnfitReason::of("codex", true, true), SandboxUnfitReason::NeedsPillAccount);
        assert_eq!(SandboxUnfitReason::of("Claude Code", false, true), SandboxUnfitReason::NeedsPillAccount);
        assert_eq!(SandboxUnfitReason::of("codex", false, false), SandboxUnfitReason::NeedsGatewayRoute);
        assert_eq!(
            sandbox_unfit_text("muse", SandboxUnfitReason::NeedsPillAccount),
            "Muse can't run in a cloud sandbox without a Pill sign-in. Sign it in under Settings → Harnesses, connect an API provider or pill-router, or run this thread on a computer where it's signed in."
        );
        assert_eq!(
            sandbox_unfit_text("codex-security", SandboxUnfitReason::NeedsPillAccount),
            "Codex Security can't run in a cloud sandbox without a Pill sign-in. Sign it in under Settings → Harnesses, connect an API provider or pill-router, or run this thread on a computer where it's signed in."
        );
        let custom = sandbox_unfit_text("hermes", SandboxUnfitReason::LocalSignInOnly);
        assert_eq!(custom, "hermes can't run in a cloud sandbox because it uses a sign-in on your computer. Run this thread on a computer where hermes is signed in.");
        assert!(!custom.contains("API provider") && !custom.contains("pill-router"), "{custom}");
        assert_eq!(
            sandbox_unfit_text("codex", SandboxUnfitReason::NeedsPillAccount),
            "ChatGPT can't run in a cloud sandbox without a Pill sign-in. Sign it in under Settings → Harnesses, connect an API provider or pill-router, or run this thread on a computer where it's signed in."
        );
        assert_eq!(
            sandbox_unfit_text("agy", SandboxUnfitReason::NeedsGatewayRoute),
            "Antigravity can't run in a cloud sandbox because it uses a sign-in on your computer. Run this thread on a computer where it's signed in, or connect it to an API provider or pill-router."
        );
        for reason in [SandboxUnfitReason::LocalSignInOnly, SandboxUnfitReason::NeedsPillAccount, SandboxUnfitReason::NeedsGatewayRoute] {
            let text = sandbox_unfit_text("claude-code", reason);
            assert!(!text.contains('`') && !text.contains("gateway") && text.contains("Pill") == (reason == SandboxUnfitReason::NeedsPillAccount), "{text}");
        }
    }

    /// m1: a row of Codex's model list is shown only where its visibility
    /// is left out or `list`, and it is not marked hidden: any other word
    /// hides it, on the hub's look and a node's alike.
    #[test]
    fn a_codex_model_is_hidden_unless_it_is_listed() {
        use serde_json::json;
        for shown in [json!({ "slug": "a" }), json!({ "slug": "a", "visibility": "list" }), json!({ "slug": "a", "visibility": "LIST", "is_hidden": false })] {
            assert!(!codex_model_hidden(&shown), "{shown}");
        }
        for hidden in [
            json!({ "slug": "a", "visibility": "hide" }),
            json!({ "slug": "a", "visibility": "hidden" }),
            json!({ "slug": "a", "visibility": "none" }),
            json!({ "slug": "a", "visibility": null }),
            json!({ "slug": "a", "visibility": "" }),
            json!({ "slug": "a", "visibility": 1 }),
            json!({ "slug": "a", "is_hidden": true }),
            json!({ "slug": "a", "visibility": "list", "hidden": true }),
        ] {
            assert!(codex_model_hidden(&hidden), "{hidden}");
        }
    }

    #[test]
    fn muse_codex_and_claude_code_list_their_models_from_a_node_by_any_name() {
        for harness in ["muse", "Muse Code", "musecode", " MUSE ", "codex", "Codex CLI", "claude-code", "Claude Code", "claude"] {
            assert!(discovers_models_on_nodes(harness), "{harness}");
        }
        for harness in ["antigravity", "agy", "codex-security", "opencode", "pi", "museum", ""] {
            assert!(!discovers_models_on_nodes(harness), "{harness}");
        }
    }

    fn account(name: &str, kind: AccountKind, provider: &str, format: &str, api: Option<ApiProvider>, rev: u64) -> Account {
        Account {
            name: name.into(),
            provider: provider.into(),
            kind,
            plan: String::new(),
            format: format.into(),
            address: "https://api.example".into(),
            credential: format!("account:{name}"),
            key_in: None,
            models: [("m".to_owned(), "m".to_owned())].into(),
            state: AccountState::Ok,
            cause: None,
            until: None,
            locks: Vec::new(),
            windows: Vec::new(),
            billed_by_use: kind == AccountKind::Key,
            saved_resets: Vec::new(),
            warm_up: false,
            serves: Serves::Any,
            reach: Reach::everywhere(),
            api,
            catalog: Default::default(),
            leased: false,
            rev: Revision(rev),
            created_rev: Revision(rev),
        }
    }

    fn provider(wire: ApiWire, harnesses: &[&str]) -> Option<ApiProvider> {
        Some(ApiProvider { preset: ApiPreset::Custom, label: "Mine".into(), wire, harnesses: harnesses.iter().map(|h| (*h).to_owned()).collect(), tested: None })
    }

    /// A Google, Gemini or Antigravity API provider never fits Codex
    /// Security, by any of the anti-ban rule's tells, while an OpenAI one
    /// does, and Codex itself is not held to the rule.
    #[test]
    fn a_blocked_provider_never_fits_codex_security() {
        let openai = account("Mine", AccountKind::Key, "openai", "openai", provider(ApiWire::OpenaiCompatible, &[]), 1);
        assert!(!account_blocked_for_codex_security(&openai));
        assert!(provider_fits(&openai, "codex-security") && provider_fits(&openai, "Codex Security") && provider_fits(&openai, "codex"));
        let mut google_host = openai.clone();
        google_host.address = "https://generativelanguage.googleapis.com/v1beta/openai".into();
        let mut named = openai.clone();
        named.name = "My Antigravity".into();
        let mut gemini_provider = openai.clone();
        gemini_provider.provider = "gemini".into();
        let mut google = openai.clone();
        google.provider = "google".into();
        let mut leased = openai.clone();
        leased.leased = true;
        let mut gemini_format = openai.clone();
        gemini_format.format = "Gemini".into();
        for blocked in [google_host, named, gemini_provider, google, leased, gemini_format] {
            assert!(account_blocked_for_codex_security(&blocked), "{blocked:?}");
            assert!(!provider_fits(&blocked, "codex-security"), "{blocked:?}");
            assert!(!provider_fits(&blocked, "codex_security"), "{blocked:?}");
            assert!(provider_fits(&blocked, "codex"), "Codex is not held to it: {blocked:?}");
        }
    }
    /// A sign-in leased from a grant broker is the provider's sign-in, over
    /// one signed in at the hub before it: Antigravity runs on it, and is
    /// ready with no credential held. Put on an API provider, the provider
    /// wins as ever.
    #[test]
    fn a_leased_sign_in_is_antigravitys_account_and_is_ready() {
        let mut own = account("google-antigravity", AccountKind::SignIn, "google-antigravity", "gemini", None, 1);
        own.state = AccountState::SignIn;
        let mut leased = account("pill-router-antigravity", AccountKind::SignIn, "google-antigravity", "gemini", None, 9);
        leased.credential.clear();
        leased.leased = true;
        let routing = Routing::default();
        assert_eq!(harness_auth("antigravity", &routing, std::slice::from_ref(&leased)), EffectiveAuth::Account { account: Some("pill-router-antigravity".into()) });
        let both = vec![own.clone(), leased.clone()];
        assert_eq!(sign_in_of(&both, "google-antigravity").map(|a| a.name.as_str()), Some("pill-router-antigravity"));
        assert!(auth_ready("antigravity", &routing, &both));
        // The hub's own switched off: the lease is still what Antigravity runs on, and is ready.
        let mut own_off = own.clone();
        own_off.state = AccountState::Off;
        assert!(!auth_ready("antigravity", &routing, std::slice::from_ref(&own_off)));
        assert!(auth_ready("antigravity", &routing, &[own_off, leased.clone()]));
        let mut account_mode = Routing::default();
        account_mode.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert_eq!(harness_auth("agy", &account_mode, &both).account(), Some("pill-router-antigravity"));
        // Switched off by the member: nothing to run on.
        let mut off = leased.clone();
        off.state = AccountState::Off;
        assert!(!auth_ready("antigravity", &routing, &[off]));
        // On a Gemini API provider: the provider, never the lease.
        let gemini = account("router-gemini", AccountKind::Key, "api-custom", "gemini", provider(ApiWire::Gemini, &["antigravity"]), 3);
        let mut on_api = Routing::default();
        on_api.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("router-gemini".into()) });
        assert_eq!(harness_auth("antigravity", &on_api, &[leased, gemini]), EffectiveAuth::Api { provider: Some("router-gemini".into()) });
    }

    #[test]
    fn a_pill_router_address_is_https_or_near_and_made_plain() {
        for (given, plain) in [
            ("https://router.example.com", "https://router.example.com"),
            (" https://router.example.com/base/ ", "https://router.example.com/base"),
            ("HTTPS://Router.Example:8443/", "https://Router.Example:8443"),
            ("http://127.0.0.1:8317/", "http://127.0.0.1:8317"),
            ("http://localhost:8317", "http://localhost:8317"),
            ("http://router.localhost", "http://router.localhost"),
            ("http://[::1]:8317", "http://[::1]:8317"),
            ("http://10.0.0.5:8317", "http://10.0.0.5:8317"),
            ("http://172.16.4.2", "http://172.16.4.2"),
            ("http://192.168.1.2/", "http://192.168.1.2"),
            ("http://[fd12:3456::1]:8317", "http://[fd12:3456::1]:8317"),
            ("http://100.64.0.1:8317", "http://100.64.0.1:8317"),
            ("http://100.127.255.254", "http://100.127.255.254"),
            ("http://box.tail1234.ts.net:8317", "http://box.tail1234.ts.net:8317"),
            ("http://router.tail", "http://router.tail"),
        ] {
            assert_eq!(check_pill_router_url(given).as_deref(), Ok(plain), "{given}");
        }
        for bad in [
            "",
            "   ",
            "router.example.com",
            "127.0.0.1:8317",
            "ftp://router.example.com",
            "ws://127.0.0.1:8317",
            "http://router.example.com",
            "http://8.8.8.8",
            "http://100.128.0.1",
            "http://172.32.0.1",
            "http://[2001:db8::1]",
            "https://user:pw@router.example.com",
            "http://token@127.0.0.1:8317",
            "https://router.example.com/?key=v",
            "https://router.example.com#frag",
            "https://router .example.com",
            "https://router.example.com/a\nb",
            "https://router.example.com\t/x",
            "https://",
            "https:///path",
            "https://:8443",
            "https://router.example.com:",
            "https://router.example.com:0",
            "https://router.example.com:65536",
            "https://router.example.com:84a3",
            "https://[::1",
            "https://[not-ipv6]:80",
            "https://[::1]x",
            "https://::1",
            "not a url",
            "https://.",
            "https://-",
            "http://.tail",
            "http://.localhost",
            "https://a..b",
            "https://router.example.",
            "http://router..tail",
        ] {
            assert!(check_pill_router_url(bad).is_err(), "{bad:?}");
        }
        // A query or fragment (a key put in one) is never said back.
        for given in ["https://router.example.com/?key=sk-s3cr3t", "http://router.example.com/#sk-s3cr3t", "https://router .example/?key=sk-s3cr3t"] {
            let why = check_pill_router_url(given).unwrap_err();
            assert!(!why.contains("sk-s3cr3t") && !why.contains("key="), "{given}: {why}");
        }
        // Why, in words, never more than a short part of what was given.
        let why = check_pill_router_url("http://router.example.com").unwrap_err();
        assert!(why.contains("use https://"), "{why}");
        // At most 2048 characters; refused, said back short.
        let longest = format!("https://router.example/{}", "a".repeat(PILL_ROUTER_URL_MOST - "https://router.example/".len()));
        assert_eq!(check_pill_router_url(&longest).map(|u| u.len()), Ok(PILL_ROUTER_URL_MOST));
        assert!(check_pill_router_url(&format!("{longest}a")).unwrap_err().contains("longer than 2048"));
        assert!(check_pill_router_url(&format!("http://{}", "a".repeat(4000))).unwrap_err().len() < 400);
        // A user name or password is never said back, not even in part:
        // nor where a malformed address puts its `@` after a `/`.
        for given in [
            "https://user:s3cr3t@router.example",
            "http://admin:s3cr3t@127.0.0.1:8317/v1",
            "https://s3cr3t@router.example/path?x=1",
            " https://user:s3cr3t@:8443 ",
            "ftp://user:s3cr3t@router.example",
            "https:/user:s3cr3t@h",
            "https:///user:s3cr3t@h",
            "https://router.example/user:s3cr3t@h",
            "user:s3cr3t@router.example",
        ] {
            let why = check_pill_router_url(given).unwrap_err();
            assert!(!why.contains("s3cr3t") && !why.contains("user:") && !why.contains("admin"), "{given}: {why}");
            assert!(why.contains("user name or password"), "{given}: {why}");
        }
    }

    /// A workspace and routing written before pill-router read as they did,
    /// and write as they did: nothing named `pill_router` appears.
    #[test]
    fn records_from_before_pill_router_read_and_write_as_before() {
        let old = serde_json::json!({ "name": "A workspace", "rev": 1, "created_rev": 1, "routing": { "harnesses": { "claude-code": { "mode": "account" }, "opencode": { "mode": "api", "provider": "Mine" } } } });
        let workspace: crate::rows::Workspace = serde_json::from_value(old).unwrap();
        assert_eq!(workspace.pill_router, None);
        assert_eq!(workspace.routing.harnesses["claude-code"], HarnessAuth { mode: AuthMode::Account, provider: None });
        assert_eq!(workspace.routing.harnesses["opencode"], HarnessAuth { mode: AuthMode::Api, provider: Some("Mine".into()) });
        let written = serde_json::to_value(&workspace).unwrap();
        assert!(written.get("pill_router").is_none(), "{written}");
        assert!(!written.to_string().contains("pill_router"), "{written}");
        // Connected: written and read back whole; its lists left out when empty.
        let mut connected = workspace.clone();
        connected.pill_router = Some(PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: true, status: None, models: BTreeMap::new() });
        connected.routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        let written = serde_json::to_value(&connected).unwrap();
        assert_eq!(written["pill_router"], serde_json::json!({ "url": "http://127.0.0.1:8317", "enabled": true, "has_key": true }));
        assert_eq!(written["routing"]["harnesses"]["antigravity"], serde_json::json!({ "mode": "pill_router" }));
        let back: crate::rows::Workspace = serde_json::from_value(written).unwrap();
        assert_eq!(back, connected);
        // A connection with only its address: on, no key, nothing synced.
        let bare: PillRouter = serde_json::from_value(serde_json::json!({ "url": "https://router.example" })).unwrap();
        assert!(bare.enabled && !bare.has_key && bare.status.is_none() && bare.models.is_empty());
        // A model with only its id: available and on.
        let model: PillRouterModel = serde_json::from_value(serde_json::json!({ "id": "gemini-4-neon", "wires": ["antigravity_grant", "openai_chat"] })).unwrap();
        assert!(model.available && model.enabled && !model.http_tools_supported);
        assert_eq!(model.wires, vec![PillRouterWire::AntigravityGrant, PillRouterWire::OpenaiChat]);
        assert_eq!(serde_json::to_value(EffectiveAuth::PillRouter).unwrap(), serde_json::json!({ "mode": "pill_router" }));
        // An update with nothing in it reads as its default: looked at again.
        let read: crate::command::PillRouterUpdate = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(read, crate::command::PillRouterUpdate::default());
        assert!(read.verify);
    }

    /// A harness put on pill-router is on pill-router whatever else is
    /// signed in or set up: never its own account or an API provider. One
    /// left on its account or an API provider is as it was.
    #[test]
    fn a_harness_on_pill_router_never_falls_back() {
        let own = account("Claude", AccountKind::SignIn, "claude", "messages", None, 1);
        let mine = account("mine", AccountKind::Key, "api-custom", "messages", provider(ApiWire::Anthropic, &["claude-code", "opencode", "muse"]), 2);
        let accounts = vec![own, mine];
        let mut routing = Routing::default();
        for harness in ["claude-code", "codex", "antigravity", "opencode", "pi", "muse"] {
            routing.harnesses.insert(harness.into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        }
        for harness in ["claude-code", "Claude Code", "codex", "agy", "opencode", "pi", "muse"] {
            assert_eq!(harness_auth(harness, &routing, &accounts), EffectiveAuth::PillRouter, "{harness}");
            // Ready while pill-router is connected and on, every harness
            // alike; with none given, or switched off, none is.
            assert!(!auth_ready(harness, &routing, &accounts), "{harness}");
            let mut pr = PillRouter { url: "https://router.example".into(), enabled: true, has_key: false, status: None, models: BTreeMap::new() };
            // Muse Code reaches it too, over OpenAI's Responses API.
            assert!(auth_ready_with(harness, &routing, &accounts, Some(&pr)), "{harness}");
            pr.enabled = false;
            assert!(!auth_ready_with(harness, &routing, &accounts, Some(&pr)), "{harness}");
            assert!(!auth_ready_with(harness, &routing, &accounts, None), "{harness}");
            assert_eq!(harness_auth(harness, &routing, &accounts).account(), None);
            assert_eq!(harness_auth(harness, &routing, &accounts).api(), None);
        }
        // Muse Code is an account harness now: it keeps no node sign-in the
        // hub stands for no account of, on pill-router or not.
        assert!(!keeps_own_sign_in("muse", &routing, &accounts));
        assert!(served_by("mine", &["claude-code".into(), "opencode".into()], &routing, &accounts).is_empty());
        // Left on its account or an API provider: as before.
        let mut before = Routing::default();
        before.harnesses.insert("opencode".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("mine".into()) });
        assert_eq!(harness_auth("claude-code", &before, &accounts), EffectiveAuth::Account { account: Some("Claude".into()) });
        assert_eq!(harness_auth("opencode", &before, &accounts), EffectiveAuth::Api { provider: Some("mine".into()) });
        assert!(!keeps_own_sign_in("muse", &Routing::default(), &[]));
        assert!(auth_ready("muse", &Routing::default(), &[]), "with no hub account, the one its node keeps");
        // Why a turn on it is refused, by how it stands.
        assert!(pill_router_refusal(None).is_some_and(|why| why.contains("not connected")));
        let mut pr = PillRouter { url: "https://router.example".into(), enabled: false, has_key: false, status: None, models: BTreeMap::new() };
        assert_eq!(pill_router_refusal(Some(&pr)).as_deref(), Some("pill-router is switched off: turn it on in Settings → Harnesses"));
        pr.enabled = true;
        assert_eq!(pill_router_refusal(Some(&pr)), None);
    }

    fn routed(id: &str, wires: &[PillRouterWire], harnesses: &[&str]) -> PillRouterModel {
        PillRouterModel {
            id: id.into(),
            aliases: Vec::new(),
            wires: wires.to_vec(),
            harnesses: harnesses.iter().map(|h| (*h).to_owned()).collect(),
            available: true,
            http_tools_supported: true,
            enabled: true,
            efforts: Vec::new(),
            speeds: Vec::new(),
            default_speed: None,
            input: None,
            tier_kinds: Vec::new(),
        }
    }

    /// Codex Security (`@openai/codex-security`): its own harness by every
    /// name, on Codex's ChatGPT sign-in or an OpenAI-compatible provider,
    /// never a bare system job, running OpenAI's family alone.
    #[test]
    fn codex_security_is_its_own_harness_on_codex_s_sign_in() {
        for given in ["codex-security", "codex_security", "codexsecurity", "Codex Security", " CODEX-SECURITY ", "codex-security@0.13.0"] {
            assert_eq!(harness_id(given), CODEX_SECURITY, "{given}");
            assert!(is_codex_security(given), "{given}");
        }
        for other in ["codex", "Codex", "codex-cli", "security", "codex-security-extra", "antigravity", ""] {
            assert!(!is_codex_security(other), "{other}");
        }
        assert_eq!(harness_id("codex"), "codex", "Codex stays Codex");

        let kind = harness_kind("Codex Security");
        assert_eq!((kind.harness, kind.account, kind.wires), (CODEX_SECURITY, Some("codex"), &[ApiWire::OpenaiCompatible][..]));
        assert!(ACCOUNT_HARNESSES.iter().any(|k| k.harness == CODEX_SECURITY && k.account == Some("codex") && k.wires == [ApiWire::OpenaiCompatible]));
        assert!(!kind.wires.contains(&ApiWire::Gemini) && !kind.wires.contains(&ApiWire::Anthropic));

        // Never a system job, and no bare standby kept for one.
        for given in ["codex-security", "codex_security", "codexsecurity"] {
            assert!(!runs_bare(given), "{given}");
            assert!(!keeps_bare_standby(given), "{given}");
            assert!(bare_refusal(given).is_some_and(|why| why.contains("never given system jobs") && !why.contains("cannot turn off")), "{given}");
        }
        assert!(runs_bare("codex"), "Codex itself still runs them");

        // OpenAI's family alone; a model of no maker's family by its name.
        assert!(runs_family(CODEX_SECURITY, Some("codex")));
        for family in ["gemini", "claude", "muse", "google"] {
            assert!(!runs_family("codex_security", Some(family)), "{family}");
        }
        assert!(runs_family(CODEX_SECURITY, None));
        for id in ["gpt-6-sol", "gpt-6.3-astra", "openai/gpt-6-luna", "o4-mini", "gpt-5.2-codex"] {
            assert!(runs_model_id(CODEX_SECURITY, id), "{id}");
        }
        for id in ["gemini-4-neon", "claude-opus-5-5", "muse-spark-1.3", "google/gemini-3.1-pro"] {
            assert!(!runs_model_id(CODEX_SECURITY, id), "{id}");
        }
        // Not the family's maker harness: a GPT job is Codex's, never put
        // in Codex Security for being GPT.
        assert_eq!(crate::catalog::vendor_of_harness(CODEX_SECURITY), None);
        assert_eq!(crate::catalog::vendor_of_harness("codex"), Some("codex"));
        for given in [CODEX_SECURITY, "codex_security", "Codex Security", "codexsecurity"] {
            assert_eq!(crate::catalog::harness_model_source(given), crate::catalog::ModelSource::Discovered, "{given}");
        }

        // Codex's whole effort ladder, `ultra` and `persistent` among it,
        // where the model offers it.
        assert!(runs_model_id(CODEX_SECURITY, "gpt-6.3-astra"));
        assert_eq!(crate::catalog::family_efforts("gpt-6.3-astra"), ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"]);
    }

    /// The owner's anti-ban rule at the record: Codex Security never runs a
    /// model that is Antigravity's, Google's or Gemini's, by any name, nor
    /// another maker's; and never one pill-router serves on Antigravity's
    /// leased account, whatever harnesses it names for it.
    #[test]
    fn codex_security_never_runs_an_antigravity_google_or_gemini_model() {
        use PillRouterWire::*;
        for blocked in [
            "gemini-4-neon",
            "Gemini-4-Hydrogen",
            "router/gemini-4-neon",
            "google/gemini-3.1-pro",
            "google/gemma-4",
            "google/house-model",
            "google-antigravity/gpt-6-sol",
            "antigravity",
            "antigravity/test",
            "my-antigravity-gpt",
            "agy",
            "agy-fast",
            "agy/gpt-6-sol",
            "router/agy/pro",
            "claude-opus-5-5",
            "anthropic/house-large",
            "muse-spark-1.3",
            // Review 1: any separator, and Gemini anywhere in a word.
            "agy:gpt-6-sol",
            "agy_gpt-6-sol",
            "gpt-6-sol@agy",
            "AGY.gpt-6-sol",
            "google:gemma-4",
            "google.gemma-4",
            "google_house",
            "gemma-4",
            "gemma3-27b",
            "gemini4",
            "mygemini-pro",
            "GPT-Gemini-Bridge",
        ] {
            assert!(blocked_for_codex_security(blocked), "{blocked}");
            assert!(codex_security_refusal(blocked).is_some_and(|why| why.contains("never Antigravity or Gemini")), "{blocked}");
        }
        for allowed in ["gpt-6-sol", "gpt-6.3-astra", "openai/gpt-6-luna", "o3", "gpt-5.2-codex", "glm-5", "gpt-oss-120b", "agyle-model", "googly", "gemmaker-1", "my-agyle/gpt-6-sol"] {
            assert!(!blocked_for_codex_security(allowed), "{allowed}");
            assert_eq!(codex_security_refusal(allowed), None, "{allowed}");
        }

        let gpt = routed("gpt-6-sol", &[OpenaiResponses, OpenaiChat], &[]);
        let chat_only = routed("gpt-6-luna", &[OpenaiChat], &[]);
        // A Gemini model aliased behind an OpenAI-looking id, leased by the
        // broker and served over Responses besides.
        let leased = routed("gpt-house", &[OpenaiResponses, AntigravityGrant], &[CODEX_SECURITY]);
        let mut aliased = routed("house-large", &[OpenaiResponses], &[CODEX_SECURITY]);
        aliased.aliases = vec!["google/gemini-3.1-pro".into()];
        let named_gemini = routed("gemini-4-neon", &[OpenaiResponses], &["codex-security", "opencode"]);
        let claude = routed("claude-opus-5-5", &[Anthropic, OpenaiResponses], &[]);

        assert!(pill_router_model_runs_in(CODEX_SECURITY, &gpt) && gpt.speaks_with("Codex Security"));
        assert_eq!(gpt.format_for(CODEX_SECURITY), Some("responses"));
        assert!(!chat_only.speaks_with(CODEX_SECURITY), "the Responses API alone");
        assert_eq!(chat_only.format_for(CODEX_SECURITY), None);
        for m in [&leased, &aliased, &named_gemini, &claude] {
            assert!(pill_router_model_blocked_for_codex_security(m), "{}", m.id);
            assert!(!pill_router_model_runs_in(CODEX_SECURITY, m), "{}", m.id);
            assert!(!m.speaks_with(CODEX_SECURITY), "{}", m.id);
            assert_eq!(m.format_for("codex_security"), None, "{}", m.id);
        }
        assert!(!pill_router_model_blocked_for_codex_security(&gpt));
        // Listed for Antigravity on pill-router: blocked, whatever its wires.
        let for_agy = routed("gpt-6-sol-agy-pool", &[OpenaiResponses], &["agy", "codex-security"]);
        assert!(pill_router_model_blocked_for_codex_security(&for_agy) && !pill_router_model_runs_in(CODEX_SECURITY, &for_agy));
        // Hive's P2-2 ruling: on pooled pill-router, OpenAI's own family
        // alone. Open weights (`gpt-oss-*`, which Antigravity's broker
        // serves) and other labs' models are blocked there, though an API
        // provider of OpenAI's wire still serves them to Codex Security.
        for open in ["gpt-oss-120b", "glm-5", "kimi-k3", "house-model"] {
            let m = routed(open, &[OpenaiResponses], &[]);
            assert!(pill_router_model_blocked_for_codex_security(&m), "{open}");
            assert!(!pill_router_model_runs_in(CODEX_SECURITY, &m) && !m.speaks_with(CODEX_SECURITY), "{open}");
            assert!(!blocked_for_codex_security(open), "{open} by name, at an API provider");
            assert!(runs_model_id(CODEX_SECURITY, open), "{open} at an API provider");
            assert!(pill_router_model_runs_in("codex", &m) && m.speaks_with("codex"), "{open}: Codex keeps it");
        }
        assert!(runs_family(CODEX_SECURITY, None));
        // Codex itself keeps what it had: the gate is Codex Security's alone.
        assert!(pill_router_model_runs_in("codex", &gpt) && named_gemini.speaks_with("opencode"));

        let mut pr = PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: BTreeMap::new() };
        for m in [gpt.clone(), chat_only.clone(), leased.clone(), aliased.clone(), named_gemini.clone(), claude.clone()] {
            pr.models.insert(m.id.clone(), m);
        }
        assert!(pill_router_serves(Some(&pr), "gpt-6-sol", CODEX_SECURITY));
        for model in ["gpt-6-luna", "gpt-house", "house-large", "gemini-4-neon", "claude-opus-5-5"] {
            assert!(!pill_router_serves(Some(&pr), model, CODEX_SECURITY), "{model}");
            assert!(pill_router_refuses(CODEX_SECURITY, model, Some(&pr)), "{model}");
        }
        // Never a grant: the maker's-family gate is never lifted for it.
        let routing = Routing::default();
        assert!(!pill_router_grants(CODEX_SECURITY, "gpt-house", &routing, &[], Some(&pr)));
    }

    /// Which harness pill-router serves which model to: the harnesses it
    /// names for one, else any but another maker's; only while it is
    /// connected and on, and the member left the model on. Never judged by
    /// whether the model is available this minute.
    #[test]
    fn pill_router_serves_a_model_to_the_harnesses_it_runs_in() {
        use PillRouterWire::*;
        let mut claude = routed("claude-opus-5-5", &[Anthropic, OpenaiChat], &[]);
        let named = routed("glm-5", &[OpenaiChat], &["opencode", "Pi"]);
        let gpt = routed("gpt-6-sol", &[OpenaiResponses, OpenaiChat], &[]);
        claude.aliases = vec!["opus".into()];
        let mut pr = PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: BTreeMap::new() };
        for m in [claude.clone(), named.clone(), gpt.clone()] {
            pr.models.insert(m.id.clone(), m);
        }
        // By family where it names no harness.
        assert!(pill_router_model_runs_in("claude-code", &claude) && pill_router_model_runs_in("opencode", &claude));
        assert!(!pill_router_model_runs_in("codex", &claude) && !pill_router_model_runs_in("muse", &claude));
        assert!(pill_router_model_runs_in("Codex", &gpt) && !pill_router_model_runs_in("claude-code", &gpt));
        // Only those it names, where it names some.
        assert!(pill_router_model_runs_in("opencode", &named) && pill_router_model_runs_in("pi", &named));
        assert!(!pill_router_model_runs_in("claude-code", &named));
        // Leased by the grant broker: Antigravity's whatever its maker or the
        // harnesses it is listed for; never without the leased wire.
        let leased_claude = routed("claude-opus-5-5", &[Anthropic, AntigravityGrant], &[]);
        assert!(pill_router_model_runs_in("antigravity", &leased_claude) && pill_router_model_runs_in("agy", &routed("glm-5", &[OpenaiChat, AntigravityGrant], &["opencode"])));
        assert!(!pill_router_model_runs_in("antigravity", &claude), "not leased: by family, never Antigravity's");
        assert!(pill_router_serves(Some(&pr), "claude-opus-5-5", "claude-code"));
        assert!(pill_router_serves(Some(&pr), "claude-opus-5-5", "Claude Code"));
        assert!(!pill_router_serves(Some(&pr), "opus", "Claude Code"), "by its canonical id alone, as its views and rows go");
        assert!(!pill_router_serves(Some(&pr), "claude-opus-5-5", "codex"));
        assert!(!pill_router_serves(Some(&pr), "not-routed", "opencode"));
        // Out of quota for now: still served.
        pr.models.get_mut("gpt-6-sol").unwrap().available = false;
        assert!(pill_router_serves(Some(&pr), "gpt-6-sol", "codex"));
        // Turned off by the member, pill-router switched off, or none: not.
        pr.models.get_mut("gpt-6-sol").unwrap().enabled = false;
        assert!(!pill_router_serves(Some(&pr), "gpt-6-sol", "codex"));
        pr.enabled = false;
        assert!(!pill_router_serves(Some(&pr), "claude-opus-5-5", "claude-code"));
        assert!(!pill_router_serves(None, "claude-opus-5-5", "claude-code"));
        // The format a harness speaks to each, and which harness speaks it.
        assert_eq!(claude.format(), Some("messages"));
        assert_eq!(gpt.format(), Some("responses"));
        assert_eq!(named.format(), Some("chat"));
        assert_eq!(routed("gemini-4-neon", &[AntigravityGrant], &[]).format(), None);
        assert!(claude.speaks_with("claude-code") && claude.speaks_with("opencode") && !gpt.speaks_with("claude-code"));
        assert!(gpt.speaks_with("codex") && !routed("c", &[Anthropic], &[]).speaks_with("codex"));
        // Codex and Muse Code send the Responses API alone, Claude Code the
        // Messages API alone; OpenCode and Pi any; Antigravity none.
        assert!(!named.speaks_with("codex") && !named.speaks_with("claude-code") && named.speaks_with("opencode") && named.speaks_with("pi"));
        assert!(!claude.speaks_with("muse") && !claude.speaks_with("Muse Code") && !named.speaks_with("muse") && !claude.speaks_with("antigravity"));
        assert!(gpt.speaks_with("muse") && gpt.speaks_with("Muse Code"));
        assert!(!pill_router_serves(Some(&pr), "glm-5", "codex"));
        // The format each harness sends one in: its own wire where the model
        // is served in several.
        let both = routed("gpt-6-sol", &[Anthropic, OpenaiResponses], &[]);
        assert_eq!((both.format(), both.format_for("codex"), both.format_for("claude-code"), both.format_for("opencode")), (Some("messages"), Some("responses"), Some("messages"), Some("messages")));
        assert_eq!((named.format_for("pi"), named.format_for("codex"), claude.format_for("muse")), (Some("chat"), None, None));
        // Muse Code sends the Responses API alone, even for a model served
        // in the Messages API besides.
        assert_eq!((both.format_for("muse"), gpt.format_for("Muse Code"), named.format_for("muse")), (Some("responses"), Some("responses"), None));
        assert!(PILL_ROUTER_UNREACHABLE.is_empty());
        assert!(pill_router_unreachable("Muse Code").is_none() && pill_router_unreachable("opencode").is_none());
        let mut routing = Routing::default();
        for (h, mode) in [("opencode", AuthMode::PillRouter), ("antigravity", AuthMode::PillRouter), ("muse", AuthMode::PillRouter), ("Claude Code", AuthMode::PillRouter), ("codex", AuthMode::Account)] {
            routing.harnesses.insert(h.into(), HarnessAuth { mode, provider: None });
        }
        assert_eq!(pill_router_gateway_harnesses(&routing), ["claude-code", "muse", "opencode"]);
        // pill-router's view names are never an account's.
        for name in PILL_ROUTER_GATEWAY_ACCOUNTS.iter().chain([&PILL_ROUTER_GATEWAY_ANTIGRAVITY]) {
            assert!(pill_router_view_name(name), "{name}");
        }
        assert!(!PILL_ROUTER_GATEWAY_ACCOUNTS.contains(&PILL_ROUTER_GATEWAY_ANTIGRAVITY), "Antigravity's view takes no request");
        assert!(pill_router_view_name(" PILL-ROUTER:mine") && !pill_router_view_name("pill-router-antigravity") && !pill_router_view_name("router"));
    }

    /// Antigravity reaches pill-router through its grant broker alone, never
    /// an HTTP wire: it runs only what is leased to it
    /// (`AntigravityGrant`), whatever maker's and whatever harnesses
    /// pill-router names for it, and nothing else, not a model of no maker's
    /// family nor one pill-router names Antigravity for without leasing it.
    #[test]
    fn antigravity_on_pill_router_runs_only_what_the_grant_broker_leases() {
        use PillRouterWire::*;
        let mut pr = PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: BTreeMap::new() };
        let models = [
            routed("glm-5", &[OpenaiChat], &[]),
            routed("deepseek-v3", &[OpenaiChat], &[]),
            routed("named-agy", &[OpenaiChat], &["antigravity"]),
            routed("gemini-4-neon", &[AntigravityGrant], &[]),
            routed("gpt-oss-120b-medium", &[AntigravityGrant], &[]),
            routed("claude-sonnet-4-6", &[AntigravityGrant], &["claude-code"]),
        ];
        for m in &models {
            pr.models.insert(m.id.clone(), m.clone());
        }
        // Not leased: never Antigravity's, of no maker's family or named for it.
        for id in ["glm-5", "deepseek-v3", "named-agy"] {
            assert!(!pill_router_model_runs_in("antigravity", &pr.models[id]), "{id}");
            assert!(!pill_router_serves(Some(&pr), id, "antigravity") && !pill_router_serves(Some(&pr), id, "agy"), "{id}");
        }
        // Leased: Antigravity's, a Google model or another maker's, whatever
        // harnesses it is listed for.
        for id in ["gemini-4-neon", "gpt-oss-120b-medium", "claude-sonnet-4-6"] {
            assert!(pill_router_model_runs_in("Antigravity", &pr.models[id]), "{id}");
            assert!(pill_router_serves(Some(&pr), id, "antigravity"), "{id}");
        }
        // Served only while pill-router and the model are on.
        pr.models.get_mut("gpt-oss-120b-medium").unwrap().enabled = false;
        assert!(!pill_router_serves(Some(&pr), "gpt-oss-120b-medium", "antigravity"));
        pr.enabled = false;
        assert!(!pill_router_serves(Some(&pr), "gemini-4-neon", "antigravity"));
        // The other harnesses are as they were: the leased wire is no HTTP one.
        assert!(!pill_router_serves(Some(&pr), "claude-sonnet-4-6", "claude-code"));
        pr.enabled = true;
        assert!(pill_router_serves(Some(&pr), "glm-5", "opencode") && !pill_router_serves(Some(&pr), "named-agy", "opencode"));
    }

    /// A model the grant broker leases once per effort is routed by its base
    /// name with its efforts beside it: Antigravity on pill-router is served
    /// `gemini-4-neon`, which a turn at any of its efforts names.
    #[test]
    fn antigravity_on_pill_router_is_served_a_base_model_with_its_efforts() {
        let mut pr = PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: BTreeMap::new() };
        let mut neon = routed("gemini-4-neon", &[PillRouterWire::AntigravityGrant], &["antigravity"]);
        neon.efforts = known_efforts(["low", "medium", "high"]);
        pr.models.insert(neon.id.clone(), neon);
        assert!(pill_router_serves(Some(&pr), "gemini-4-neon", "antigravity") && pill_router_serves(Some(&pr), "gemini-4-neon", "agy"));
        let mut routing = Routing::default();
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        assert!(pill_router_grants("antigravity", "gemini-4-neon", &routing, &[], Some(&pr)));
        assert!(!pill_router_refuses("antigravity", "gemini-4-neon", Some(&pr)));
        // Only by its base name: a slug is not a model pill-router routes.
        assert!(!pill_router_serves(Some(&pr), "gemini-4-neon-high", "antigravity"));
        // Read and written as before where it says no efforts.
        let bare: PillRouterModel = serde_json::from_value(serde_json::json!({ "id": "gemini-4-flash", "wires": ["antigravity_grant"] })).unwrap();
        assert!(bare.efforts.is_empty());
        assert!(serde_json::to_value(&bare).unwrap().get("efforts").is_none());
        let said = serde_json::to_value(&pr.models["gemini-4-neon"]).unwrap();
        assert_eq!(said["efforts"], serde_json::json!(["low", "medium", "high"]));
    }

    /// pill-router takes the leased account's place only once it is on,
    /// says it leases Antigravity's account, lists a model its broker leases
    /// and Antigravity is put on it; it claims Antigravity as soon as it is
    /// on with Antigravity put on it.
    #[test]
    fn pill_router_supersedes_the_leased_account_only_when_it_serves_antigravity() {
        let status = |broker: bool| PillRouterStatus { ok: true, antigravity_broker: broker, ..Default::default() };
        let mut pr = PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: true, status: Some(status(true)), models: BTreeMap::new() };
        pr.models.insert("gemini-4-neon".into(), routed("gemini-4-neon", &[PillRouterWire::AntigravityGrant], &[]));
        let mut routing = Routing::default();
        routing.harnesses.insert("agy".into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        assert!(pill_router_supersedes_leased(Some(&pr), &routing) && pill_router_claims_antigravity(Some(&pr), &routing));
        assert!(!pill_router_supersedes_leased(None, &routing) && !pill_router_claims_antigravity(None, &routing));
        // Antigravity on its own account: neither.
        let mut on_account = Routing::default();
        on_account.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert!(!pill_router_supersedes_leased(Some(&pr), &on_account) && !pill_router_claims_antigravity(Some(&pr), &on_account));
        assert!(!pill_router_supersedes_leased(Some(&pr), &Routing::default()));
        // No broker said, or no look yet: claimed, not superseded.
        for status in [Some(status(false)), None] {
            let pr = PillRouter { status, ..pr.clone() };
            assert!(!pill_router_supersedes_leased(Some(&pr), &routing) && pill_router_claims_antigravity(Some(&pr), &routing));
        }
        // No model its broker leases listed yet.
        let mut http_only = pr.clone();
        http_only.models = BTreeMap::from([("glm-5".to_owned(), routed("glm-5", &[PillRouterWire::OpenaiChat], &[]))]);
        assert!(!pill_router_supersedes_leased(Some(&http_only), &routing));
        // Switched off: neither.
        let off = PillRouter { enabled: false, ..pr.clone() };
        assert!(!pill_router_supersedes_leased(Some(&off), &routing) && !pill_router_claims_antigravity(Some(&off), &routing));
    }

    #[test]
    fn known_efforts_are_put_in_order_once_and_the_rest_passed_over() {
        assert_eq!(known_efforts(["High", "low", "turbo", " medium ", "low", "xhigh"]), ["low", "medium", "high", "xhigh"]);
        assert!(known_efforts([]).is_empty());
        assert!(known_efforts(["fast", ""]).is_empty());
    }

    /// The maker's-family gate is lifted for Antigravity on pill-router, for
    /// a model the grant broker leases it, and for nothing else: not on its
    /// own account or an API provider, not on a pill-router that does not
    /// lease the model or has synced none, and never for another harness.
    #[test]
    fn only_antigravity_on_pill_router_is_granted_a_leased_model_of_another_maker() {
        use PillRouterWire::*;
        let mut pr = PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: BTreeMap::new() };
        for m in [routed("gpt-oss-120b-medium", &[AntigravityGrant], &[]), routed("glm-5", &[OpenaiChat], &[]), routed("claude-opus-5-5", &[Anthropic, AntigravityGrant], &[])] {
            pr.models.insert(m.id.clone(), m);
        }
        let mut routing = Routing::default();
        for h in ["antigravity", "claude-code", "codex", "opencode"] {
            routing.harnesses.insert(h.into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        }
        assert!(pill_router_grants("antigravity", "gpt-oss-120b-medium", &routing, &[], Some(&pr)));
        assert!(pill_router_grants("agy", "claude-opus-5-5", &routing, &[], Some(&pr)));
        assert!(!pill_router_grants("antigravity", "glm-5", &routing, &[], Some(&pr)), "HTTP alone: not leased");
        assert!(!pill_router_grants("antigravity", "not-routed", &routing, &[], Some(&pr)));
        for h in ["claude-code", "codex", "opencode"] {
            assert!(!pill_router_grants(h, "gpt-oss-120b-medium", &routing, &[], Some(&pr)), "{h}");
            assert!(!pill_router_grants(h, "claude-opus-5-5", &routing, &[], Some(&pr)), "{h}");
        }
        // Synced nothing, switched off, or not connected: nothing is granted.
        let empty = PillRouter { models: BTreeMap::new(), ..pr.clone() };
        assert!(!pill_router_grants("antigravity", "gpt-oss-120b-medium", &routing, &[], Some(&empty)));
        assert!(!pill_router_grants("antigravity", "gpt-oss-120b-medium", &routing, &[], Some(&PillRouter { enabled: false, ..pr.clone() })));
        assert!(!pill_router_grants("antigravity", "gpt-oss-120b-medium", &routing, &[], None));
        // On its own account or an API provider: held to its family.
        for mode in [AuthMode::Account, AuthMode::Api] {
            routing.harnesses.insert("antigravity".into(), HarnessAuth { mode, provider: None });
            assert!(!pill_router_grants("antigravity", "gpt-oss-120b-medium", &routing, &[], Some(&pr)), "{mode:?}");
        }
    }

    fn tiered(id: &str, wires: &[PillRouterWire], harnesses: &[&str], kinds: &[&str]) -> PillRouterModel {
        PillRouterModel { tier_kinds: kinds.iter().map(|k| (*k).to_owned()).collect(), ..routed(id, wires, harnesses) }
    }

    fn router_of(models: Vec<PillRouterModel>) -> PillRouter {
        PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: models.into_iter().map(|m| (m.id.clone(), m)).collect() }
    }

    fn bare_row(name: &str) -> crate::rows::Model {
        serde_json::from_value(serde_json::json!({ "name": name, "efforts": [], "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap()
    }

    fn put_on(harness: &str, mode: AuthMode, provider: Option<&str>) -> Routing {
        let mut routing = Routing::default();
        routing.harnesses.insert(harness.into(), HarnessAuth { mode, provider: provider.map(str::to_owned) });
        routing
    }

    /// Muse Code on pill-router runs what pill-router names it for over the
    /// Responses API, whatever maker's, and nothing else: on its own account
    /// it is held to Meta's.
    #[test]
    fn muse_code_on_pill_router_runs_only_what_it_is_named_for_over_responses() {
        use PillRouterWire::*;
        let pr = router_of(vec![
            tiered("gpt-6-sol", &[OpenaiResponses, OpenaiChat], &["codex", "muse", "opencode"], &["subscription"]),
            tiered("gpt-6-chat", &[OpenaiChat], &["muse", "opencode"], &["subscription"]),
            tiered("glm-5.3", &[OpenaiResponses, OpenaiChat], &["opencode", "pi"], &["subscription"]),
            tiered("claude-opus-5-5", &[Anthropic, OpenaiResponses], &[], &["subscription"]),
            tiered("muse-spark-1.3", &[OpenaiResponses], &[], &["subscription"]),
        ]);
        let on = put_on("Muse Code", AuthMode::PillRouter, None);
        let runs = |model: &str, routing: &Routing| (pill_router_grants("muse", model, routing, &[], Some(&pr)), model_runs_in_on(&bare_row(model), "muse", routing, &[], Some(&pr)));
        assert_eq!(runs("gpt-6-sol", &on), (true, true), "named for it over Responses");
        assert_eq!(runs("gpt-6-chat", &on), (false, false), "chat completions alone");
        assert_eq!(runs("claude-opus-5-5", &on), (false, false), "named for none: by family");
        assert_eq!(runs("muse-spark-1.3", &on), (true, true), "named for none: Meta's own");
        assert!(!pill_router_grants("muse", "glm-5.3", &on, &[], Some(&pr)) && pill_router_refuses_for("muse", "glm-5.3", Some(&pr), &on), "never one it is not named for");
        // Its own account: held to its family, though pill-router is there.
        let own = put_on("muse", AuthMode::Account, None);
        assert_eq!(runs("gpt-6-sol", &own), (false, false));
        // Synced nothing: granted nothing, and refused (Antigravity's leased
        // account alone is left to run then).
        let empty = router_of(Vec::new());
        assert!(!pill_router_grants("muse", "gpt-6-sol", &on, &[], Some(&empty)) && pill_router_refuses_for("muse", "gpt-6-sol", Some(&empty), &on));
        // Another maker's harness stays held to its own, named or not.
        assert!(!pill_router_grants("codex", "gpt-6-sol", &put_on("codex", AuthMode::PillRouter, None), &[], Some(&pr)));
    }

    /// What pill-router serves Muse Code on an API key alone is off for it
    /// until it is turned on; on a subscription, on, and so is Meta's own
    /// however it is served. Every other harness goes by the member's
    /// switch, and so does Muse Code on a pill-router that says no model's
    /// tiers.
    #[test]
    fn muse_code_has_pill_routers_subscription_models_on_and_its_api_ones_off() {
        use PillRouterWire::*;
        let wires = [OpenaiResponses, OpenaiChat];
        let named = ["muse", "codex", "opencode"];
        let mut pr = router_of(vec![
            tiered("gpt-sub", &wires, &named, &["subscription"]),
            tiered("gpt-both", &wires, &named, &["api", "subscription"]),
            tiered("gpt-api", &wires, &named, &["api"]),
            tiered("gpt-unsaid", &wires, &named, &[]),
        ]);
        let on = |pr: &PillRouter, harness: &str, routing: &Routing| -> Vec<String> {
            let ids: Vec<String> = pr.models.keys().filter(|id| pill_router_serves_for(Some(pr), id, harness, routing)).cloned().collect();
            for id in pr.models.keys() {
                assert_eq!(ids.contains(id), harness_model_enabled(harness, SOURCE_PILL_ROUTER, id, routing, &[], Some(pr)), "{harness} {id}: one answer");
            }
            ids
        };
        let mut routing = put_on("muse", AuthMode::PillRouter, None);
        assert_eq!(on(&pr, "muse", &routing), ["gpt-both", "gpt-sub"]);
        for other in ["codex", "opencode"] {
            assert_eq!(on(&pr, other, &routing), ["gpt-api", "gpt-both", "gpt-sub", "gpt-unsaid"], "{other}");
        }
        // Its own word over the default, either way.
        let words = BTreeMap::from([("gpt-api".to_owned(), true), ("gpt-sub".to_owned(), false)]);
        routing.harness_models.insert("muse".into(), BTreeMap::from([(SOURCE_PILL_ROUTER.to_owned(), words)]));
        assert_eq!(on(&pr, "muse", &routing), ["gpt-api", "gpt-both"]);
        assert!(model_runs_in_on(&bare_row("gpt-api"), "muse", &routing, &[], Some(&pr)));
        routing.harness_models.clear();
        // Meta's own on an API key alone: on beside another maker's that is
        // off, until Muse Code or the member turns it off.
        let mut metas = router_of(vec![tiered("muse-spark-1.3", &wires, &named, &["api"]), tiered("gpt-6-mini", &wires, &named, &["api"]), tiered("glm-5.3", &wires, &named, &["api"]), tiered("gpt-6-sol", &wires, &named, &["subscription"])]);
        assert_eq!(on(&metas, "muse", &routing), ["gpt-6-sol", "muse-spark-1.3"]);
        routing.harness_models.insert("muse".into(), BTreeMap::from([(SOURCE_PILL_ROUTER.to_owned(), BTreeMap::from([("muse-spark-1.3".to_owned(), false)]))]));
        assert_eq!(on(&metas, "muse", &routing), ["gpt-6-sol"]);
        routing.harness_models.clear();
        metas.models.get_mut("muse-spark-1.3").unwrap().enabled = false;
        assert_eq!(on(&metas, "muse", &routing), ["gpt-6-sol"]);
        // The member's switch off there: off for all.
        pr.models.get_mut("gpt-sub").unwrap().enabled = false;
        assert_eq!(on(&pr, "muse", &routing), ["gpt-both"]);
        // No model's tiers said: the switch decides.
        for m in pr.models.values_mut() {
            m.tier_kinds.clear();
        }
        assert_eq!(on(&pr, "muse", &routing), ["gpt-api", "gpt-both", "gpt-unsaid"]);
    }

    /// Muse Code on an API provider runs whatever maker's models it serves,
    /// its own list bounding nothing there; the other makers' harnesses stay
    /// held to their family and their list.
    #[test]
    fn muse_code_on_an_api_provider_runs_any_makers_model_it_serves() {
        let mut router = account("router", AccountKind::Key, "api-custom", "responses", provider(ApiWire::OpenaiCompatible, &["muse", "codex"]), 1);
        router.models = ["gpt-6-sol", "anthropic/claude-opus-5.6", "glm-5.3"].iter().map(|m| ((*m).to_owned(), String::new())).collect();
        let accounts = [router];
        let on = put_on("muse", AuthMode::Api, Some("router"));
        let mut listed = bare_row("muse-spark-1.3");
        listed.from_harness = Some("muse".into());
        let models = [listed, bare_row("gpt-6-sol")];
        assert!(harness_native_models("muse", &models, &accounts).is_some(), "it lists Meta's");
        assert!(api_provider_grants("Muse Code", &on, &accounts));
        for model in ["gpt-6-sol", "anthropic/claude-opus-5.6", "glm-5.3"] {
            assert!(provider_model_runs_in("muse", model, "", &models, &accounts), "{model}");
            assert!(model_runs_in_on(&bare_row(model), "muse", &on, &accounts, None), "{model}");
        }
        assert!(!model_runs_in_on(&bare_row("gpt-6-luna"), "muse", &on, &accounts, None), "one it does not serve");
        // A provider that is gone, its own account, or another harness: none.
        assert!(!api_provider_grants("muse", &put_on("muse", AuthMode::Api, Some("gone")), &accounts));
        assert!(!api_provider_grants("muse", &put_on("muse", AuthMode::Account, None), &accounts));
        for other in ["codex", "claude-code", "antigravity", CODEX_SECURITY, "opencode"] {
            assert!(!api_provider_grants(other, &put_on(other, AuthMode::Api, Some("router")), &accounts), "{other}");
        }
        assert!(!provider_model_runs_in("codex", "anthropic/claude-opus-5.6", "", &models, &accounts));
        // Whose own list bounds it where.
        let api = EffectiveAuth::Api { provider: Some("router".into()) };
        let bound: Vec<(bool, bool)> = ["claude-code", "codex", CODEX_SECURITY, "antigravity", "Muse Code", "opencode"].iter().map(|h| (native_bound_applies(h, &api), native_bound_applies(h, &EffectiveAuth::PillRouter))).collect();
        assert_eq!(bound, [(true, true), (true, true), (true, true), (true, false), (false, false), (false, false)]);
    }

    /// OpenCode and Pi speak chat completions to a model whose every
    /// upstream does, and nothing else; the harnesses of one wire keep it.
    #[test]
    fn a_model_whose_upstreams_speak_chat_alone_is_sent_chat_completions() {
        use PillRouterWire::*;
        /// A model's upstreams: each one's kind and dialect.
        type Tiers<'a> = &'a [(&'a str, Option<&'a str>)];
        let all = [Anthropic, OpenaiResponses, OpenaiChat];
        let with = |wires: &[PillRouterWire], tiers: Option<Tiers<'_>>| PillRouterModel {
            input: tiers.map(|tiers| PillRouterInput {
                tiers: tiers.iter().map(|(kind, dialect)| PillRouterInputTier { kind: (*kind).into(), dialect: dialect.map(str::to_owned), ..Default::default() }).collect(),
                ..Default::default()
            }),
            ..routed("glm-5.3", wires, &[])
        };
        let chat = with(&all, Some(&[("api", Some("openai_chat")), ("API", Some("OpenAI_Chat"))]));
        assert!(chat.chat_only_upstream());
        assert_eq!(chat.format(), Some("chat"));
        for (harness, format) in [("opencode", "chat"), ("pi", "chat"), ("claude-code", "messages"), ("codex", "responses"), ("muse", "responses")] {
            assert_eq!(chat.format_for(harness), Some(format), "{harness}");
        }
        assert_eq!(PillRouterModel { id: "gpt-6-sol".into(), ..chat.clone() }.format_for(CODEX_SECURITY), Some("responses"));
        // Not served in chat completions: as its wires go.
        assert_eq!(with(&[Anthropic, OpenaiResponses], Some(&[("api", Some("openai_chat"))])).format(), Some("messages"));
        // Any upstream of another dialect or a subscription, or none said.
        let others: [Option<Tiers<'_>>; 8] = [
            Some(&[("api", Some("openai_responses"))]),
            Some(&[("api", Some("anthropic_messages"))]),
            Some(&[("api", Some("gemini_native"))]),
            Some(&[("api", Some("openai_chat")), ("api", Some("openai_responses"))]),
            Some(&[("subscription", None), ("api", Some("openai_chat"))]),
            Some(&[("api", None)]),
            Some(&[]),
            None,
        ];
        for tiers in others {
            let model = with(&all, tiers);
            assert!(!model.chat_only_upstream(), "{tiers:?}");
            assert_eq!((model.format(), model.format_for("pi")), (Some("messages"), Some("messages")), "{tiers:?}");
            assert_eq!(with(&[OpenaiResponses, OpenaiChat], tiers).format(), Some("responses"), "{tiers:?}");
        }
    }

    /// A model row pairs with a harness by its names or family, and with
    /// Antigravity on pill-router where the grant broker leases it, but only
    /// where no harness has a name for it.
    #[test]
    fn a_model_row_runs_in_antigravity_on_pill_router_where_it_is_leased() {
        use PillRouterWire::*;
        let row = |name: &str, harnesses: &[&str]| -> crate::rows::Model {
            let names: Vec<_> = harnesses.iter().map(|h| serde_json::json!({ "harness": h, "name": name })).collect();
            serde_json::from_value(serde_json::json!({ "name": name, "names": { "harnesses": names }, "efforts": [], "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let mut pr = PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: BTreeMap::new() };
        for m in [routed("claude-opus-5-5", &[Anthropic, AntigravityGrant], &[]), routed("glm-5", &[OpenaiChat], &[])] {
            pr.models.insert(m.id.clone(), m);
        }
        let mut routing = Routing::default();
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        let opus = row("claude-opus-5-5", &[]);
        assert!(model_runs_in_on(&opus, "antigravity", &routing, &[], Some(&pr)), "leased: Antigravity's whatever maker's");
        assert!(!model_runs_in(&opus, "antigravity", &[]), "by family alone, never");
        assert!(model_runs_in_on(&opus, "claude-code", &routing, &[], Some(&pr)) && !model_runs_in_on(&opus, "codex", &routing, &[], Some(&pr)));
        assert!(!model_runs_in_on(&opus, "antigravity", &routing, &[], Some(&PillRouter { enabled: false, ..pr.clone() })));
        assert!(!model_runs_in_on(&opus, "antigravity", &routing, &[], None));
        // A harness's own names for it decide: leased or not.
        assert!(!model_runs_in_on(&row("claude-opus-5-5", &["claude-code"]), "antigravity", &routing, &[], Some(&pr)));
        // On its own account: held to its family.
        let mut own = Routing::default();
        own.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert!(!model_runs_in_on(&opus, "antigravity", &own, &[], Some(&pr)));
    }

    #[test]
    fn a_base_url_is_https_or_this_machines_or_a_tail_name() {
        assert_eq!(check_base_url(" https://openrouter.ai/api/ ").unwrap(), "https://openrouter.ai/api");
        assert_eq!(check_base_url("http://127.0.0.1:8080").unwrap(), "http://127.0.0.1:8080");
        assert_eq!(check_base_url("http://localhost:4000/v1").unwrap(), "http://localhost:4000/v1");
        assert_eq!(check_base_url("http://[::1]:9000").unwrap(), "http://[::1]:9000");
        assert_eq!(check_base_url("http://models.tail").unwrap(), "http://models.tail");
        assert_eq!(check_base_url("HTTPS://Models.Example:8443/x").unwrap(), "https://Models.Example:8443/x");
        for bad in [
            "",
            "models.example",
            "ftp://models.example",
            "http://models.example",
            "http://10.0.0.5:8080",
            "http://127.0.0.1.evil.example",
            "https://user:pw@models.example",
            "https://models.example/?key=x",
            "https://models.example/#x",
            "https://models example",
            "https://",
            "https://:443",
            "https://models.example:0",
            "https://models.example:99999",
            "https://models.example:x",
            "https://models.example:",
            "https://models.example:+443",
            "https://models.example:80:80",
            "http://127.0.0.1:99999",
            "https://[::1]junk",
            "https://[::1]8317",
            "https://[::1].models.example",
            "https://[::1]:",
            "https://[::1]:x",
            "https://[::1]:0",
            "https://[::1",
            "https://[]",
            "https://[models.example]",
            "https://[fe80::1%]",
            "https://::1",
            "https://models..example",
            "https://.",
            "http://.tail",
            "https://models.example\\x",
            "javascript:alert(1)",
            "file:///etc/passwd",
        ] {
            assert!(check_base_url(bad).is_err(), "{bad}");
        }
    }

    /// An address that reads as a base URL is taken as it was before, a host
    /// with a zone or a last dot among them.
    #[test]
    fn a_base_url_that_reads_is_still_taken() {
        for good in ["https://[2606:4700:4700::1111]:8443/v1", "https://[fe80::1%2]:8443", "https://[fe80::1%25eth0]", "https://models.example./v1", "https://my_host:8080", "https://models.example:65535"] {
            assert_eq!(check_base_url(good).as_deref(), Ok(good));
        }
    }

    /// An account's address is refused where its host or port is not one,
    /// and only there: plain `http://` to any host and a user name are taken
    /// as they were. What is refused is never said back.
    #[test]
    fn an_account_s_address_is_refused_only_where_it_cannot_be_read() {
        for good in [
            "https://models.example",
            " https://models.example/v1/ ",
            "http://127.0.0.1:1/v1",
            "http://192.168.1.4:8317",
            "http://hub:1",
            "http://[::1]:9000",
            "http://[fe80::1%2]:9000/v1",
            "http://0.0.0.0:8317",
            "https://user:secret@api.example.com/v1",
            "https://models.example?key=x",
        ] {
            assert_eq!(check_account_address(good), Ok(()), "{good}");
        }
        for bad in [
            "",
            "models.example",
            "ftp://models.example",
            "https://models example",
            "https://",
            "https:///v1",
            "https://[::1]junk",
            "http://[::1]junk:8317/v1",
            "https://host:x",
            "https://host:",
            "http://127.0.0.1:99999/v1",
            "https://host:0",
            "https://[::1",
            "https://user:s3cr3t@host:x/v1",
            "https://user:s3cr3t@[::1]junk",
        ] {
            let why = check_account_address(bad).unwrap_err();
            assert!(why.starts_with("an account's address is a base URL") && !why.contains("s3cr3t") && !why.contains("junk"), "{bad}: {why}");
        }
        assert!(check_account_address("https://host:x").unwrap_err().ends_with(": its port is not a port"));
    }

    #[test]
    fn a_preset_fixes_its_base_url_for_each_wire_and_custom_fixes_none() {
        let or = preset(ApiPreset::Openrouter);
        assert_eq!(or.base_for(ApiWire::Anthropic), Some("https://openrouter.ai/api"));
        assert_eq!(or.base_for(ApiWire::OpenaiCompatible), Some("https://openrouter.ai/api"));
        assert_eq!(preset(ApiPreset::Anthropic).base_for(ApiWire::OpenaiCompatible), None);
        assert_eq!(preset(ApiPreset::Openai).first_wire(), Some(ApiWire::OpenaiCompatible));
        assert!(preset(ApiPreset::Custom).wires.is_empty());
        assert_eq!(PRESETS.last(), Some(&ApiPreset::Custom), "custom last");
        for p in PRESETS {
            for (_, base) in preset(*p).wires {
                assert_eq!(check_base_url(base).unwrap(), base, "{p:?}");
            }
        }
        assert_eq!(ApiWire::of_format("anthropic"), Some(ApiWire::Anthropic));
        assert_eq!(ApiWire::of_format("openai"), Some(ApiWire::OpenaiCompatible));
        assert_eq!(ApiWire::of_format("gemini"), Some(ApiWire::Gemini));
    }

    /// The Anthropic API preset suggests the newest Opus and Sonnet (5.6)
    /// and Haiku 5.5 (the app's `authModel.ts` mirrors it); by id alone
    /// each has its million-token window and no output cap, which comes
    /// from `/v1/models` (`max_tokens`).
    #[test]
    fn the_anthropic_preset_suggests_claude_5_6() {
        let models: Vec<&str> = preset(ApiPreset::Anthropic).models.iter().map(|(_, id)| *id).collect();
        assert_eq!(models, ["claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5"]);
        assert!(preset(ApiPreset::Anthropic).models.iter().all(|(wire, _)| *wire == ApiWire::Anthropic));
        for id in ["claude-opus-5-6", "claude-sonnet-5-6"] {
            let (caps, _) = crate::catalog::default_caps("messages", id);
            assert_eq!((caps.context_window, caps.max_output_tokens), (Some(1_000_000), None), "{id}");
            assert!(caps.supports_tools && caps.supports_reasoning && caps.supports_vision, "{id}");
        }
    }

    /// OpenRouter and OpenCode Zen suggest Claude 5.6 by the ids each lists
    /// (OpenRouter's dotted `anthropic/claude-opus-5.6`, Zen's own
    /// `claude-sonnet-5-6`); the app's `authModel.ts` mirrors them.
    #[test]
    fn the_router_presets_suggest_claude_5_6() {
        let ids = |p: ApiPreset| preset(p).models.iter().map(|(wire, id)| (*wire, *id)).collect::<Vec<_>>();
        assert_eq!(
            ids(ApiPreset::Openrouter),
            [(ApiWire::Anthropic, "anthropic/claude-opus-5.6"), (ApiWire::Anthropic, "anthropic/claude-sonnet-5.6"), (ApiWire::OpenaiCompatible, "openai/gpt-6-sol")]
        );
        assert_eq!(ids(ApiPreset::Opencode), [(ApiWire::Anthropic, "claude-sonnet-5-6"), (ApiWire::OpenaiCompatible, "gpt-6-sol")]);
    }

    /// Claude's `capabilities` read alike for a sign-in and an API key: a
    /// leaf's `supported`, and effort levels only where effort is supported.
    #[test]
    fn claudes_capabilities_are_read_from_its_leaves() {
        let m = serde_json::json!({ "capabilities": { "pdf_input": { "supported": true }, "image_input": {}, "effort": { "supported": true, "high": { "supported": true }, "low": { "supported": true }, "medium": { "supported": false } } } });
        assert_eq!((claude_capability(&m, "pdf_input"), claude_capability(&m, "image_input"), claude_capability(&m, "thinking")), (Some(true), None, None));
        assert_eq!(claude_efforts(&m), Some(vec!["low".to_owned(), "high".to_owned()]));
        // Said to take none is not the same as not said.
        let effort = |effort: serde_json::Value| claude_efforts(&serde_json::json!({ "capabilities": { "effort": effort } }));
        assert_eq!(effort(serde_json::json!({ "supported": false })), Some(Vec::new()));
        assert_eq!(effort(serde_json::json!({ "supported": false, "low": { "supported": true } })), Some(Vec::new()));
        assert_eq!(claude_efforts(&serde_json::json!({ "id": "x" })), None);
        assert_eq!(claude_efforts(&serde_json::json!({ "capabilities": {} })), None);
        for unsaid in [serde_json::json!({}), serde_json::json!(null), serde_json::json!({ "low": { "supported": true } }), serde_json::json!({ "supported": null }), serde_json::json!({ "supported": true }), serde_json::json!({ "supported": true, "turbo": { "supported": true } })] {
            assert_eq!(effort(unsaid.clone()), None, "{unsaid}");
        }
    }

    #[test]
    fn a_harness_id_is_read_as_the_app_reads_it() {
        for (given, id) in [("Claude Code", "claude-code"), ("claude", "claude-code"), ("claude_code@2.1", "claude-code"), ("Codex", "codex"), ("agy", "antigravity"), ("OpenCode", "opencode"), ("pi", "pi")] {
            assert_eq!(harness_id(given), id, "{given}");
        }
        assert_eq!(harness_kind("Claude Code").account, Some("claude"));
        assert_eq!(harness_kind("antigravity").wires, &[ApiWire::OpenaiCompatible, ApiWire::Gemini], "Antigravity runs on its account, an OpenAI-compatible or a Gemini API provider");
        assert_eq!(harness_kind("opencode").account, Some("opencode"));
        assert_eq!(harness_kind("OpenCode"), HarnessKind { harness: "opencode", account: Some("opencode"), wires: BOTH });
        assert!(provider_is("opencode-go", "opencode") && provider_is("OpenCode", "opencode") && !provider_is("opencode", "codex"));
        assert!(provider_is("anthropic", "claude") && provider_is("openai", "codex") && !provider_is("claude", "codex"));
        assert!(!provider_is("google-gemini-cli", "google-antigravity") && !provider_is("gemini-cli", "antigravity"));
    }

    #[test]
    fn antigravity_runs_on_a_gemini_provider_and_no_other_harness_does() {
        assert_eq!(serde_json::to_value(ApiWire::Gemini).unwrap(), serde_json::json!("gemini"));
        assert_eq!(serde_json::from_value::<ApiWire>(serde_json::json!("gemini")).unwrap(), ApiWire::Gemini);
        assert_eq!((ApiWire::Gemini.format(), ApiWire::of_format("gemini"), ApiWire::of_format("google")), ("gemini", Some(ApiWire::Gemini), Some(ApiWire::Gemini)));
        let router = account("router-gemini", AccountKind::Key, "api-custom", "gemini", provider(ApiWire::Gemini, &["antigravity"]), 1);
        let claude_router = account("router-one", AccountKind::Key, "api-custom", "messages", provider(ApiWire::Anthropic, &["antigravity", "claude-code"]), 2);
        let compatible = account("compat", AccountKind::Key, "api-custom", "responses", provider(ApiWire::OpenaiCompatible, &["antigravity"]), 4);
        assert!(provider_fits(&compatible, "antigravity"), "an OpenAI-compatible provider serves Antigravity's chat completions");
        assert!(provider_fits(&router, "antigravity") && provider_fits(&router, "agy"));
        for other in ["claude-code", "codex", "opencode", "pi", "muse"] {
            assert!(!provider_fits(&router, other), "{other} speaks no Gemini wire");
        }
        assert!(!provider_fits(&claude_router, "antigravity"), "an Anthropic provider can't serve Antigravity");
        let accounts = vec![router.clone(), claude_router];
        let mut routing = Routing::default();
        // No sign-in: the Gemini provider that names it, never the Anthropic one.
        assert_eq!(harness_auth("antigravity", &routing, &accounts), EffectiveAuth::Api { provider: Some("router-gemini".into()) });
        // Its sign-in wins by default, and the member's choice wins over that.
        let signed = account("ag", AccountKind::SignIn, "google-antigravity", "gemini", None, 3);
        let with_sign_in = vec![router, signed];
        assert_eq!(harness_auth("antigravity", &routing, &with_sign_in), EffectiveAuth::Account { account: Some("ag".into()) });
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("router-gemini".into()) });
        assert_eq!(harness_auth("antigravity", &routing, &with_sign_in), EffectiveAuth::Api { provider: Some("router-gemini".into()) });
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert_eq!(harness_auth("antigravity", &routing, &with_sign_in), EffectiveAuth::Account { account: Some("ag".into()) });
        // A custom provider is told the wires it can name.
        assert!(resolve(ApiPreset::Custom, Some("http://127.0.0.1:18080"), None).unwrap_err().contains("`gemini`"));
        assert_eq!(resolve(ApiPreset::Custom, Some("http://127.0.0.1:18080/"), Some(ApiWire::Gemini)).unwrap(), ("http://127.0.0.1:18080".to_owned(), ApiWire::Gemini));
        // No preset speaks it: a preset refuses it.
        assert!(resolve(ApiPreset::Anthropic, None, Some(ApiWire::Gemini)).is_err());
    }

    #[test]
    fn gemini_cli_is_retired_and_has_no_account_of_its_own() {
        // Rows an earlier hub kept still read as the retired harness, by
        // any name they were written with.
        for given in ["acp.gemini", "ACP Gemini", "acp.gemini@0.34"] {
            assert_eq!(harness_id(given), "acp.gemini", "{given}");
            assert!(harness_retired(given), "{given}");
            assert!(check_harnesses(&[given.to_owned()]).is_err(), "{given}");
        }
        // And the plain id older hubs gave it: neither is served by an API provider.
        assert!(harness_retired("gemini-cli") && harness_retired("Gemini-CLI"));
        for given in ["acp.gemini", "gemini-cli"] {
            assert!(check_harnesses(&[given.to_owned()]).unwrap_err().contains("no longer supported"), "{given}");
        }
        for kept in ["antigravity", "agy", "claude-code", "codex", "opencode", "pi"] {
            assert!(!harness_retired(kept), "{kept}");
        }
        assert_eq!(harness_kind("acp.gemini").account, None);
        assert!(ACCOUNT_HARNESSES.iter().all(|k| k.account != Some("google-gemini-cli")));
        let gemini = account("Gemini", AccountKind::SignIn, "google-gemini-cli", "gemini", None, 1);
        assert!(sign_in_of(&[gemini], "google-antigravity").is_none(), "a Gemini CLI sign-in is not Antigravity's");
        for retired in ["google-gemini-cli", "gemini-cli", "Google Gemini CLI"] {
            assert!(provider_retired(retired), "{retired}");
        }
        for kept in ["google-antigravity", "antigravity", "google", "gemini", "claude", "codex"] {
            assert!(!provider_retired(kept), "{kept}");
        }
    }

    /// OpenCode signs in at the hub as Claude Code and Codex do: its own
    /// account, signed in there, is what it runs on unless a provider is
    /// chosen; with none at the hub, a provider that names it; with neither,
    /// the sign-in its node keeps.
    #[test]
    fn opencode_runs_on_its_hub_account_like_any_account_harness() {
        assert!(ACCOUNT_HARNESSES.iter().any(|k| k.harness == "opencode" && k.account == Some("opencode")));
        assert!(!API_ONLY_HARNESSES.contains(&"opencode"));
        let own = account("OpenCode Go", AccountKind::SignIn, "opencode", "responses", None, 1);
        let router = account("router", AccountKind::Key, "api-custom", "messages", provider(ApiWire::Anthropic, &["opencode"]), 2);
        let routing = Routing::default();
        assert_eq!(harness_auth("opencode", &routing, &[own.clone(), router.clone()]), EffectiveAuth::Account { account: Some("OpenCode Go".into()) });
        assert!(auth_ready("OpenCode", &routing, &[own.clone(), router.clone()]));
        assert_eq!(harness_auth("opencode", &routing, std::slice::from_ref(&router)), EffectiveAuth::Api { provider: Some("router".into()) });
        assert_eq!(harness_auth("opencode", &routing, &[]), EffectiveAuth::NotSetUp);
        assert!(auth_ready("opencode", &routing, &[]), "the sign-in its node keeps");
        let mut chosen = Routing::default();
        chosen.harnesses.insert("opencode".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("router".into()) });
        assert_eq!(harness_auth("opencode", &chosen, &[own.clone(), router]), EffectiveAuth::Api { provider: Some("router".into()) });
        let mut off = own;
        off.state = AccountState::Off;
        assert!(!auth_ready("opencode", &routing, &[off]), "switched off: nothing");
    }

    #[test]
    fn a_harness_runs_on_its_own_account_by_default_and_on_a_provider_when_chosen() {
        let claude = account("claude", AccountKind::SignIn, "claude", "messages", None, 2);
        let older = account("claude-old", AccountKind::SignIn, "anthropic", "messages", None, 1);
        let router = account("router", AccountKind::Key, "api-custom", "messages", provider(ApiWire::Anthropic, &["claude-code", "opencode"]), 3);
        let openai = account("openai", AccountKind::Key, "api-openai", "responses", provider(ApiWire::OpenaiCompatible, &["codex"]), 4);
        let accounts = vec![claude.clone(), older, router, openai];
        let mut routing = Routing::default();
        // The first sign-in made is the one; a second from an older record is left.
        assert_eq!(harness_auth("claude-code", &routing, &accounts), EffectiveAuth::Account { account: Some("claude-old".into()) });
        // Codex has no sign-in: the provider that names it.
        assert_eq!(harness_auth("codex", &routing, &accounts), EffectiveAuth::Api { provider: Some("openai".into()) });
        assert_eq!(harness_auth("opencode", &routing, &accounts), EffectiveAuth::Api { provider: Some("router".into()) });
        assert_eq!(harness_auth("pi", &routing, &accounts), EffectiveAuth::NotSetUp);
        assert_eq!(harness_auth("antigravity", &routing, &accounts), EffectiveAuth::NotSetUp);
        // Chosen: the provider, while it fits.
        routing.harnesses.insert("claude-code".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("router".into()) });
        assert_eq!(harness_auth("Claude Code", &routing, &accounts), EffectiveAuth::Api { provider: Some("router".into()) });
        routing.harnesses.insert("claude-code".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("openai".into()) });
        assert_eq!(harness_auth("claude-code", &routing, &accounts), EffectiveAuth::Api { provider: None }, "a provider of the other wire never serves it");
        // Account chosen with no sign-in: to be signed in, never a provider.
        routing.harnesses.insert("codex".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert_eq!(harness_auth("codex", &routing, &accounts), EffectiveAuth::Account { account: None });
        // A provider serves exactly the harnesses whose auth it is.
        let all: Vec<String> = ["claude-code", "codex", "opencode", "pi"].iter().map(|h| (*h).to_owned()).collect();
        assert_eq!(served_by("router", &all, &routing, &accounts), vec!["opencode".to_owned()]);
        assert!(served_by("openai", &all, &routing, &accounts).is_empty());
        let _ = claude;
    }

    /// m2: a harness no one chose a provider for, linked by more than one,
    /// runs on one that is on before one a member switched off, though the
    /// one off comes first by name; where every one is off, the first by
    /// name is named, so its turn is refused with why (never run on the
    /// node's own sign-in, as nothing set up would be).
    #[test]
    fn a_linked_provider_switched_off_gives_way_to_one_that_is_on() {
        let mut alpha = account("alpha", AccountKind::Key, "api-custom", "messages", provider(ApiWire::Anthropic, &["opencode", "pi", "my-harness"]), 1);
        let beta = account("beta", AccountKind::Key, "api-custom", "messages", provider(ApiWire::Anthropic, &["opencode", "pi", "my-harness"]), 2);
        let routing = Routing::default();
        assert_eq!(harness_auth("opencode", &routing, &[alpha.clone(), beta.clone()]), EffectiveAuth::Api { provider: Some("alpha".into()) }, "by name while both are on");
        alpha.state = AccountState::Off;
        for harness in ["opencode", "pi", "my-harness"] {
            assert_eq!(harness_auth(harness, &routing, &[alpha.clone(), beta.clone()]), EffectiveAuth::Api { provider: Some("beta".into()) }, "{harness}");
            assert!(auth_ready(harness, &routing, &[alpha.clone(), beta.clone()]), "{harness}");
        }
        let all: Vec<String> = ["opencode", "pi"].iter().map(|h| (*h).to_owned()).collect();
        assert_eq!(served_by("beta", &all, &routing, &[alpha.clone(), beta.clone()]), all);
        assert!(served_by("alpha", &all, &routing, &[alpha.clone(), beta.clone()]).is_empty());
        // Every one off: the first by name, not ready, and a custom harness never falls to its own sign-in.
        let mut beta_off = beta.clone();
        beta_off.state = AccountState::Off;
        let both_off = [beta_off, alpha.clone()];
        for harness in ["opencode", "pi", "my-harness"] {
            assert_eq!(harness_auth(harness, &routing, &both_off), EffectiveAuth::Api { provider: Some("alpha".into()) }, "{harness}");
            assert!(!auth_ready(harness, &routing, &both_off), "{harness}");
        }
        assert!(!keeps_own_sign_in("my-harness", &routing, &both_off));
        // Chosen by the member: that one, on or off.
        let mut chosen = Routing::default();
        chosen.harnesses.insert("opencode".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("alpha".into()) });
        assert_eq!(harness_auth("opencode", &chosen, &[alpha, beta]), EffectiveAuth::Api { provider: Some("alpha".into()) });
    }

    #[test]
    fn what_a_harness_runs_on_is_ready_only_where_it_is_there_and_on() {
        let mut claude = account("claude", AccountKind::SignIn, "claude", "messages", None, 1);
        let router = account("router", AccountKind::Key, "api-custom", "responses", provider(ApiWire::OpenaiCompatible, &["opencode"]), 2);
        let accounts = vec![claude.clone(), router.clone()];
        let routing = Routing::default();
        // Its sign-in, or a provider that names it.
        assert!(auth_ready("claude-code", &routing, &accounts));
        assert!(auth_ready("opencode", &routing, &accounts));
        // No sign-in at the hub yet: the one its node keeps. Pi, on API
        // alone, has none.
        assert!(auth_ready("codex", &routing, &[]));
        assert!(!auth_ready("pi", &routing, &accounts));
        // OpenCode, an account harness now, runs on the sign-in its node
        // keeps where the hub holds none.
        assert!(auth_ready("OpenCode", &routing, &[]));
        // Muse Code with no hub account runs on the one its node keeps, as
        // any account harness; a harness a member added keeps its own.
        assert!(auth_ready("muse", &routing, &[]));
        assert!(auth_ready("the first harness", &routing, &[]));
        // Switched off: nothing.
        claude.state = AccountState::Off;
        let mut off_router = router.clone();
        off_router.state = AccountState::Off;
        assert!(!auth_ready("claude-code", &routing, &[claude, off_router.clone()]));
        assert!(!auth_ready("opencode", &routing, &[off_router]));
        // On API with its provider gone: nothing.
        let mut gone = Routing::default();
        gone.harnesses.insert("the first harness".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Gone".into()) });
        assert!(!auth_ready("the first harness", &gone, &accounts));
        assert!(api_only("Pi") && !api_only("opencode") && !api_only("OpenCode") && !api_only("muse"));
        assert_eq!(API_ONLY_HARNESSES, &["pi"]);
        assert!(!keeps_own_sign_in("opencode", &routing, &[]), "an account harness");
        assert!(!keeps_own_sign_in("muse", &routing, &[]) && keeps_own_sign_in("the first harness", &routing, &[]));
        assert!(!keeps_own_sign_in("claude-code", &routing, &[]) && !keeps_own_sign_in("pi", &routing, &[]));
        assert!(!keeps_own_sign_in("the first harness", &gone, &accounts), "put on an API provider");
    }

    /// Muse Code reaches the gateway over OpenAI's Responses API alone: an
    /// OpenAI-compatible provider fits it, an Anthropic or Gemini one never
    /// does. It is an account harness: its account at the hub, chosen or
    /// not, stands, and with none it runs on the sign-in its node keeps; a
    /// harness a member added may choose its own sign-in over a provider
    /// that names it. One on API providers alone has none.
    #[test]
    fn muse_code_runs_on_its_own_sign_in_or_an_openai_compatible_provider() {
        assert!(!gateway_unreachable("muse") && !gateway_unreachable("Muse Code") && !gateway_unreachable("opencode"));
        assert_eq!(harness_kind("Muse Code"), HarnessKind { harness: "muse", account: Some("muse"), wires: &[ApiWire::OpenaiCompatible] });
        assert!(provider_is("muse-code", "muse") && provider_is("Meta", "muse") && provider_is("musecode", "MUSE") && !provider_is("museum", "muse"));
        // Its node sign-in and model discovery are their own lists, kept
        // whatever reaches the gateway.
        assert!(discovers_models_on_nodes("Muse Code"));
        assert_eq!(harness_kind("a harness").wires, BOTH);
        let anthropic = account("a", AccountKind::Key, "api-custom", "messages", provider(ApiWire::Anthropic, &["muse", "a harness"]), 1);
        let compatible = account("c", AccountKind::Key, "api-meta", "responses", provider(ApiWire::OpenaiCompatible, &["muse"]), 2);
        let gemini = account("g", AccountKind::Key, "api-custom", "gemini", provider(ApiWire::Gemini, &["muse"]), 3);
        assert!(!provider_fits(&anthropic, "muse") && !provider_fits(&gemini, "muse"));
        assert!(provider_fits(&compatible, "muse") && provider_fits(&compatible, "Muse Code"));
        let accounts = vec![anthropic, compatible, gemini];
        // Named by every provider, no hub account: the OpenAI-compatible one.
        let routing = Routing::default();
        assert_eq!(harness_auth("muse", &routing, &accounts), EffectiveAuth::Api { provider: Some("c".into()) });
        assert!(!keeps_own_sign_in("muse", &routing, &accounts) && auth_ready("muse", &routing, &accounts));
        // No provider names it, no hub account: the sign-in its node keeps.
        assert_eq!(harness_auth("muse", &routing, &[]), EffectiveAuth::NotSetUp);
        assert!(auth_ready("muse", &routing, &[]));
        // Its own account, chosen, still to be signed in at the hub.
        let mut chosen = Routing::default();
        chosen.harnesses.insert("muse".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert_eq!(harness_auth("muse", &chosen, &accounts), EffectiveAuth::Account { account: None });
        assert!(auth_ready("muse", &chosen, &accounts));
        // Signed in at the hub: that account, chosen or not, by any name of its provider.
        let mut hub = accounts.clone();
        hub.push(account("Muse", AccountKind::SignIn, "muse-code", "responses", None, 4));
        assert_eq!(harness_auth("Muse Code", &routing, &hub), EffectiveAuth::Account { account: Some("Muse".into()) });
        assert_eq!(harness_auth("muse", &chosen, &hub), EffectiveAuth::Account { account: Some("Muse".into()) });
        assert!(auth_ready("muse", &routing, &hub));
        // A harness a member added, named by a provider: on it, unless its
        // own sign-in is chosen.
        assert_eq!(harness_auth("a harness", &routing, &accounts), EffectiveAuth::Api { provider: Some("a".into()) });
        chosen.harnesses.insert("a harness".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert_eq!(harness_auth("a harness", &chosen, &accounts), EffectiveAuth::NotSetUp);
        assert!(keeps_own_sign_in("a harness", &chosen, &accounts) && auth_ready("a harness", &chosen, &accounts));
        // OpenCode is an account harness: `account` with none at the hub
        // yet runs on the sign-in its node keeps, as Codex's does. Pi, on
        // API providers alone, has nothing `account` can name.
        chosen.harnesses.insert("opencode".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert_eq!(harness_auth("opencode", &chosen, &[]), EffectiveAuth::Account { account: None });
        assert!(auth_ready("opencode", &chosen, &[]));
        chosen.harnesses.insert("pi".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert!(!auth_ready("pi", &chosen, &[]));
        // Chosen on an OpenAI-compatible provider: that one; on one of
        // another wire: nothing to run on, never its own sign-in instead.
        let mut api = Routing::default();
        api.harnesses.insert("muse".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("c".into()) });
        assert_eq!(harness_auth("muse", &api, &hub), EffectiveAuth::Api { provider: Some("c".into()) });
        assert!(auth_ready("muse", &api, &hub));
        let mut stale = Routing::default();
        stale.harnesses.insert("muse".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("a".into()) });
        assert_eq!(harness_auth("muse", &stale, &accounts), EffectiveAuth::Api { provider: None });
        assert!(!auth_ready("muse", &stale, &accounts));
    }

    /// Meta's API is a preset of its own: its key goes to `api.meta.ai`
    /// alone, and where the member links no harness it serves OpenCode
    /// alone, so a Meta key never moves a Muse Code signed in on its own
    /// account onto metered API behind the member's back.
    #[test]
    fn the_meta_preset_serves_opencode_and_pi_unless_muse_code_is_linked() {
        let meta = preset(ApiPreset::Meta);
        assert_eq!(meta.label, "Meta API");
        assert_eq!(meta.wires, vec![(ApiWire::OpenaiCompatible, "https://api.meta.ai")]);
        assert_eq!(meta.harnesses, vec!["opencode", "pi"]);
        assert!(!meta.harnesses.contains(&"muse"));
        assert_eq!(meta.models.first(), Some(&(ApiWire::OpenaiCompatible, "muse-wonder-1.0")));
        assert!(meta.models.contains(&(ApiWire::OpenaiCompatible, "muse-spark-1.3")));
        assert_eq!(meta.keys_at, Some("https://dev.meta.ai"));
        assert_eq!(provider_of(ApiPreset::Meta), "api-meta");
        assert!(PRESETS.contains(&ApiPreset::Meta));
        assert_eq!(serde_json::to_value(ApiPreset::Meta).unwrap(), serde_json::json!("meta"));
        assert_eq!(resolve(ApiPreset::Meta, None, None).unwrap(), ("https://api.meta.ai".to_owned(), ApiWire::OpenaiCompatible));
        assert!(resolve(ApiPreset::Meta, Some("https://example.com"), None).is_err(), "a Meta key goes to Meta alone");
        assert!(resolve(ApiPreset::Meta, None, Some(ApiWire::Anthropic)).is_err());
        // A Meta key added with its default harnesses leaves a Muse Code
        // signed in at the hub on that sign-in.
        let key = account("Meta", AccountKind::Key, "api-meta", "responses", provider(ApiWire::OpenaiCompatible, &meta.harnesses), 1);
        let muse = account("Muse", AccountKind::SignIn, "muse", "responses", None, 2);
        let routing = Routing::default();
        assert_eq!(harness_auth("muse", &routing, &[key.clone(), muse]), EffectiveAuth::Account { account: Some("Muse".into()) });
        assert_eq!(harness_auth("opencode", &routing, std::slice::from_ref(&key)), EffectiveAuth::Api { provider: Some("Meta".into()) });
        // With no Muse sign-in anywhere at the hub, still never put on it
        // unless named: the node's own sign-in.
        assert_eq!(harness_auth("muse", &routing, &[key]), EffectiveAuth::NotSetUp);
    }

    #[test]
    fn api_mode_with_no_provider_stays_api_and_never_falls_back() {
        let claude = account("claude", AccountKind::SignIn, "claude", "messages", None, 1);
        let router = account("router", AccountKind::Key, "api-custom", "messages", provider(ApiWire::Anthropic, &["claude-code"]), 2);
        let accounts = vec![claude, router];
        let mut routing = Routing::default();
        // Its provider removed (`unroute`): API mode, none chosen. Neither the
        // sign-in nor the other provider that names it is used.
        routing.harnesses.insert("claude-code".into(), HarnessAuth { mode: AuthMode::Api, provider: None });
        assert_eq!(harness_auth("claude-code", &routing, &accounts), EffectiveAuth::Api { provider: None });
        assert_eq!(harness_auth("claude-code", &routing, &accounts).account(), None);
    }

    #[test]
    fn a_legacy_api_only_route_keeps_its_harness_on_its_api_provider() {
        let claude = account("claude", AccountKind::SignIn, "claude", "messages", None, 1);
        let key = account("my-key", AccountKind::Key, "api-custom", "messages", provider(ApiWire::Anthropic, &[]), 2);
        let accounts = vec![claude, key];
        // A workspace row written before Wave E.
        let row = serde_json::json!({
            "quota_aware": true, "expiry_aware": false, "limits": "separate", "auto_resets": false,
            "api": {
                "claude": { "policy": "api_only", "providers": ["my-key", "other"] },
                "codex": { "policy": "oauth_only" },
                "gemini": { "policy": "oauth_with_api_fallback" },
                "openai": { "policy": "api_only", "providers": ["x"] },
            },
        });
        let routing: Routing = serde_json::from_value(row).unwrap();
        assert_eq!(routing.harnesses.get("claude-code"), Some(&HarnessAuth { mode: AuthMode::Api, provider: Some("my-key".into()) }));
        assert_eq!(harness_auth("Claude Code", &routing, &accounts), EffectiveAuth::Api { provider: Some("my-key".into()) }, "never moved to the subscription");
        assert_eq!(routing.harnesses.get("codex"), Some(&HarnessAuth { mode: AuthMode::Account, provider: None }));
        assert!(!routing.harnesses.contains_key("antigravity"), "the old default is the default now");
        assert_eq!(routing.harnesses.len(), 2);
        // Written again, it is read the same.
        let again: Routing = serde_json::from_value(serde_json::to_value(&routing).unwrap()).unwrap();
        assert_eq!(again, routing);
        // `api_only` with every provider of the family: API mode, none chosen.
        let all: Routing = serde_json::from_value(serde_json::json!({ "api": { "claude": { "policy": "api_only" } } })).unwrap();
        assert_eq!(harness_auth("claude-code", &all, &accounts), EffectiveAuth::Api { provider: None });
        // A harness chosen already is left as it is.
        let chosen: Routing = serde_json::from_value(serde_json::json!({
            "harnesses": { "claude-code": { "mode": "account" } },
            "api": { "claude": { "policy": "api_only", "providers": ["my-key"] } },
        }))
        .unwrap();
        assert_eq!(chosen.harnesses.get("claude-code"), Some(&HarnessAuth { mode: AuthMode::Account, provider: None }));
    }

    /// A maker's model runs in its maker's harness and in a harness of no
    /// maker's; never in another maker's. A model of no maker's runs
    /// anywhere, and a harness's own name for a model always wins.
    #[test]
    fn a_makers_model_runs_in_its_own_harness_and_the_open_ones_alone() {
        let all = ["claude-code", "Claude Code", "codex", "antigravity", "agy", "muse", "muse-code", "opencode", "pi", "a harness"];
        let runs = |model: &str| -> Vec<&str> { all.iter().copied().filter(|h| runs_model_id(h, model)).collect() };
        assert_eq!(runs("claude-opus-5-5"), ["claude-code", "Claude Code", "opencode", "pi", "a harness"]);
        assert_eq!(runs("gpt-6-sol"), ["codex", "opencode", "pi", "a harness"]);
        assert_eq!(runs("gemini-4-neon"), ["antigravity", "agy", "opencode", "pi", "a harness"]);
        assert_eq!(runs("muse-spark-1.3"), ["muse", "muse-code", "opencode", "pi", "a harness"]);
        assert_eq!(runs("glm-5.3"), all);
        assert_eq!(runs("gpt-oss-120b"), all);
        assert!(runs_family("muse", None));

        let model = |name: &str, named: &[&str]| crate::rows::Model {
            name: name.into(),
            names: crate::rows::ModelNames {
                harnesses: named.iter().map(|h| crate::rows::HarnessName { harness: (*h).into(), name: name.into() }).collect(),
                providers: Vec::new(),
            },
            efforts: Vec::new(),
            accounts: Vec::new(),
            state: crate::rows::ModelState::Up,
            input: None,
            efforts_by: None,
            speeds_by: None,
            from_pill_router: false,
            member_off: false,
            off_since: None,
            from_harness: None,
            listed_by: Vec::new(),
            context_window: None,
            max_output_tokens: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
            speeds: Vec::new(),
        };
        let opus = model("claude-opus-5-5", &[]);
        assert_eq!(opus.family(), Some("claude"));
        assert!(opus.fits_harness("claude-code") && opus.fits_harness("opencode"));
        assert!(!opus.fits_harness("muse") && !opus.fits_harness("codex") && !opus.fits_harness("antigravity"));
        // Named in Muse Code by a member: it runs there, and only there.
        assert!(model("claude-opus-5-5", &["muse"]).fits_harness("Muse"));
        assert!(model("claude-opus-5-5", &["muse"]).fits_harness("Muse Code"));
        assert!(!model("claude-opus-5-5", &["muse"]).fits_harness("opencode"));
        assert!(!model("glm-5.3", &["pi"]).fits_harness("opencode"));
        // Muse Code by any spelling is Muse's harness.
        for name in ["muse", "Muse", "Muse Code", "muse-code", "muse_code", "musecode", "muse@1.2"] {
            assert_eq!(harness_id(name), "muse", "{name}");
            assert!(!runs_model_id(name, "claude-opus-5-5"), "{name}");
        }
        // Known by a provider's name for it.
        let mut house = model("house-large", &[]);
        assert_eq!(house.family(), None);
        house.names.providers.push(crate::rows::ProviderName { provider: "router".into(), name: "anthropic/claude-opus-5.5".into() });
        assert_eq!(house.family(), Some("claude"));
        assert!(!house.fits_harness("muse"));

        // Known by the id an account serves it as, or lists it as when that
        // id is empty; never by an account held for a member's own turns.
        let served = |models: serde_json::Value, catalog: serde_json::Value, own: bool| -> Account {
            let mut row = serde_json::json!({
                "name": "router", "provider": "api-custom", "kind": "key", "plan": "", "format": "responses",
                "address": "https://router.example", "credential": "account:router", "models": models,
                "catalog": { "models": catalog }, "state": "ok", "rev": 1, "created_rev": 1,
            });
            if own {
                row["serves"] = serde_json::json!({ "kind": "own_turns", "node": "nod_01M97EWDP5QCEZDEZM20FGYDE0", "harness": "codex" });
            }
            serde_json::from_value(row).unwrap()
        };
        let plain = model("house-large", &[]);
        let as_claude = served(serde_json::json!({ "house-large": "anthropic/claude-opus-5.5" }), serde_json::json!({}), false);
        assert_eq!(family_of(&plain, std::slice::from_ref(&as_claude)), Some("claude"));
        assert!(!model_runs_in(&plain, "codex", std::slice::from_ref(&as_claude)) && model_runs_in(&plain, "opencode", std::slice::from_ref(&as_claude)));
        let listed = served(
            serde_json::json!({ "house-large": "" }),
            serde_json::json!({ "house-large": { "id": "gpt-6-sol", "source": "custom", "enabled": true, "caps": { "supports_tools": true, "supports_reasoning": false, "supports_vision": false } } }),
            false,
        );
        assert_eq!(family_of(&plain, &[listed]), Some("codex"), "an empty served id falls back to the catalog's");
        let own = served(serde_json::json!({ "house-large": "anthropic/claude-opus-5.5" }), serde_json::json!({}), true);
        assert_eq!(family_of(&plain, &[own]), None);

        // What a provider serves a harness: by the row where there is one
        // (names win), else by the name, then the id it is served as.
        let rows = [model("claude-for-muse", &["muse"]), plain.clone()];
        assert!(provider_model_runs_in("muse", "claude-for-muse", "", &rows, &[]));
        assert!(!provider_model_runs_in("opencode", "claude-for-muse", "", &rows, &[]), "names leave OpenCode out");
        assert!(!provider_model_runs_in("codex", "house-large", "", &rows, std::slice::from_ref(&as_claude)));
        assert!(provider_model_runs_in("codex", "house-large", "", &rows, &[]), "no family known");
        // Muse Code on a provider runs any maker's, but where names leave it out.
        assert!(provider_model_runs_in("muse", "house-large", "", &rows, std::slice::from_ref(&as_claude)));
        assert!(!provider_model_runs_in("muse", "claude-for-pi", "", &[model("claude-for-pi", &["pi"])], &[]), "names leave Muse Code out");
        assert!(!provider_model_runs_in("antigravity", "claude-haiku-5-5", "", &[], &[]));
        assert!(!provider_model_runs_in("antigravity", "house-small", "anthropic/claude-haiku-5.5", &[], &[]), "by the id it is served as");
        assert!(provider_model_runs_in("antigravity", "gemini-4-carbon", "", &[], &[]));
        assert!(provider_model_runs_in("opencode", "claude-haiku-5-5", "", &[], &[]));
    }

    /// A status kept before `grant_feedback_usage` reads as taking no usage
    /// reports (version 0); one that says a version round-trips.
    #[test]
    fn pill_router_status_reads_grant_feedback_usage_or_none() {
        let old: PillRouterStatus = serde_json::from_str(r#"{"ok":true,"checked_at":5,"antigravity_broker":true,"capabilities_endpoint":true}"#).unwrap();
        assert!(old.ok && old.antigravity_broker && old.grant_feedback_usage == 0, "{old:?}");
        for version in [1, 2] {
            let on = PillRouterStatus { ok: true, grant_feedback_usage: version, ..PillRouterStatus::default() };
            let text = serde_json::to_string(&on).unwrap();
            assert!(text.contains(&format!(r#""grant_feedback_usage":{version}"#)), "{text}");
            assert_eq!(serde_json::from_str::<PillRouterStatus>(&text).unwrap(), on);
        }
    }


    /// A status kept before `sound` reads as none and is written as it was;
    /// one with it round-trips, and is called only while the router is ok,
    /// serves it, and names a version and path this hub speaks.
    #[test]
    fn pill_router_status_reads_sound_or_none() {
        let text = r#"{"ok":true,"checked_at":5,"antigravity_broker":false,"capabilities_endpoint":true,"grant_feedback_usage":0}"#;
        let old: PillRouterStatus = serde_json::from_str(text).unwrap();
        assert_eq!((old.sound.as_ref(), old.sound_now()), (None, None));
        assert_eq!(serde_json::to_string(&old).unwrap(), text, "nothing new in a row without it");
        let sound = PillRouterSound { version: 1, mcp: "/v1/mcp/sound".into(), available: true };
        let on = PillRouterStatus { sound: Some(sound.clone()), ..old };
        assert_eq!(serde_json::from_str::<PillRouterStatus>(&serde_json::to_string(&on).unwrap()).unwrap(), on);
        assert_eq!(on.sound_now(), Some(&sound));
        let failed = PillRouterStatus { ok: false, ..on.clone() };
        assert_eq!((failed.sound_now(), failed.sound_held()), (None, Some(&sound)), "a turn that has it keeps it");
        let full = PillRouterStatus { sound: Some(PillRouterSound { available: false, ..sound.clone() }), ..on.clone() };
        assert!(full.sound_now().is_none() && full.sound_held().is_some(), "as with no account free");
        for wrong in [PillRouterSound { version: 2, ..sound.clone() }, PillRouterSound { mcp: "//evil.example/x".into(), ..sound }] {
            let status = PillRouterStatus { sound: Some(wrong), ..on.clone() };
            assert_eq!((status.sound_now(), status.sound_held()), (None, None), "{status:?}");
        }
    }

    /// Only a plain path from the root is one the hub asks at its router.
    #[test]
    fn a_sound_path_is_a_plain_path_from_the_root() {
        for ok in ["/v1/mcp/sound", "/sound", "/a.b_c-d~e/1"] {
            assert!(sound_path_ok(ok), "{ok}");
        }
        let long = format!("/{}", "a".repeat(PILL_ROUTER_SOUND_PATH_MOST));
        for bad in ["", "/", "v1/mcp", "//evil.example/x", "https://evil.example/x", "/v1/../admin", "/v1/./x", "/v1//x", "/v1/x/", "/x?y=1", "/x#y", "/x y", "/x\n", "/x\ty", "/%2e%2e/x", "/a\\b", "/u@h", "/a:b", "/é", long.as_str()] {
            assert!(!sound_path_ok(bad), "{bad:?}");
        }
    }

    /// Step 3 Q1 / M3: a sign-in's hidden models count as served only on a
    /// sign-in whose plan decides what it runs (Codex), and there only while
    /// its catalog does not list them switched off. Muse Code's hidden image
    /// models never run there, least of all when pill-router carries the id.
    #[test]
    fn hidden_models_count_only_on_a_scoped_sign_in_and_only_while_not_switched_off() {
        let caps = serde_json::json!({ "supports_tools": true, "supports_reasoning": true, "supports_vision": false });
        let sign_in = |name: &str, provider: &str, served: &[&str], catalog: serde_json::Value, hidden: &[&str]| -> Account {
            let models: serde_json::Map<String, serde_json::Value> = served.iter().map(|m| ((*m).to_owned(), serde_json::json!(""))).collect();
            serde_json::from_value(serde_json::json!({
                "name": name, "kind": "sign_in", "provider": provider, "format": "responses", "address": "https://x", "credential": "c", "state": "ok",
                "models": models,
                "catalog": { "models": catalog, "discovery": { "at": 1, "ok": true, "found": served.len(), "hidden": hidden } },
                "rev": 1, "created_rev": 1,
            }))
            .unwrap()
        };
        let key = |name: &str, served: &[&str]| -> Account {
            let models: serde_json::Map<String, serde_json::Value> = served.iter().map(|m| ((*m).to_owned(), serde_json::json!(""))).collect();
            serde_json::from_value(serde_json::json!({ "name": name, "kind": "key", "provider": "custom", "format": "chat", "address": "https://y", "credential": "k", "state": "ok", "models": models, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let row = |name: &str, named_for: &[&str], from_pill_router: bool| -> crate::rows::Model {
            let names: Vec<serde_json::Value> = named_for.iter().map(|h| serde_json::json!({ "harness": h, "name": name })).collect();
            serde_json::from_value(serde_json::json!({ "name": name, "names": { "harnesses": names }, "from_pill_router": from_pill_router, "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let pill_router = |ids: &[&str]| -> PillRouter {
            let models: serde_json::Map<String, serde_json::Value> = ids.iter().map(|id| ((*id).to_owned(), serde_json::json!({ "id": id, "wires": ["openai_responses"] }))).collect();
            serde_json::from_value(serde_json::json!({ "url": "http://127.0.0.1:8317", "models": models })).unwrap()
        };
        let routing = Routing::default();

        // Codex: a hidden model a member named for Codex, an API key serving it besides.
        let terra = row("gpt-6.1-terra", &["codex"], false);
        let router = key("router", &["gpt-6.1-terra"]);
        let hiding = |catalog: serde_json::Value| sign_in("Codex", "codex", &["gpt-6-sol"], catalog, &["gpt-6.1-terra"]);
        let accounts = [hiding(serde_json::json!({})), router.clone()];
        assert!(!off_own_sign_in("codex", &terra, &routing, &accounts, None), "hidden: its plan serves it");
        // Switched off in its catalog (not refused): hidden no longer counts.
        let off = serde_json::json!({ "gpt-6.1-terra": { "id": "gpt-6.1-terra", "source": "discovered", "enabled": false, "caps": caps } });
        let accounts = [hiding(off), router.clone()];
        assert!(off_own_sign_in("codex", &terra, &routing, &accounts, None), "hidden but switched off");
        // On again: served once more.
        let on = serde_json::json!({ "gpt-6.1-terra": { "id": "gpt-6.1-terra", "source": "discovered", "enabled": true, "caps": caps } });
        let accounts = [hiding(on), router];
        assert!(!off_own_sign_in("codex", &terra, &routing, &accounts, None), "hidden and on");

        // Muse Code: its sign-in hides an image model pill-router also carries.
        let muse = sign_in("Muse", "muse", &["muse-spark-1.3"], serde_json::json!({}), &["muse-image-1.0", "assetgen-2"]);
        let accounts = [muse];
        let pr = pill_router(&["muse-image-1.0", "assetgen-2"]);
        for (model, from_pill_router) in [("muse-image-1.0", true), ("muse-image-1.0", false), ("assetgen-2", true)] {
            let image = row(model, &[], from_pill_router);
            assert!(off_own_sign_in("muse", &image, &routing, &accounts, Some(&pr)), "{model} (pill-router's own: {from_pill_router})");
            // Named for Muse Code by a member, still never served by the sign-in's hiding alone.
            let named = row(model, &["muse"], from_pill_router);
            assert!(off_own_sign_in("muse", &named, &routing, &accounts, Some(&pr)), "{model} named for Muse Code");
        }
        // Its own chat model: served.
        assert!(!off_own_sign_in("muse", &row("muse-spark-1.3", &[], false), &routing, &accounts, Some(&pr)));
    }

    /// pill-router's `input` block made plain: canonical modalities in
    /// order, limits of 0 dropped, MIME lists only for media and checked,
    /// tiers bounded; a model synced before it says none.
    #[test]
    fn a_routed_models_input_is_made_plain_and_older_ones_read_back() {
        let said = PillRouterInput {
            modalities: vec!["video".into(), "text".into(), "document".into(), "image".into(), "pdf".into(), "file".into()],
            limits: PillRouterInputLimits { inline_max_bytes: Some(0), max_parts: Some(3) },
            mime: BTreeMap::from([
                ("Audio".to_owned(), vec![" audio/WAV ".into(), "audio/wav".into(), "bad mime".into(), "nomime".into()]),
                ("text".to_owned(), vec!["text/plain".into()]),
                ("video".to_owned(), vec![]),
            ]),
            tiers: (0..40).map(|n| PillRouterInputTier { kind: " api ".into(), provider: format!("api:{n}"), dialect: Some("  ".into()), modalities: vec!["IMAGE".into()], source: "x".repeat(500) }).collect(),
        };
        let plain = said.normalized();
        assert_eq!(plain.modalities, ["text", "image", "pdf", "video"]);
        assert_eq!(plain.limits, PillRouterInputLimits { inline_max_bytes: None, max_parts: Some(3) });
        assert_eq!(plain.mime, BTreeMap::from([("audio".to_owned(), vec!["audio/wav".to_owned()])]));
        assert_eq!(plain.tiers.len(), PILL_ROUTER_LIST_MOST);
        assert_eq!((plain.tiers[0].kind.as_str(), plain.tiers[0].dialect.as_deref(), plain.tiers[0].modalities.as_slice(), plain.tiers[0].source.len()), ("api", None, &["image".to_owned()][..], PILL_ROUTER_LABEL_MOST));
        assert_eq!(plain.normalized(), plain, "plain stays plain");
        // Control characters never kept, in a label or a MIME type.
        let odd = PillRouterInput {
            modalities: vec!["pdf".into()],
            mime: BTreeMap::from([("pdf".to_owned(), vec!["application/\u{7}pdf".into(), "application/pdf\n".into()])]),
            tiers: vec![PillRouterInputTier { kind: "sub\u{1b}[31mscription".into(), provider: "claude\u{0}_code".into(), dialect: Some("gemini\r_native".into()), modalities: vec![], source: "probe\t".into() }],
            ..PillRouterInput::default()
        }
        .normalized();
        assert_eq!(odd.mime["pdf"], ["application/pdf"]);
        let tier = &odd.tiers[0];
        assert_eq!((tier.kind.as_str(), tier.provider.as_str(), tier.dialect.as_deref(), tier.source.as_str()), ("sub[31mscription", "claude_code", Some("gemini_native"), "probe"));
        assert!(plain.takes("pdf") && !plain.takes("audio") && plain.mimes("audio").is_some() && plain.mimes("video").is_none());
        // A control character that hid whitespace leaves none at either end.
        assert_eq!(label("\u{7} x"), "x");
        assert_eq!(label(" x \u{1b}"), "x");
        assert_eq!(label(&format!("{} y", "a".repeat(PILL_ROUTER_LABEL_MOST - 1))), "a".repeat(PILL_ROUTER_LABEL_MOST - 1), "a cut never ends on a space");
        // Synced before pill-router said its input: none, and none written.
        let old: PillRouterModel = serde_json::from_value(serde_json::json!({ "id": "claude-opus-5-5", "wires": ["anthropic"] })).unwrap();
        assert_eq!(old.input, None);
        assert!(serde_json::to_value(&old).unwrap().get("input").is_none());
        let with = PillRouterModel { input: Some(plain.clone()), ..old };
        let back: PillRouterModel = serde_json::from_value(serde_json::to_value(&with).unwrap()).unwrap();
        assert_eq!(back, with);
    }
}
