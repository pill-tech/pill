//! The gateway tunnel: a cloud thread sandbox's model requests, carried to
//! the hub's `pill-gateway` over the sandbox's one WebSocket.
//!
//! A sandbox holds no API key. `pill-node sandbox-server` listens on a
//! loopback port inside the sandbox and points every harness's gateway
//! address there. Each HTTP request a harness makes to it becomes frames on
//! the WebSocket the hub dialled ([`crate::wire::NodeFrame`]); the hub sends
//! it to its own local gateway and streams the answer back
//! ([`crate::wire::HubFrame`]), chunk by chunk, so a server-sent event
//! stream reaches the harness as it is made.
//!
//! Node to hub, under one `req_id` the node chose:
//! - [`GatewayHttpReq`]: method, path, headers, and the body inline when it
//!   is small ([`REQ_INLINE_MAX`]);
//! - [`GatewayHttpReqChunk`] ... [`GatewayHttpReqEnd`]: a larger body, in
//!   pieces of at most [`REQ_CHUNK`] bytes, never one frame of many MiB;
//! - [`GatewayHttpCancel`]: the harness went away.
//!
//! Hub to node: [`GatewayHttpHead`] once, [`GatewayHttpChunk`] as bytes
//! come, [`GatewayHttpEnd`] last (clean, or with the error).
//!
//! Both ends use the same checks: [`check_path`] (only a path on the
//! gateway's own origin, never another host), [`check_method`] and
//! [`strip_hop_by_hop`]. Bodies cross as standard base64 ([`b64_encode`]).
//!
//! A frame's `Debug` never prints a header that carries a credential, a
//! query string (Gemini's `?key=` carries one) nor a body: a turn's gateway
//! token is in `authorization`, or in the query.

use serde::{Deserialize, Serialize};

/// The wire feature both ends say when they carry the tunnel's frames.
pub const GATEWAY_TUNNEL_FEATURE: &str = "gateway_tunnel";

/// A request body up to this size travels inside [`GatewayHttpReq`].
pub const REQ_INLINE_MAX: usize = 256 * 1024;
/// A larger body travels in pieces of this size at most.
pub const REQ_CHUNK: usize = 256 * 1024;
/// The largest request body tunnelled (a model provider's own cap is about
/// 32 MB; a prompt with images and tools is a few MB). Larger: `413`.
pub const REQ_BODY_MAX: usize = 32 * 1024 * 1024;
/// The hub reads the gateway's answer in pieces of this size at most.
pub const RESP_CHUNK: usize = 64 * 1024;
/// The most requests in flight through one sandbox's tunnel at once.
pub const MAX_IN_FLIGHT: usize = 64;
/// The longest path and query passed on.
pub const PATH_MAX: usize = 8 * 1024;
/// The most headers on one request or answer.
pub const HEADERS_MAX: usize = 128;

/// The methods passed on. Anything else (`CONNECT`, `TRACE`) is refused.
pub const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

/// Headers that belong to one hop and are never passed on, both ways.
/// `host` is the gateway's own; `content-length` is set again by whoever
/// sends the body.
pub const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "trailers",
    "transfer-encoding",
    "upgrade",
    "host",
];

/// Header names whose values a frame's `Debug` never prints.
const SECRET_HEADERS: &[&str] = &["authorization", "proxy-authorization", "x-api-key", "api-key", "cookie", "set-cookie", "x-goog-api-key"];

/// A harness's HTTP request, node to hub.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct GatewayHttpReq {
    pub req_id: String,
    pub method: String,
    /// Starts with `/`: a path on the gateway's origin ([`check_path`]).
    pub path_and_query: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    /// The whole body, base64, when it is not chunked.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body_b64: String,
    /// The body follows in [`GatewayHttpReqChunk`] frames and ends with
    /// [`GatewayHttpReqEnd`]; `body_b64` is then empty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub body_chunked: bool,
}

/// One piece of a chunked request body, node to hub, in order.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct GatewayHttpReqChunk {
    pub req_id: String,
    pub data_b64: String,
}

/// A chunked request body is whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GatewayHttpReqEnd {
    pub req_id: String,
}

/// The harness went away (or the body could not be read): the hub stops
/// the request to the gateway.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GatewayHttpCancel {
    pub req_id: String,
}

/// The gateway's status and headers, hub to node, once per request.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct GatewayHttpHead {
    pub req_id: String,
    pub status: u16,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

/// Bytes of the gateway's answer, hub to node, as they came.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct GatewayHttpChunk {
    pub req_id: String,
    pub data_b64: String,
}

/// The answer is over: whole (`error` none), or cut by the error given.
/// Without a [`GatewayHttpHead`] before it, the request failed outright.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GatewayHttpEnd {
    pub req_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

struct Headers<'a>(&'a [(String, String)]);

impl std::fmt::Debug for Headers<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|(name, value)| {
                let shown = if is_secret_header(name) { "…" } else { value.as_str() };
                (name.as_str(), shown)
            }))
            .finish()
    }
}

/// The path with any query left out (`/v1/x?…`): a query may carry a key.
fn redact_query(path_and_query: &str) -> String {
    match path_and_query.split_once('?') {
        Some((path, _)) => format!("{path}?…"),
        None => path_and_query.to_owned(),
    }
}

/// The most base64 characters `bytes` bytes take, padded: what is checked
/// before a body or piece is decoded, so an oversized one is never decoded.
pub const fn b64_max_len(bytes: usize) -> usize {
    bytes.div_ceil(3) * 4
}

/// Whether a header's value is a credential, never printed.
pub fn is_secret_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_HEADERS.contains(&name.as_str()) || name.contains("token") || name.contains("secret")
}

impl std::fmt::Debug for GatewayHttpReq {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayHttpReq")
            .field("req_id", &self.req_id)
            .field("method", &self.method)
            .field("path", &redact_query(&self.path_and_query))
            .field("headers", &Headers(&self.headers))
            .field("body_b64_len", &self.body_b64.len())
            .field("body_chunked", &self.body_chunked)
            .finish()
    }
}

impl std::fmt::Debug for GatewayHttpReqChunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayHttpReqChunk").field("req_id", &self.req_id).field("data_b64_len", &self.data_b64.len()).finish()
    }
}

impl std::fmt::Debug for GatewayHttpHead {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayHttpHead").field("req_id", &self.req_id).field("status", &self.status).field("headers", &Headers(&self.headers)).finish()
    }
}

impl std::fmt::Debug for GatewayHttpChunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayHttpChunk").field("req_id", &self.req_id).field("data_b64_len", &self.data_b64.len()).finish()
    }
}

/// Whether `name` is a hop-by-hop header ([`HOP_BY_HOP`]).
pub fn is_hop_by_hop(name: &str) -> bool {
    HOP_BY_HOP.iter().any(|hop| hop.eq_ignore_ascii_case(name))
}

/// The headers `Connection` names (its values, `connection`): that
/// connection's alone, as those of [`HOP_BY_HOP`] are (RFC 9110, 7.6.1). In
/// lower case; a value that is no text names what it can be read to.
pub fn connection_names<'a>(connection: impl IntoIterator<Item = &'a [u8]>) -> Vec<String> {
    connection
        .into_iter()
        .flat_map(|value| String::from_utf8_lossy(value).split(',').map(|token| token.trim().to_ascii_lowercase()).collect::<Vec<_>>())
        .filter(|token| !token.is_empty())
        .collect()
}

/// Whether the header `name` is one connection's and goes no further, `named`
/// being what [`connection_names`] gave: told of each header by itself,
/// however many there are.
pub fn is_one_hop(name: &str, named: &[String]) -> bool {
    is_hop_by_hop(name) || named.iter().any(|token| token.eq_ignore_ascii_case(name))
}

/// The headers without the hop-by-hop ones, nor any the `connection`
/// header names, nor `content-length` (the sender sets its own), nor any
/// whose name or value is not plain header text. At most [`HEADERS_MAX`].
pub fn strip_hop_by_hop(headers: &[(String, String)]) -> Vec<(String, String)> {
    let named = connection_names(headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case("connection")).map(|(_, value)| value.as_bytes()));
    headers
        .iter()
        .filter(|(name, value)| {
            !is_one_hop(name, &named)
                && !name.eq_ignore_ascii_case("content-length")
                && is_token(name)
                && !value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0)
        })
        .take(HEADERS_MAX)
        .cloned()
        .collect()
}

/// An HTTP header name: RFC 9110 token characters only.
fn is_token(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// Whether `method` is one the tunnel passes on ([`METHODS`]).
pub fn check_method(method: &str) -> Result<(), String> {
    if METHODS.contains(&method) { Ok(()) } else { Err(format!("method {method:?} is not passed to the gateway")) }
}

/// Whether `path` may be sent to the gateway: a path on its own origin and
/// nothing else. It starts with one `/`; it holds no scheme or authority
/// (`//host`, `http://`, `@`), no `..` segment, plain or percent-encoded,
/// no backslash, no control character, space or fragment, and only ASCII.
pub fn check_path(path: &str) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("path refused: {why}"));
    if path.is_empty() || path.len() > PATH_MAX {
        return refuse("empty or too long");
    }
    if !path.starts_with('/') {
        return refuse("it does not start with /");
    }
    if path.starts_with("//") {
        return refuse("it names a host");
    }
    if !path.bytes().all(|b| b.is_ascii_graphic()) {
        return refuse("it holds a control character, a space or a non-ASCII byte");
    }
    if path.contains('\\') || path.contains('#') || path.contains('@') {
        return refuse("it holds \\, # or @");
    }
    if path.contains("://") {
        return refuse("it names a scheme");
    }
    let only_path = path.split('?').next().unwrap_or_default();
    let lower = path.to_ascii_lowercase();
    // `..` as a segment, or encoded: `%2e`, `%2f` and `%5c` are refused
    // outright, so no decoding on the far side makes a path of them.
    if lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") || lower.contains("%00") {
        return refuse("it holds an encoded dot, slash or backslash");
    }
    if only_path.split('/').any(|segment| segment == ".." || segment == ".") {
        return refuse("it holds a . or .. segment");
    }
    Ok(())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64, padded.
pub fn b64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Standard base64, padded or not; anything else is an error.
pub fn b64_decode(text: &str) -> Result<Vec<u8>, String> {
    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    }
    let text = text.trim_end_matches('=').as_bytes();
    if text.len() % 4 == 1 {
        return Err("base64 of a length no bytes encode".into());
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for chunk in text.chunks(4) {
        let mut n = 0u32;
        for (i, c) in chunk.iter().enumerate() {
            let v = value(*c).ok_or_else(|| format!("a byte that is not base64: {c:#04x}"))?;
            n |= v << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{HubFrame, NodeFrame};

    #[test]
    fn base64_matches_the_standard_vectors_and_round_trips() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(b64_encode(plain.as_bytes()), coded);
            assert_eq!(b64_decode(coded).unwrap(), plain.as_bytes());
        }
        let all: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
        assert_eq!(b64_decode(&b64_encode(&all)).unwrap(), all);
        assert!(b64_decode("Zm9v!").is_err());
        assert!(b64_decode("Z").is_err());
    }

    #[test]
    fn only_a_path_on_the_gateways_own_origin_passes() {
        for good in ["/", "/v1/messages", "/v1/messages?beta=true", "/v1beta/models/gemini:streamGenerateContent?alt=sse", "/v1/chat/completions"] {
            assert!(check_path(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "v1/messages",
            "//evil.example/x",
            "http://evil.example/x",
            "https://evil.example",
            "/a/../b",
            "/..",
            "/./a",
            "/%2e%2e/admin",
            "/a%2Fb",
            "/a\\b",
            "/a@evil.example",
            "/a#frag",
            "/a b",
            "/a\r\nHost: evil",
            "/é",
            "/http://x",
        ] {
            assert!(check_path(bad).is_err(), "{bad:?} passed");
        }
        assert!(check_path(&format!("/{}", "a".repeat(PATH_MAX))).is_err());
        assert!(check_method("POST").is_ok());
        assert!(check_method("CONNECT").is_err() && check_method("post").is_err());
    }

    #[test]
    fn hop_by_hop_headers_and_those_connection_names_are_stripped() {
        let headers: Vec<(String, String)> = [
            ("Host", "127.0.0.1:1"),
            ("Connection", "keep-alive, X-Drop-Me"),
            ("X-Drop-Me", "1"),
            ("Transfer-Encoding", "chunked"),
            ("Content-Length", "12"),
            ("Authorization", "Bearer turn-token"),
            ("anthropic-version", "2023-06-01"),
            ("Content-Type", "application/json"),
            ("Bad Name", "x"),
            ("X-Split", "a\r\nInjected: 1"),
            ("Upgrade", "websocket"),
            ("TE", "trailers"),
        ]
        .into_iter()
        .map(|(n, v)| (n.to_owned(), v.to_owned()))
        .collect();
        let kept = strip_hop_by_hop(&headers);
        let names: Vec<&str> = kept.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Authorization", "anthropic-version", "Content-Type"]);

        let named = connection_names([&b"close, X-One"[..], b" ,\xff, x-two "]);
        for one in ["x-one", "X-Two", "connection", "TE", "upgrade", "trailers"] {
            assert!(is_one_hop(one, &named), "{one}");
        }
        for on in ["x-three", "content-length", "authorization", ""] {
            assert!(!is_one_hop(on, &named), "{on}");
        }
    }

    #[test]
    fn the_frames_cross_whole_and_an_older_end_reads_them_as_unknown() {
        let req = NodeFrame::GatewayHttpReq(GatewayHttpReq {
            req_id: "r1".into(),
            method: "POST".into(),
            path_and_query: "/v1/messages".into(),
            headers: vec![("authorization".into(), "Bearer sk-secret-token".into())],
            body_b64: b64_encode(b"{}"),
            body_chunked: false,
        });
        let text = serde_json::to_string(&req).unwrap();
        assert!(text.contains("\"frame\":\"gateway_http_req\""), "{text}");
        assert_eq!(serde_json::from_str::<NodeFrame>(&text).unwrap(), req);
        // Never in a log line.
        let shown = format!("{req:?}");
        assert!(!shown.contains("sk-secret-token"), "{shown}");
        // Nor a key in the query, nor a proxy credential.
        let gemini = GatewayHttpReq {
            req_id: "r2".into(),
            method: "POST".into(),
            path_and_query: "/v1beta/models/g:streamGenerateContent?alt=sse&key=secret123".into(),
            headers: vec![("Proxy-Authorization".into(), "Basic cHJveHk6c2VjcmV0".into())],
            body_b64: String::new(),
            body_chunked: false,
        };
        let shown = format!("{gemini:?}");
        assert!(!shown.contains("secret123") && !shown.contains("alt=sse") && !shown.contains("cHJveHk6c2VjcmV0"), "{shown}");
        assert!(shown.contains("/v1beta/models/g:streamGenerateContent?…"), "{shown}");
        assert_eq!(b64_max_len(REQ_CHUNK), b64_encode(&vec![0u8; REQ_CHUNK]).len());
        assert_eq!(b64_max_len(1), 4);
        assert_eq!(b64_max_len(0), 0);
        for frame in [
            NodeFrame::GatewayHttpReqChunk(GatewayHttpReqChunk { req_id: "r1".into(), data_b64: "AA==".into() }),
            NodeFrame::GatewayHttpReqEnd(GatewayHttpReqEnd { req_id: "r1".into() }),
            NodeFrame::GatewayHttpCancel(GatewayHttpCancel { req_id: "r1".into() }),
        ] {
            let text = serde_json::to_string(&frame).unwrap();
            assert_eq!(serde_json::from_str::<NodeFrame>(&text).unwrap(), frame);
        }
        for frame in [
            HubFrame::GatewayHttpHead(GatewayHttpHead { req_id: "r1".into(), status: 200, headers: vec![("content-type".into(), "text/event-stream".into())] }),
            HubFrame::GatewayHttpChunk(GatewayHttpChunk { req_id: "r1".into(), data_b64: b64_encode(b"data: 1\n\n") }),
            HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: "r1".into(), error: None }),
            HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: "r1".into(), error: Some("upstream reset".into()) }),
        ] {
            let text = serde_json::to_string(&frame).unwrap();
            assert_eq!(serde_json::from_str::<HubFrame>(&text).unwrap(), frame);
            // A node from before the tunnel passes over it.
            let older = text.replace("gateway_http_", "gateway_http_from_a_later_version_");
            assert_eq!(serde_json::from_str::<HubFrame>(&older).unwrap(), HubFrame::Unknown);
        }
        assert!(crate::wire::WIRE_FEATURES.contains(&GATEWAY_TUNNEL_FEATURE));
    }
}
