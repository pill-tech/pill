//! The Pill Sandbox Plugin API's answers as types, v1 through v1.7. Every
//! v1.1 to v1.7 addition is optional and left out when empty, so what a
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
    /// `os` (`create --os <linux|macos>`; v1.6 `windows`, `android`); v1.7
    /// `endpoint_port` (left out by a plugin with no `endpoint`). A hub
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
    /// v1.5: a `resume` of a sandbox that runs already moves the time its
    /// provider stops it at on from now, so the hub asks one now and then
    /// for a thread's sandbox in use. Left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub renew: bool,
    /// v1.6: it runs its sandboxes' screens: `screen-start`,
    /// `screen-action`, `screen-takeover` and `screen-stop`. Left out when
    /// false, as the two below.
    #[serde(default, skip_serializing_if = "is_false")]
    pub screen: bool,
    /// v1.6: `screen-stream` and `screen-stream-revoke`: a signed address
    /// that shows a screen in a frame.
    #[serde(default, skip_serializing_if = "is_false")]
    pub screen_stream: bool,
    /// v1.6: `screen-vnc`: where a screen's VNC is reached, for the hub.
    #[serde(default, skip_serializing_if = "is_false")]
    pub screen_vnc: bool,
    /// v1.7: `daemon`: it stays running and takes its commands as frames
    /// ([`DaemonRequest`]). Left out when false, as the one below.
    #[serde(default, skip_serializing_if = "is_false")]
    pub daemon: bool,
    /// v1.7: `upload-tar` (`upload_tar` in the daemon): an archive unpacked
    /// into a folder of a sandbox in one call.
    #[serde(default, skip_serializing_if = "is_false")]
    pub upload_tar: bool,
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
    pub default_ram_gb: Option<RamGb>,
    /// GPU types `create --gpu` takes (`T4`, `A100`, ...): none on a
    /// CPU-only provider.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gpus: Vec<String>,
    /// v1.3: its macOS sandboxes (`create --os macos`), when it has them.
    /// Left out by a Linux-only provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos: Option<DescribeMacos>,
    /// v1.6: its Windows sandboxes (`create --os windows`), when it has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<DescribeWindows>,
    /// v1.6: its Android sandboxes (`create --os android`), when it has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android: Option<DescribeAndroid>,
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

/// v1.6 `describe.resources.windows`: what a provider's Windows sandboxes
/// are. They come in sizes of their own, named as `create --size` takes
/// them, smallest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DescribeWindows {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sizes: Vec<SizeTier>,
    /// What one asked no size gets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_vcpu: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_ram_gb: Option<u32>,
    /// A Windows licence is billed on top of its CPUs and RAM.
    #[serde(default, skip_serializing_if = "is_false")]
    pub license_surcharge: bool,
}

/// v1.6 `describe.resources.android`: what a provider's Android sandboxes
/// are: Linux ones that run Android, in its Linux sizes from the default
/// said here up.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DescribeAndroid {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_vcpu: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_ram_gb: Option<u32>,
    /// The template they start from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
}

impl DescribeResources {
    /// The size named `name`, if the provider has one.
    pub fn size(&self, name: &str) -> Option<&SizeTier> {
        self.sizes.iter().find(|s| s.name == name)
    }
}

/// GiB of RAM, held in MiB so a fraction of one is exact (E2B's stock
/// sandbox has 0.5). In JSON a whole number of GiB is an integer, as it was
/// before fractions (`4`), and any other a decimal (`0.5`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RamGb(u32);

impl RamGb {
    pub const MIB_PER_GIB: u32 = 1024;
    /// The most whole GiB it holds.
    const GIB_MOST: u32 = u32::MAX / Self::MIB_PER_GIB;

    /// This many GiB (the most it holds, past that).
    pub const fn gib(g: u32) -> Self {
        RamGb(g.saturating_mul(Self::MIB_PER_GIB))
    }

    pub const fn mib(m: u32) -> Self {
        RamGb(m)
    }

    pub const fn as_mib(self) -> u32 {
        self.0
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// Its GiB when they are whole; None for a fraction.
    pub const fn whole_gib(self) -> Option<u32> {
        if self.0.is_multiple_of(Self::MIB_PER_GIB) {
            Some(self.0 / Self::MIB_PER_GIB)
        } else {
            None
        }
    }

    pub fn as_gib_f64(self) -> f64 {
        f64::from(self.0) / f64::from(Self::MIB_PER_GIB)
    }
}

/// Whole GiB.
impl From<u32> for RamGb {
    fn from(g: u32) -> Self {
        RamGb::gib(g)
    }
}

/// `4`, `0.5`, `0.25`: two decimals at most, none that says nothing.
impl std::fmt::Display for RamGb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.whole_gib() {
            Some(g) => write!(f, "{g}"),
            None => {
                let said = format!("{:.2}", self.as_gib_f64());
                f.write_str(said.trim_end_matches('0').trim_end_matches('.'))
            }
        }
    }
}

impl Serialize for RamGb {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.whole_gib() {
            Some(g) => s.serialize_u32(g),
            None => s.serialize_f64(self.as_gib_f64()),
        }
    }
}

impl<'de> Deserialize<'de> for RamGb {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Gib;
        impl serde::de::Visitor<'_> for Gib {
            type Value = RamGb;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "GiB of RAM, 0 to {}", RamGb::GIB_MOST)
            }

            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<RamGb, E> {
                match u32::try_from(v) {
                    Ok(g) if g <= RamGb::GIB_MOST => Ok(RamGb::gib(g)),
                    _ => Err(E::invalid_value(serde::de::Unexpected::Unsigned(v), &self)),
                }
            }

            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<RamGb, E> {
                match u64::try_from(v) {
                    Ok(v) => self.visit_u64(v),
                    Err(_) => Err(E::invalid_value(serde::de::Unexpected::Signed(v), &self)),
                }
            }

            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<RamGb, E> {
                // NaN is in no range. The most in it is under `u32::MAX` MiB.
                if !(0.0..=f64::from(RamGb::GIB_MOST)).contains(&v) {
                    return Err(E::invalid_value(serde::de::Unexpected::Float(v), &self));
                }
                Ok(RamGb((v * f64::from(RamGb::MIB_PER_GIB)).round() as u32))
            }
        }
        d.deserialize_f64(Gib)
    }
}

/// One named size: its CPUs and GiB of RAM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeTier {
    pub name: String,
    pub vcpu: u32,
    pub ram_gb: RamGb,
}

impl SizeTier {
    pub fn new(name: &str, vcpu: u32, ram_gb: impl Into<RamGb>) -> SizeTier {
        SizeTier { name: name.to_owned(), vcpu, ram_gb: ram_gb.into() }
    }

    /// As [`SizeTier::new`], its RAM in MiB.
    pub fn with_mib(name: &str, vcpu: u32, ram_mib: u32) -> SizeTier {
        SizeTier::new(name, vcpu, RamGb::mib(ram_mib))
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

/// v1.6 `screen-start`'s answer: the sandbox's screen runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenStartAnswer {
    pub running: bool,
    /// What draws it: `x11`, `wayland`, `vm` (a Windows or Mac sandbox's
    /// own screen) or `android`.
    pub kind: String,
    /// `linux`, `windows`, `macos` or `android`.
    pub os: String,
    /// Who drives it: `agent` or `human`.
    pub controller: String,
    /// Whether a person taking over holds the agent back there.
    pub agent_pausable: bool,
    /// The screen's size in pixels as it is shown live, where it is known.
    /// A point an action names is one of the `screenshot`'s, whose size is
    /// its own ([`ScreenActionAnswer`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// v1.6 `screen-stream`'s answer: an address that shows the screen in a
/// frame, to whoever has it. Its `Debug` never shows what signs it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenStreamAnswer {
    pub url: String,
    /// When it opens no more, as an RFC 3339 time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    /// Whether a viewer's keys and pointer are dropped.
    pub view_only: bool,
}

impl std::fmt::Debug for ScreenStreamAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let plain = self.url.split(['?', '#']).next().unwrap_or_default();
        f.debug_struct("ScreenStreamAnswer").field("url", &plain).field("expires_at", &self.expires_at).field("view_only", &self.view_only).finish()
    }
}

/// v1.6 `screen-stream-revoke`'s answer: no address made before works now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenStreamRevokeAnswer {
    pub revoked: bool,
}

/// v1.6 `screen-vnc`'s answer, for the hub alone: the WebSocket the
/// screen's VNC is carried on, and how to be let in.
///
/// A plugin never prints the credential it was given: the hub drops an
/// answer that holds it. Where the socket takes that credential,
/// `credential_header` names the header the hub sends it in, after
/// `credential_prefix`; `headers` holds any others, which may be secrets of
/// their own, so `Debug` never shows a value.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenVncAnswer {
    /// `wss://` (`ws://` to a loopback address alone).
    pub ws_url: String,
    /// The header the provider's kept credential goes in (`X-API-Key`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_header: Option<String>,
    /// What comes before the credential there (`Bearer `, its space
    /// included).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// What `Sec-WebSocket-Protocol` offers, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subprotocols: Vec<String>,
}

impl std::fmt::Debug for ScreenVncAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let plain = self.ws_url.split(['?', '#']).next().unwrap_or_default();
        let headers: Vec<&str> = self.headers.keys().map(String::as_str).collect();
        // A subprotocol may carry a token too: how many, never which.
        f.debug_struct("ScreenVncAnswer")
            .field("ws_url", &plain)
            .field("credential_header", &self.credential_header)
            .field("credential_prefix", &self.credential_prefix)
            .field("headers", &headers)
            .field("subprotocols", &self.subprotocols.len())
            .finish()
    }
}

/// v1.6 `screen-takeover`'s answer: who drives the screen now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenTakeoverAnswer {
    /// `agent` or `human`.
    pub controller: String,
    pub agent_pausable: bool,
}

/// v1.6 `screen-action`'s request, one JSON object on stdin. What an
/// action does not use is left out. Its `Debug` never shows what is typed.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScreenActionRequest {
    /// `screenshot`, `click`, `double_click`, `right_click`, `move`, `drag`,
    /// `swipe`, `scroll`, `type`, `key`, `open_url`, `launch_app`,
    /// `list_windows`, `accessibility_tree` or `mcp_tool`.
    pub action: String,
    /// A point of the last `screenshot`, in its pixels; for `drag` and
    /// `swipe`, where it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
    /// Where a `drag` or `swipe` ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x2: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y2: Option<i32>,
    /// `left` (the default), `right` or `middle`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<String>,
    /// What `type` types.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A key (`enter`, `a`, `f5`) or a chord (`ctrl+l`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// What `open_url` opens: `http://` or `https://`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// What `launch_app` opens: an app's name, or an Android package's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// Where `scroll` goes: `up`, `down`, `left` or `right`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// How far `scroll` goes, in notches of a wheel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<i32>,
    /// How long a `drag` or `swipe` takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    /// For `mcp_tool`: a tool of the sandbox's own computer-use server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// That tool's arguments; for `accessibility_tree`, which window
    /// (`pid`, `window_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Value>,
}

impl std::fmt::Debug for ScreenActionRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenActionRequest")
            .field("action", &self.action)
            .field("from", &self.x.zip(self.y))
            .field("to", &self.x2.zip(self.y2))
            .field("text", &self.text.as_ref().map(|t| format!("[{} characters]", t.chars().count())))
            .field("tool", &self.tool)
            .finish_non_exhaustive()
    }
}

/// v1.6 `screen-action`'s answer. `ok` false: it reached the sandbox and
/// was not done, `text` saying why. What an action has none of is left out.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScreenActionAnswer {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_base64: Option<String>,
    /// `image/png`, `image/jpeg` or `image/webp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_mime: Option<String>,
    /// The image's size in pixels: what a later action's points are in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<String>,
    /// Not done because a person drives the screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_in_control: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured: Option<Value>,
}

impl std::fmt::Debug for ScreenActionAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenActionAnswer")
            .field("ok", &self.ok)
            .field("text", &self.text)
            .field("image", &self.image_base64.as_ref().map(|i| format!("[{} bytes of base64]", i.len())))
            .field("size", &self.width.zip(self.height))
            .field("controller", &self.controller)
            .field("human_in_control", &self.human_in_control)
            .finish_non_exhaustive()
    }
}

/// v1.6 `screen-stop`'s answer: no address made for the screen works now.
/// The sandbox goes on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenStopAnswer {
    pub stopped: bool,
}

/// v1.7: why something beside the answer was not done, or why a daemon's
/// request failed: the codes and words of a v1 command's `error`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorAnswer {
    pub code: String,
    #[serde(default)]
    pub message: String,
}

impl From<crate::Fail> for ErrorAnswer {
    fn from(fail: crate::Fail) -> ErrorAnswer {
        // As a command's failure is before it is printed ([`crate::finish`]).
        let fail = fail.scrubbed();
        ErrorAnswer { code: fail.code, message: fail.message }
    }
}

/// `create`'s answer. Once a sandbox has an id it is always answered, never
/// an error: one whose inline endpoint could not be opened, or that still
/// starts as the call's time runs out, would else be left running with
/// nothing that knows of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateAnswer {
    pub id: String,
    /// `starting` or `running`.
    pub state: String,
    /// The base it started from, where the plugin says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The private address of the port asked for (v1.7 `endpoint_port`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<EndpointAnswer>,
    /// v1.7: why there is no `endpoint` though one was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_error: Option<ErrorAnswer>,
}

/// v1.7: how an archive given to `upload_tar` is compressed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UploadTarCompression {
    #[default]
    None,
    Gzip,
    Zstd,
}

impl UploadTarCompression {
    /// As `--compression` and `compression` say it.
    pub fn as_str(self) -> &'static str {
        match self {
            UploadTarCompression::None => "none",
            UploadTarCompression::Gzip => "gzip",
            UploadTarCompression::Zstd => "zstd",
        }
    }

    /// `--compression`'s value.
    pub fn parse(raw: &str) -> Result<UploadTarCompression, crate::Fail> {
        Ok(match crate::one_of("--compression", raw, &["none", "gzip", "zstd"])? {
            "gzip" => UploadTarCompression::Gzip,
            "zstd" => UploadTarCompression::Zstd,
            _ => UploadTarCompression::None,
        })
    }
}

/// v1.7 `upload_tar`'s `params` in the daemon. The archive at `source_path`
/// is the hub's: opened to read, never written, moved or removed, and there
/// until the request's one answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadTarRequest {
    pub sandbox_id: String,
    /// The folder it is unpacked under ([`upload_dest`]).
    pub dest: String,
    #[serde(default)]
    pub compression: UploadTarCompression,
    pub source_path: String,
    /// The archive's SHA-256 as it is sent (compressed), in lowercase hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// v1.7 `upload_tar`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadTarAnswer {
    /// The archive's bytes, as they were read (compressed).
    pub bytes_uploaded: u64,
    /// How long it took to unpack in the sandbox, where that is known apart
    /// from its way there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract_ms: Option<u64>,
}

/// The folder `upload_tar` unpacks under (`dest`): a full path in the
/// sandbox, with no `..` and nothing for a shell to open up (`~`).
pub fn upload_dest(dest: &str) -> Result<&str, crate::Fail> {
    let plain = dest.starts_with('/') && !dest.chars().any(char::is_control) && !dest.split('/').any(|part| part == "..");
    if plain {
        Ok(dest)
    } else {
        Err(crate::Fail::invalid_input("`dest` is a full path in the sandbox, with no `..`"))
    }
}

/// v1.7: the protocol a daemon says it speaks ([`DaemonReady`]).
pub const DAEMON_PROTOCOL: &str = "1.7";

/// v1.7: the longest line of a daemon's stdin or stdout, its line break
/// left out: 4 MiB of stdout and of stderr in base64, with room to spare. A
/// longer one is refused by whoever reads it.
pub const DAEMON_MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// v1.7: the error code of a request the hub cancelled before it was done.
pub const CANCELLED: &str = crate::codes::CANCELLED;

/// v1.7: the error code of an archive with an entry that would land, or
/// lead, outside `dest`, or that is a device or a FIFO.
pub const UNSAFE_ARCHIVE: &str = crate::codes::UNSAFE_ARCHIVE;

/// v1.7: every request a daemon answers. `cancel` is none: it has no id.
pub const DAEMON_METHODS: [&str; 17] =
    ["ping", "create", "status", "exec", "endpoint", "endpoint_revoke", "upload_tar", "resume", "stop", "kill", "sync", "destroy", "list", "count", "warm_list", "warm_save", "warm_delete"];

/// v1.7: a daemon's first line, once it can take requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonReady {
    pub ready: bool,
    pub api: u32,
    pub protocol: String,
}

impl Default for DaemonReady {
    fn default() -> DaemonReady {
        DaemonReady { ready: true, api: API, protocol: DAEMON_PROTOCOL.into() }
    }
}

/// v1.7: one line the hub writes to a daemon. With an `id` it is a request,
/// answered once; with none, a notification (`cancel`, whose `params` are
/// [`DaemonCancel`]), never answered. Its `Debug` never shows a value of
/// `params`, which may hold what a command is given.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl std::fmt::Debug for DaemonRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let params: Vec<&str> = self.params.as_object().into_iter().flatten().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("DaemonRequest").field("id", &self.id).field("method", &self.method).field("params", &params).field("timeout_ms", &self.timeout_ms).finish()
    }
}

/// v1.7 `cancel`'s `params`: the request to let go of. One answered already
/// is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonCancel {
    pub id: u64,
}

/// v1.7: a request's one answer. Its `Debug` never shows the result, which
/// may hold an address's key or what a command printed.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonResponse {
    pub id: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorAnswer>,
}

impl DaemonResponse {
    pub fn done(id: u64, result: Value) -> DaemonResponse {
        DaemonResponse { id, ok: true, result: Some(result), error: None }
    }

    pub fn failed(id: u64, error: impl Into<ErrorAnswer>) -> DaemonResponse {
        DaemonResponse { id, ok: false, result: None, error: Some(error.into()) }
    }

    /// The answer to a request cancelled before it was done. Never of a
    /// `create` whose sandbox has its id: that is [`DaemonResponse::done`],
    /// with its [`CreateAnswer`].
    pub fn cancelled(id: u64) -> DaemonResponse {
        DaemonResponse::failed(id, ErrorAnswer { code: CANCELLED.into(), message: "cancelled".into() })
    }
}

impl std::fmt::Debug for DaemonResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DaemonResponse").field("id", &self.id).field("ok", &self.ok).field("result", &self.result.as_ref().map(|_| "[hidden]")).field("error", &self.error).finish()
    }
}

/// v1.7 `exec`'s `params` in the daemon. Its `Debug` never shows the
/// command or what it is given.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecRequest {
    pub sandbox_id: String,
    /// The program and its arguments, as they follow the id in v1.
    pub command: Vec<String>,
    /// What it reads on its stdin, in base64: none, it reads nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdin_b64: Option<String>,
}

impl std::fmt::Debug for ExecRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExecRequest").field("sandbox_id", &self.sandbox_id).field("command", &self.command.len()).field("stdin_b64", &self.stdin_b64.as_ref().map(String::len)).finish()
    }
}

/// v1.7 `exec`'s answer in the daemon: a command that ran, whatever it
/// exited with. Its `Debug` never shows what it printed.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecAnswer {
    pub exit_code: i32,
    #[serde(default)]
    pub stdout_b64: String,
    #[serde(default)]
    pub stderr_b64: String,
}

impl std::fmt::Debug for ExecAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExecAnswer").field("exit_code", &self.exit_code).field("stdout_b64", &self.stdout_b64.len()).field("stderr_b64", &self.stderr_b64.len()).finish()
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
        assert_eq!(d.capabilities, Some(Capabilities { endpoint: false, resume: false, closed_inbound: Some("closed".into()), ..Capabilities::default() }));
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

    /// Whole GiB are the integers they always were; a fraction is exact.
    #[test]
    fn ram_is_an_integer_when_whole_and_a_decimal_when_not() {
        for (ram, json, words) in [
            (RamGb::gib(4), "4", "4"),
            (RamGb::gib(0), "0", "0"),
            (RamGb::mib(1024), "1", "1"),
            (RamGb::mib(512), "0.5", "0.5"),
            (RamGb::mib(256), "0.25", "0.25"),
            (RamGb::mib(1536), "1.5", "1.5"),
            (RamGb::mib(10_752), "10.5", "10.5"),
        ] {
            assert_eq!(serde_json::to_string(&ram).unwrap(), json);
            assert_eq!(ram.to_string(), words);
            assert_eq!(serde_json::from_str::<RamGb>(json).unwrap(), ram, "{json}");
            // By way of a `Value` too, as the hub reads a plugin's answer.
            assert_eq!(serde_json::from_value::<RamGb>(serde_json::to_value(ram).unwrap()).unwrap(), ram, "{json}");
        }
        assert_eq!(serde_json::from_str::<RamGb>("4.0").unwrap(), RamGb::gib(4));
        assert_eq!(serde_json::to_string(&serde_json::from_str::<RamGb>("4.0").unwrap()).unwrap(), "4");
        // Every MiB is read back as it was written.
        for m in (0..5000).chain([u32::MAX - 1023, u32::MAX - 1024]) {
            let ram = RamGb::mib(m);
            assert_eq!(serde_json::from_str::<RamGb>(&serde_json::to_string(&ram).unwrap()).unwrap(), ram, "{m}");
        }
        // Too little to be a MiB is none.
        assert!(serde_json::from_str::<RamGb>("0.0001").unwrap().is_zero() && serde_json::from_str::<RamGb>("0.0").unwrap().is_zero());
        assert_eq!((RamGb::mib(100).to_string(), RamGb::mib(1025).to_string()), ("0.1".to_owned(), "1".to_owned()));
    }

    #[test]
    fn ram_that_is_no_amount_is_refused() {
        assert_eq!(serde_json::from_str::<RamGb>("4194303").unwrap(), RamGb::gib(4_194_303));
        for bad in ["-1", "-0.5", "4194304", "4194303.5", "1e300", "18446744073709551615", "\"4\"", "null", "true", "[4]"] {
            assert!(serde_json::from_str::<RamGb>(bad).is_err(), "{bad}");
        }
        let floats = |v: f64| RamGb::deserialize(serde::de::value::F64Deserializer::<serde::de::value::Error>::new(v));
        assert!(floats(f64::NAN).is_err() && floats(f64::INFINITY).is_err() && floats(f64::NEG_INFINITY).is_err());
        assert_eq!(floats(0.5).unwrap(), RamGb::mib(512));
    }

    #[test]
    fn ram_is_counted_in_mib() {
        assert_eq!((RamGb::gib(1).as_mib(), RamGb::from(2).as_mib(), RamGb::gib(u32::MAX).as_mib()), (1024, 2048, u32::MAX));
        assert_eq!((RamGb::gib(3).whole_gib(), RamGb::mib(512).whole_gib()), (Some(3), None));
        assert!(RamGb::mib(512) < RamGb::gib(1) && RamGb::gib(1) < RamGb::mib(1025) && RamGb::default().is_zero());
        assert_eq!(RamGb::mib(512).as_gib_f64(), 0.5);
    }

    #[test]
    fn a_size_may_have_a_fraction_of_a_gib() {
        let r = DescribeResources { sizes: vec![SizeTier::with_mib("default", 2, 512), SizeTier::new("large", 4, 8)], default_vcpu: Some(2), default_ram_gb: Some(RamGb::mib(512)), ..Default::default() };
        let said = r#"{"sizes":[{"name":"default","vcpu":2,"ram_gb":0.5},{"name":"large","vcpu":4,"ram_gb":8}],"default_vcpu":2,"default_ram_gb":0.5}"#;
        assert_eq!(serde_json::to_string(&r).unwrap(), said);
        assert_eq!(serde_json::from_str::<DescribeResources>(said).unwrap(), r);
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

    /// Nothing of v1.6 is said where it is not, so an older hub reads what
    /// it always did.
    #[test]
    fn v1_6_screens_and_os_are_said_only_where_they_are() {
        assert_eq!(serde_json::to_value(Capabilities::default()).unwrap(), json!({ "endpoint": false, "resume": false }));
        let can = Capabilities { screen: true, screen_vnc: true, ..Capabilities::default() };
        assert_eq!(serde_json::to_value(&can).unwrap(), json!({ "endpoint": false, "resume": false, "screen": true, "screen_vnc": true }));
        assert_eq!(serde_json::to_value(DescribeResources::default()).unwrap(), json!({}));
        let both = DescribeResources {
            windows: Some(DescribeWindows { sizes: vec![SizeTier::new("default", 4, 8)], default_vcpu: Some(4), default_ram_gb: Some(8), license_surcharge: true }),
            android: Some(DescribeAndroid { template: Some("android".into()), ..Default::default() }),
            ..Default::default()
        };
        let said = json!({ "windows": { "sizes": [{ "name": "default", "vcpu": 4, "ram_gb": 8 }], "default_vcpu": 4, "default_ram_gb": 8, "license_surcharge": true }, "android": { "template": "android" } });
        assert_eq!(serde_json::to_value(&both).unwrap(), said);
        assert_eq!(serde_json::from_value::<DescribeResources>(said).unwrap(), both);
    }

    #[test]
    fn a_screen_s_answers_leave_out_what_is_none() {
        let started = ScreenStartAnswer { running: true, kind: "vm".into(), os: "windows".into(), controller: "agent".into(), ..Default::default() };
        assert_eq!(serde_json::to_value(&started).unwrap(), json!({ "running": true, "kind": "vm", "os": "windows", "controller": "agent", "agent_pausable": false }));
        assert_eq!(serde_json::to_value(ScreenActionAnswer { ok: true, ..Default::default() }).unwrap(), json!({ "ok": true }));
        let asked: ScreenActionRequest = serde_json::from_value(json!({ "action": "click", "x": 3, "y": 4 })).unwrap();
        assert_eq!(asked, ScreenActionRequest { action: "click".into(), x: Some(3), y: Some(4), ..Default::default() });
        assert_eq!(serde_json::to_value(&asked).unwrap(), json!({ "action": "click", "x": 3, "y": 4 }));
        assert!(serde_json::from_value::<ScreenActionRequest>(json!({ "x": 1 })).is_err(), "an action is always named");
        let vnc = ScreenVncAnswer { ws_url: "wss://a/vnc".into(), credential_header: Some("X-API-Key".into()), ..Default::default() };
        assert_eq!(serde_json::to_value(&vnc).unwrap(), json!({ "ws_url": "wss://a/vnc", "credential_header": "X-API-Key" }));
    }

    #[test]
    fn a_screen_s_secrets_are_never_shown() {
        let stream = ScreenStreamAnswer { url: "https://a/desktop/m_1#token=s3cr3t".into(), expires_at: None, view_only: true };
        let vnc = ScreenVncAnswer { ws_url: "wss://a/vnc?t=s3cr3t".into(), headers: [("X-Ticket".to_owned(), "s3cr3t".to_owned())].into(), subprotocols: vec!["token.s3cr3t".into()], ..Default::default() };
        let typed = ScreenActionRequest { action: "type".into(), text: Some("s3cr3t".into()), arguments: Some(json!({ "text": "s3cr3t" })), ..Default::default() };
        for shown in [format!("{stream:?}"), format!("{vnc:?}"), format!("{typed:?}")] {
            assert!(!shown.contains("s3cr3t"), "{shown}");
        }
        assert!(format!("{vnc:?}").contains("X-Ticket") && format!("{typed:?}").contains("[6 characters]"));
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

    /// Nothing of v1.7 is said where it is not, so an older hub reads what
    /// it always did, and an older plugin's `describe` says none of it.
    #[test]
    fn v1_7_is_said_only_where_it_is() {
        assert_eq!(serde_json::to_value(Capabilities::default()).unwrap(), json!({ "endpoint": false, "resume": false }));
        let can = Capabilities { endpoint: true, daemon: true, upload_tar: true, ..Capabilities::default() };
        let said = json!({ "endpoint": true, "resume": false, "daemon": true, "upload_tar": true });
        assert_eq!(serde_json::to_value(&can).unwrap(), said);
        assert_eq!(serde_json::from_value::<Capabilities>(said).unwrap(), can);
        for before in [json!({}), json!({ "endpoint": true, "resume": true, "renew": true }), json!({ "screen": true, "screen_vnc": true })] {
            let read: Capabilities = serde_json::from_value(before).unwrap();
            assert!(!read.daemon && !read.upload_tar);
        }
        let made = CreateAnswer { id: "sb-1".into(), state: "running".into(), ..CreateAnswer::default() };
        assert_eq!(serde_json::to_value(&made).unwrap(), json!({ "id": "sb-1", "state": "running" }));
    }

    #[test]
    fn a_sandbox_made_keeps_its_id_whatever_became_of_its_endpoint() {
        let said = json!({ "id": "sb-1", "state": "running", "endpoint_error": { "code": "network", "message": "no route" } });
        let made: CreateAnswer = serde_json::from_value(said.clone()).unwrap();
        assert_eq!((made.id.as_str(), made.endpoint.is_none(), made.endpoint_error.as_ref().unwrap().code.as_str()), ("sb-1", true, "network"));
        assert_eq!(serde_json::to_value(&made).unwrap(), said);
        let open: CreateAnswer = serde_json::from_value(json!({ "id": "sb-1", "state": "running", "endpoint": { "url": "https://a", "port": 41932, "public": false } })).unwrap();
        assert_eq!(open.endpoint.unwrap().port, Some(41932));
    }

    #[test]
    fn an_archive_s_upload_reads_as_it_is_written() {
        for (how, word) in [(UploadTarCompression::None, "none"), (UploadTarCompression::Gzip, "gzip"), (UploadTarCompression::Zstd, "zstd")] {
            assert_eq!((serde_json::to_value(how).unwrap(), how.as_str()), (json!(word), word));
            assert_eq!(UploadTarCompression::parse(word).unwrap(), how);
            assert_eq!(serde_json::from_value::<UploadTarCompression>(json!(word)).unwrap(), how);
        }
        assert!(UploadTarCompression::parse("Gzip").is_err() && serde_json::from_value::<UploadTarCompression>(json!("xz")).is_err());
        let said = json!({ "sandbox_id": "sb-1", "dest": "/workspace", "compression": "gzip", "source_path": "/tmp/a.tgz" });
        let asked: UploadTarRequest = serde_json::from_value(said.clone()).unwrap();
        assert_eq!((asked.compression, asked.sha256.is_none(), asked.timeout_ms), (UploadTarCompression::Gzip, true, None));
        assert_eq!(serde_json::to_value(&asked).unwrap(), said);
        assert_eq!(serde_json::to_value(UploadTarAnswer { bytes_uploaded: 7, extract_ms: None }).unwrap(), json!({ "bytes_uploaded": 7 }));
        let timed: UploadTarAnswer = serde_json::from_value(json!({ "bytes_uploaded": 7, "extract_ms": 3, "host_ms": 1 })).unwrap();
        assert_eq!(timed, UploadTarAnswer { bytes_uploaded: 7, extract_ms: Some(3) }, "a provider's own times are no matter");
        for ok in ["/workspace", "/workspace/my repo", "/root/.pill/bin", "/a/..b"] {
            assert_eq!(upload_dest(ok).unwrap(), ok);
        }
        for bad in ["", "workspace", "~/.pill/bin", "./a", "/workspace/../etc", "/..", "/a\nb", "/a\0b"] {
            assert_eq!(upload_dest(bad).unwrap_err().code, crate::codes::INVALID_INPUT, "{bad:?}");
        }
    }

    #[test]
    fn a_daemon_s_frames_read_as_they_are_written() {
        assert_eq!(serde_json::to_string(&DaemonReady::default()).unwrap(), r#"{"ready":true,"api":1,"protocol":"1.7"}"#);
        let asked = DaemonRequest { id: Some(u64::MAX), method: "status".into(), params: json!({ "sandbox_id": "sb-1" }), timeout_ms: Some(30_000) };
        let line = serde_json::to_string(&asked).unwrap();
        assert_eq!(line, r#"{"id":18446744073709551615,"method":"status","params":{"sandbox_id":"sb-1"},"timeout_ms":30000}"#);
        assert_eq!(serde_json::from_str::<DaemonRequest>(&line).unwrap(), asked);
        let cancel: DaemonRequest = serde_json::from_value(json!({ "method": "cancel", "params": { "id": 7 } })).unwrap();
        assert!(cancel.id.is_none(), "a notification has none");
        assert_eq!(serde_json::from_value::<DaemonCancel>(cancel.params.clone()).unwrap(), DaemonCancel { id: 7 });
        assert_eq!(serde_json::to_value(&cancel).unwrap(), json!({ "method": "cancel", "params": { "id": 7 } }));

        assert_eq!(serde_json::to_value(DaemonResponse::done(7, json!({ "active": 1 }))).unwrap(), json!({ "id": 7, "ok": true, "result": { "active": 1 } }));
        let gone = DaemonResponse::failed(8, crate::Fail::new(1, crate::codes::NOT_FOUND, "no such sandbox"));
        assert_eq!(serde_json::to_value(&gone).unwrap(), json!({ "id": 8, "ok": false, "error": { "code": "not_found", "message": "no such sandbox" } }));
        assert_eq!(DaemonResponse::cancelled(9).error.unwrap().code, "cancelled");
        assert_eq!((CANCELLED, UNSAFE_ARCHIVE), ("cancelled", "unsafe_archive"));
        let ran = ExecAnswer { exit_code: 3, stdout_b64: "aGk=".into(), stderr_b64: String::new() };
        assert_eq!(serde_json::from_value::<ExecAnswer>(json!({ "exit_code": 3, "stdout_b64": "aGk=" })).unwrap(), ran);
        let run: ExecRequest = serde_json::from_value(json!({ "sandbox_id": "sb-1", "command": ["true"] })).unwrap();
        assert_eq!(serde_json::to_value(&run).unwrap(), json!({ "sandbox_id": "sb-1", "command": ["true"] }));
        assert_eq!(DAEMON_METHODS.iter().collect::<std::collections::BTreeSet<_>>().len(), DAEMON_METHODS.len());
    }

    /// A daemon's error hides an address's key as a command's does.
    #[test]
    fn a_daemon_s_error_never_shows_an_address_s_key() {
        let gone = DaemonResponse::failed(8, crate::Fail::new(1, crate::codes::NETWORK, "no way to https://a.example/?_token=s3cr3t in"));
        let said = serde_json::to_string(&gone).unwrap();
        assert!(said.contains("no way to https://a.example/") && !said.contains("s3cr3t"), "{said}");
    }

    /// The most an `exec` answers (4 MiB of each stream) is one line. The
    /// number is the spec's, and the hub's own (`sandbox_daemon`'s
    /// `MAX_LINE_BYTES`, held to it by a test there): one changed is all three.
    #[test]
    fn a_daemon_s_line_holds_the_most_an_exec_answers() {
        assert_eq!(DAEMON_MAX_LINE_BYTES, 16_777_216);
        let most = (4usize * 1024 * 1024).div_ceil(3) * 4;
        assert!(2 * most + 1024 < DAEMON_MAX_LINE_BYTES);
    }

    #[test]
    fn a_daemon_s_frames_never_show_what_they_carry() {
        let run = ExecRequest { sandbox_id: "sb-1".into(), command: vec!["echo".into(), "s3cr3t".into()], stdin_b64: Some("s3cr3t".into()) };
        let asked = DaemonRequest { id: Some(1), method: "exec".into(), params: serde_json::to_value(&run).unwrap(), timeout_ms: None };
        let done = DaemonResponse::done(1, json!({ "url": "https://a?_token=s3cr3t" }));
        let ran = ExecAnswer { exit_code: 0, stdout_b64: "s3cr3t".into(), stderr_b64: "s3cr3t".into() };
        let made = CreateAnswer { id: "sb-1".into(), endpoint: Some(EndpointAnswer { url: "https://a?_token=s3cr3t".into(), port: None, public: false, headers: [("X-Key".to_owned(), "s3cr3t".to_owned())].into(), expires_at: None, lifetime: None }), ..CreateAnswer::default() };
        for shown in [format!("{run:?}"), format!("{asked:?}"), format!("{done:?}"), format!("{ran:?}"), format!("{made:?}")] {
            assert!(!shown.contains("s3cr3t"), "{shown}");
        }
        assert!(format!("{asked:?}").contains("stdin_b64"), "what it was given is named");
    }
}
