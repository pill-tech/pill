//! The Pill Sandbox Plugin API's answers as types, v1 through v1.4. Every
//! v1.1, v1.2, v1.3 and v1.4 addition is optional and left out when empty, so what a
//! plugin says stays readable by a hub that predates it: a v1 hub refuses
//! a `fields` key it does not know, and ignores keys it does not read.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The spec's API version.
pub const API: u32 = 1;

/// `describe`: the handshake, with no network and no key needed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Describe {
    pub api: u32,
    /// The provider's name as pill shows it (`boat.dev`).
    pub name: String,
    /// The environment variables its key is declared under (a hub reads
    /// none as none).
    #[serde(default)]
    pub secrets: Vec<String>,
    /// Where an account and its key are made (`https://`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_url: Option<String>,
    /// The optional options `create` takes: `project`, `ttl`; v1.1 `from`,
    /// `inbound`, `isolated`; v1.2 `size`, `vcpu`, `ram_gb`, `gpu`; v1.3
    /// `os` (`create --os <linux|macos>`). A hub
    /// passes only those it knows and the plugin declares.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub create: Vec<String>,
    pub fields: Fields,
    /// v1.1, outside `fields`: what its sandboxes can do for threads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
    /// v1.2: the sizes its sandboxes come in, and their ceilings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<DescribeResources>,
    /// The account's plan, as plugins say one (passed through as given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<Value>,
}

/// The v1 fields a provider reports. Every one is said, true or false:
/// these are all a v1 hub knows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fields {
    #[serde(default)]
    pub active_count: bool,
    #[serde(default)]
    pub live_sandboxes: bool,
    #[serde(default)]
    pub owning_thread: bool,
    #[serde(default)]
    pub image: bool,
    #[serde(default)]
    pub age: bool,
    #[serde(default)]
    pub resources: bool,
    #[serde(default)]
    pub stop_action: bool,
    #[serde(default)]
    pub warm_bases: bool,
}

/// v1.1: what a provider's sandboxes can do for a thread.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    #[serde(default)]
    pub endpoint: bool,
    #[serde(default)]
    pub resume: bool,
    /// Its most closed `--inbound` mode, when it has one (needs `inbound`
    /// in `create`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_inbound: Option<String>,
    /// v1.2: its edge reaches a sandbox's server only when it listens on
    /// every interface (`0.0.0.0`), never on loopback alone: the hub starts
    /// a thread's server so. Left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bind_all_interfaces: bool,
    /// v1.4: it takes `endpoint-revoke -- <id> --port <p> [--public]`, which
    /// ends the links to one port early. Left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub endpoint_revoke: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// v1.2 `describe.resources`: named sizes, and/or numeric ceilings, and
/// the GPUs a sandbox may have. Empty parts are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DescribeResources {
    /// Discrete sizes, smallest first (`create --size <name>`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sizes: Vec<SizeTier>,
    /// What a sandbox may ask at most (`create --vcpu` / `--ram-gb`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_vcpu: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_ram_gb: Option<u32>,
    /// What a sandbox gets when it asks for no size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_vcpu: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_ram_gb: Option<u32>,
    /// GPU types `create --gpu` takes (`T4`, `A100`, ...): none on a
    /// CPU-only provider.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gpus: Vec<String>,
    /// v1.3: its macOS sandboxes (`create --os macos`), when it has them.
    /// Left out by a Linux-only provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos: Option<DescribeMacos>,
    /// The templates its Linux sandboxes start from by name (`create
    /// --image <template>`), as it offers them: none on a provider that
    /// names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<String>,
}

/// v1.3 `describe.resources.macos`: what a provider's macOS sandboxes are.
/// Dedicated Apple Silicon, so never sized by `--size`, `--vcpu` or
/// `--ram-gb`: what one comes with is said here, where it is fixed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DescribeMacos {
    /// The least a macOS sandbox bills for, in hours (Apple's licence
    /// holds a Mac to 24).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_lease_hours: Option<u32>,
    /// Its CPUs and GiB of RAM, where every one is the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vcpu: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_gb: Option<u32>,
    /// Full Xcode (and the iOS Simulator) comes with it; false: the
    /// Command Line Tools alone.
    #[serde(default, skip_serializing_if = "is_false")]
    pub xcode_preinstalled: bool,
}

impl DescribeResources {
    /// The size named `name`, if the provider has one.
    pub fn size(&self, name: &str) -> Option<&SizeTier> {
        self.sizes.iter().find(|s| s.name == name)
    }
}

/// One named size: its CPUs and GiB of RAM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeTier {
    pub name: String,
    pub vcpu: u32,
    pub ram_gb: u32,
}

impl SizeTier {
    pub fn new(name: &str, vcpu: u32, ram_gb: u32) -> SizeTier {
        SizeTier { name: name.to_owned(), vcpu, ram_gb }
    }
}

/// `endpoint`'s answer: a port on an HTTPS URL. Private unless `public`:
/// then its key is in the URL (`?_token=`) or, v1.2, in `headers` the hub
/// sends on every request to it. Its `Debug` never shows a header's value.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointAnswer {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    pub public: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// v1.4: when the link stops working, in milliseconds since 1970. Left
    /// out when the provider sets no time, or says none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// v1.4: what ends it, as a short word (`1..=32` of `[a-z0-9_-]`):
    /// `ttl`, `until_stopped`, `until_revoked`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifetime: Option<String>,
}

/// v1.4 `endpoint-revoke`'s answer: no link to the port made before works
/// now. `was_open`: whether there was one to end (false on a second ask:
/// revoking is idempotent).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointRevokeAnswer {
    pub port: u16,
    pub public: bool,
    pub revoked: bool,
    pub was_open: bool,
}

impl std::fmt::Debug for EndpointAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let headers: Vec<&str> = self.headers.keys().map(String::as_str).collect();
        f.debug_struct("EndpointAnswer").field("url", &crate::redact_url_tokens(&self.url)).field("port", &self.port).field("public", &self.public).field("headers", &headers).field("expires_at", &self.expires_at).field("lifetime", &self.lifetime).finish()
    }
}

/// Headers a private endpoint may never set: the hub's own, and those that
/// make the connection what it is.
pub const FORBIDDEN_ENDPOINT_HEADERS: &[&str] = &["x-pill-sandbox-secret", "host", "upgrade", "connection", "content-length", "transfer-encoding", "keep-alive", "te", "trailer"];

/// Whether `name` is a header a private endpoint may ask the hub to send:
/// a token of letters, digits and `-`, none of the forbidden ones nor a
/// `Sec-WebSocket-*` or `Proxy-*`.
pub fn endpoint_header_allowed(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.is_empty() && name.len() <= 100 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !FORBIDDEN_ENDPOINT_HEADERS.contains(&lower.as_str()) && !lower.starts_with("sec-websocket-") && !lower.starts_with("proxy-")
}

impl EndpointAnswer {
    /// Every header value: secrets shown on success alone, in this answer
    /// on stdout for the hub. Never give them to [`crate::finish`], which
    /// hides its secrets on success too; scrub any failure that may hold
    /// one with [`crate::Fail::scrub`].
    pub fn secrets(&self) -> Vec<&str> {
        self.headers.values().map(String::as_str).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_v1_describe_says_no_v1_2_keys() {
        let d = Describe { api: API, name: "x".into(), secrets: vec!["X_KEY".into()], setup_url: None, create: vec![], fields: Fields::default(), capabilities: None, resources: None, tier: None };
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v, json!({ "api": 1, "name": "x", "secrets": ["X_KEY"], "fields": { "active_count": false, "live_sandboxes": false, "owning_thread": false, "image": false, "age": false, "resources": false, "stop_action": false, "warm_bases": false } }));
        assert_eq!(serde_json::from_value::<Describe>(v).unwrap(), d);
    }

    #[test]
    fn a_describe_the_hub_takes_reads() {
        // No `secrets`, and `capabilities` saying neither: the hub takes both.
        // `closed_inbound` needs `inbound` in `create` (hub `sandboxes.rs`).
        let d: Describe = serde_json::from_value(json!({ "api": 1, "name": "x", "create": ["inbound"], "fields": {}, "capabilities": { "closed_inbound": "closed" } })).unwrap();
        assert!(d.secrets.is_empty());
        assert_eq!(d.create, ["inbound"]);
        assert_eq!(d.capabilities, Some(Capabilities { endpoint: false, resume: false, closed_inbound: Some("closed".into()), bind_all_interfaces: false, endpoint_revoke: false }));
        // v1.2's bind is said only when true, and read back.
        let all = Capabilities { endpoint: true, bind_all_interfaces: true, ..Capabilities::default() };
        assert_eq!(serde_json::to_value(&all).unwrap(), json!({ "endpoint": true, "resume": false, "bind_all_interfaces": true }));
        assert!(!serde_json::to_string(&Capabilities::default()).unwrap().contains("bind_all"));
    }

    #[test]
    fn v1_4_revoke_is_said_only_where_it_is() {
        let can = Capabilities { endpoint: true, endpoint_revoke: true, ..Capabilities::default() };
        assert_eq!(serde_json::to_value(&can).unwrap(), json!({ "endpoint": true, "resume": false, "endpoint_revoke": true }));
        assert!(!serde_json::to_string(&Capabilities::default()).unwrap().contains("revoke"));
        assert!(!serde_json::from_value::<Capabilities>(json!({ "endpoint": true })).unwrap().endpoint_revoke);
        let done = EndpointRevokeAnswer { port: 3000, public: false, revoked: true, was_open: false };
        assert_eq!(serde_json::to_value(&done).unwrap(), json!({ "port": 3000, "public": false, "revoked": true, "was_open": false }));
    }

    #[test]
    fn resources_leave_out_what_is_empty() {
        let r = DescribeResources { sizes: vec![SizeTier::new("small", 2, 4)], default_vcpu: Some(2), ..Default::default() };
        assert_eq!(serde_json::to_value(&r).unwrap(), json!({ "sizes": [{ "name": "small", "vcpu": 2, "ram_gb": 4 }], "default_vcpu": 2 }));
        assert_eq!(r.size("small").map(|s| s.vcpu), Some(2));
        assert!(r.size("large").is_none());
        let gpu: DescribeResources = serde_json::from_value(json!({ "max_vcpu": 8, "max_ram_gb": 32, "gpus": ["T4", "H100"] })).unwrap();
        assert_eq!((gpu.max_vcpu, gpu.gpus.len(), gpu.sizes.len()), (Some(8), 2, 0));
        assert!(gpu.macos.is_none() && !serde_json::to_string(&gpu).unwrap().contains("macos"), "v1.3's macos is left out when none");
    }

    #[test]
    fn templates_are_said_only_where_they_are() {
        let named = DescribeResources { templates: vec!["t3os".into(), "minimal".into()], ..Default::default() };
        assert_eq!(serde_json::to_value(&named).unwrap(), json!({ "templates": ["t3os", "minimal"] }));
        assert_eq!(serde_json::from_value::<DescribeResources>(json!({ "templates": ["t3os", "minimal"] })).unwrap(), named);
        assert!(serde_json::from_value::<DescribeResources>(json!({ "max_vcpu": 8 })).unwrap().templates.is_empty());
        assert!(!serde_json::to_string(&DescribeResources::default()).unwrap().contains("templates"));
    }

    #[test]
    fn v1_3_macos_is_said_only_where_it_is() {
        let mac = DescribeResources { macos: Some(DescribeMacos { min_lease_hours: Some(24), vcpu: Some(12), ram_gb: Some(16), xcode_preinstalled: false }), ..Default::default() };
        assert_eq!(serde_json::to_value(&mac).unwrap(), json!({ "macos": { "min_lease_hours": 24, "vcpu": 12, "ram_gb": 16 } }));
        let xcode: DescribeResources = serde_json::from_value(json!({ "macos": { "min_lease_hours": 24, "xcode_preinstalled": true } })).unwrap();
        assert_eq!(xcode.macos, Some(DescribeMacos { min_lease_hours: Some(24), vcpu: None, ram_gb: None, xcode_preinstalled: true }));
        let bare: DescribeResources = serde_json::from_value(json!({ "macos": {} })).unwrap();
        assert_eq!(bare.macos, Some(DescribeMacos::default()), "an empty macos still says it has them");
    }

    #[test]
    fn an_endpoint_s_headers_are_secrets_never_shown() {
        let plain = EndpointAnswer { url: "https://a".into(), port: Some(80), public: true, headers: BTreeMap::new(), expires_at: None, lifetime: None };
        assert_eq!(serde_json::to_string(&plain).unwrap(), r#"{"url":"https://a","port":80,"public":true}"#);
        let private = EndpointAnswer { url: "https://a?_token=t0k3n".into(), port: None, public: false, headers: [("X-Preview-Token".to_owned(), "hdr-s3cr3t".to_owned())].into(), expires_at: None, lifetime: None };
        let shown = format!("{private:?}");
        assert!(!shown.contains("hdr-s3cr3t") && !shown.contains("t0k3n") && shown.contains("X-Preview-Token"), "{shown}");
        assert_eq!(private.secrets(), ["hdr-s3cr3t"]);
        assert_eq!(serde_json::to_value(&private).unwrap()["headers"], json!({ "X-Preview-Token": "hdr-s3cr3t" }));
        // v1.4's times are no secret: shown, and left out when none.
        let timed = EndpointAnswer { expires_at: Some(1_800_000_000_000), lifetime: Some("ttl".into()), ..private };
        let shown = format!("{timed:?}");
        assert!(shown.contains("1800000000000") && shown.contains("ttl") && !shown.contains("hdr-s3cr3t") && !shown.contains("t0k3n"), "{shown}");
        let said = serde_json::to_value(&timed).unwrap();
        assert_eq!((said["expires_at"].as_i64(), said["lifetime"].as_str()), (Some(1_800_000_000_000), Some("ttl")));
        let before: EndpointAnswer = serde_json::from_value(json!({ "url": "https://a", "public": false })).unwrap();
        assert_eq!((before.expires_at, before.lifetime), (None, None), "a plugin before v1.4 says neither");
        for ok in ["X-Daytona-Preview-Token", "Authorization", "x-e2b-traffic-access-token"] {
            assert!(endpoint_header_allowed(ok), "{ok}");
        }
        for bad in ["", "Host", "UPGRADE", "connection", "X-Pill-Sandbox-Secret", "Sec-WebSocket-Key", "Content-Length", "Transfer-Encoding", "Keep-Alive", "TE", "Trailer", "Proxy-Authorization", "a b", "a:b", "a\r\nb"] {
            assert!(!endpoint_header_allowed(bad), "{bad:?}");
        }
    }
}
