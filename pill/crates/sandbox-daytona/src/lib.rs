//! daytona.io as a pill sandbox provider.
//!
//! `pill-sandbox-daytona` speaks the Pill Sandbox Plugin API, v1 with the
//! v1.1 thread additions (`endpoint`, `resume`) and v1.2's resource catalog
//! and header-authenticated endpoints (`docs/pill-sandbox-plugin-spec.md`),
//! over Daytona's Platform API (`https://www.daytona.io/docs/openapi.json`)
//! and its Toolbox API:
//!
//! - Sandboxes are `POST /sandbox`, `GET /sandbox/{id}`, `POST .../start`,
//!   `POST .../stop` and `DELETE /sandbox/{id}`, labelled `pill`,
//!   `pill_thread` and `pill_project`; `list` filters on `pill`.
//! - Commands go through the sandbox's toolbox proxy
//!   (`GET /sandbox/{id}/toolbox-proxy-url`, then
//!   `POST <proxy>/{id}/process/execute`), as one POSIX `sh -c` line with
//!   every argument quoted. stdin goes up through the toolbox's Files API;
//!   stdout and stderr come back apart and byte for byte, written to files
//!   and printed in base64 (Daytona's answer is a JSON string).
//! - A sandbox asked no size is Daytona's default snapshot's; a sized one
//!   is built (`buildInfo`) from that snapshot's image with `cpu`,
//!   `memory` and `disk`, which Daytona refuses beside any snapshot.
//! - `endpoint` answers a port's preview URL with its token in `headers`
//!   (`X-Daytona-Preview-Token`), on stdout alone: every failure is
//!   scrubbed of it.
//!
//! Its key comes from `DAYTONA_API_KEY` (or `PILL_SANDBOX_CREDENTIAL`): a
//! plain key, or JSON `{"api_key", "url"?, "target"?, "snapshot"?,
//! "api_version"?}` for a self-hosted API, a region, a snapshot to start
//! from, or which Daytona it is. It is sent as `Authorization: Bearer` and
//! never printed.
//!
//! Two Daytonas answer ([`ApiMode`]): v0 (`https://app.daytona.io/api`,
//! everything above) and v2 (`https://api.daytona.com`, [`v2`]), which has
//! Apple Silicon macOS sandboxes besides Linux ones (v1.3 `create --os
//! macos`). Which one a credential is for: its `api_version` (or
//! `PILL_SANDBOX_DAYTONA_API_VERSION`); else its address (`api.daytona.com`
//! or `api.<region>.daytona.com` is v2, any other v0); else its key (a v2
//! project key is `dtn_` and at most 48 characters, a v0 one longer).
//! Every line run in a sandbox is POSIX, a Mac's BSD tools and GNU's alike.

use base64::Engine;
use pill_sandbox_sdk::args::{after_dashes, count_up_to, flag, no_more, one_of, option, options, ttl_s};
use pill_sandbox_sdk::deadline::{CREATE_WAIT, REQUEST, RESUME_WAIT};
use pill_sandbox_sdk::http::{check_base, query};
use pill_sandbox_sdk::protocol::{Capabilities, Describe, DescribeMacos, DescribeResources, EndpointAnswer, Fields, SizeTier, API};
use pill_sandbox_sdk::util::{clean_name, epoch_s, idempotency_key, now_s, positive};
use pill_sandbox_sdk::{call_timeout, codes, exit_code, failed_create, port, sandbox_id, segment, shell_line, within_call, Api, ApiError, Auth, Deadline, Done, Fail, Method, Provider};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

pub mod upload;
pub mod v2;

/// The name the key is declared under.
pub const KEY_VAR: &str = "DAYTONA_API_KEY";
/// Where Daytona's API is, when not its own (or the credential's `url`).
pub const URL_VAR: &str = "DAYTONA_API_URL";
/// The name pill always gives the key.
pub const CREDENTIAL_VAR: &str = pill_sandbox_sdk::CREDENTIAL_VAR;
/// Where Daytona answers, unless told otherwise.
pub const DEFAULT_URL: &str = "https://app.daytona.io/api";
/// The toolbox proxy when Daytona names none.
pub const DEFAULT_TOOLBOX: &str = "https://proxy.app.daytona.io/toolbox";
/// Where the account's API keys are made.
pub const SETUP_URL: &str = "https://app.daytona.io/dashboard/keys";
/// The folder `exec` runs in and `sync` copies back, under the sandbox
/// user's home (`/home/daytona`).
pub const WORK_DIR: &str = "\"${HOME:-/tmp}/work\"";
/// Ports Daytona keeps for its own daemon and toolbox.
pub const RESERVED_PORTS: &[u16] = &[2280, 22222, 33333];
/// Where Daytona v2 answers, unless told otherwise.
pub const V2_URL: &str = "https://api.daytona.com";
/// Where a v2 project's API keys are made.
pub const V2_SETUP_URL: &str = "https://app.daytona.com";
/// Which Daytona the credential is for (`v0` or `v2`), when it does not
/// say itself.
pub const VERSION_VAR: &str = "PILL_SANDBOX_DAYTONA_API_VERSION";
/// The longest a v2 project key is (live, 36 characters; a v0 key is 68).
pub const V2_KEY_MOST: usize = 48;
/// `create --os`'s values (v1.3).
pub const OS_NAMES: [&str; 2] = ["linux", "macos"];
/// A Daytona Mac bills a 24-hour lease at least, and comes with Xcode and
/// the iOS Simulator (`base-macos`).
pub const MACOS_LEASE_HOURS: u32 = 24;
/// The most `--vcpu` and `--ram-gb` a macOS sandbox may ask (its Mac's
/// model holds it to less: Daytona refuses what does not fit).
pub const MACOS_MAX_VCPU: u32 = 64;
pub const MACOS_MAX_RAM_GB: u32 = 512;

/// Daytona as its errors name it.
pub static DAYTONA: Provider = Provider { name: "daytona.io", passed_on: &[], v12_codes: true };

/// Daytona's sizes, smallest first: each one's name, vCPUs and GiB of
/// memory, asked for by name (`--size`) or as `--vcpu`/`--ram-gb`.
pub const SIZES: &[(&str, u32, u32); 4] = &[("small", 1, 2), ("default", 2, 4), ("large", 4, 8), ("xlarge", 8, 16)];
const SIZE_NAMES: [&str; 4] = [SIZES[0].0, SIZES[1].0, SIZES[2].0, SIZES[3].0];
pub const DEFAULT_SIZE: &str = "default";
/// What a sandbox that asks no size gets: Daytona's default snapshot
/// (`daytonaio/sandbox:0.11.0`, 1 vCPU, 1 GiB, 3 GiB of disk, seen live
/// 2026-12-17). An organization may set another default.
pub const BASE_VCPU: u32 = 1;
pub const BASE_RAM_GB: u32 = 1;
/// The image a sized sandbox is built from. Daytona sizes only a sandbox
/// it builds: a snapshot (its default one included, when none is named)
/// carries its own size, and `cpu`/`memory`/`disk` beside one is refused
/// with 400 "Cannot specify Sandbox resources when using a snapshot". So a
/// sized sandbox sends `buildInfo.dockerfileContent` `FROM` this image:
/// the one Daytona's default snapshot is (Debian 13, user `daytona`,
/// python3, node, git, setsid), so it has the base sandbox's tools. Daytona
/// keeps the build as a snapshot keyed by the Dockerfile's hash, so the
/// image is pulled once: live, `pending_build` to `started` took ~7 s, and
/// a second sandbox of it starts as quickly as an unsized one.
pub const SIZED_IMAGE: &str = "daytonaio/sandbox:0.11.0";
pub const MAX_VCPU: u32 = 8;
pub const MAX_RAM_GB: u32 = 16;
/// `--ttl`'s seconds become `autoStopInterval` minutes: stopped (its files
/// kept) once idle that long, held to 600 s to a day. With no `--ttl` (a
/// thread's sandbox) a day, the longest: Daytona's own default stops one
/// idle for 15 minutes, and a live thread's outbound connections and
/// background work never count as activity. `resume` starts its idle
/// timer again, a running one's too ([`still_used`]).
pub(crate) const TTL_LEAST_S: u64 = 600;
pub(crate) const TTL_MOST_S: u64 = 86_400;
/// The most of stdin `exec` passes on.
const STDIN_MOST: usize = 5 * 1024 * 1024;
/// How long a command may run (pill gives `exec` 120 s).
pub(crate) const COMMAND_S: u64 = 115;
/// `sync`: raw bytes read back per request, the most it brings back, and
/// how long it may take in all.
const SYNC_PIECE: usize = 512 * 1024;
const SYNC_MOST: u64 = 256 * 1024 * 1024;
pub(crate) const SYNC_WITHIN: Duration = Duration::from_secs(COMMAND_S);
const OVERALL_MS: u64 = 25_000;
const CREATE_WAIT_MS: u64 = CREATE_WAIT.as_millis() as u64;
const RESUME_WAIT_MS: u64 = RESUME_WAIT.as_millis() as u64;
const PAGE: u32 = 100;
/// The least time `create` keeps for making the work folder once its
/// sandbox runs; with less, `exec` makes it.
pub(crate) const MKDIR_LEAST: Duration = Duration::from_secs(5);
/// The most `destroy` looks for its sandbox to be gone once asked.
pub(crate) const GONE_WAIT: Duration = Duration::from_secs(15);
/// The most a `create` whose answer was lost looks for its sandbox.
pub(crate) const RECOVER_MOST: Duration = Duration::from_secs(60);

/// Daytona's states (`SandboxState`): waking, running but busy, stopping,
/// stopped (each `start` wakes), failed, and gone.
const STARTING: &[&str] = &["creating", "restoring", "starting", "pending_build", "building_snapshot", "pulling_snapshot", "resuming"];
const BUSY: &[&str] = &["resizing", "snapshotting", "forking"];
const STOPPING: &[&str] = &["stopping", "pausing", "archiving"];
const STOPPED: &[&str] = &["stopped", "paused", "archived"];
const FAILED: &[&str] = &["error", "build_failed"];
/// Gone: what `GET /sandbox/{id}` shows from a `DELETE` until it answers
/// 404 (live, `destroying` for under 2 s).
const GONE: &[&str] = &["destroyed", "destroying"];

/// Which Daytona a credential is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiMode {
    /// `https://app.daytona.io/api`: Linux sandboxes.
    V0,
    /// `https://api.daytona.com`: Linux and Apple Silicon macOS sandboxes.
    V2,
}

impl ApiMode {
    /// `v0` or `v2`, case aside; anything else is no answer.
    pub fn parse(raw: &str) -> Option<ApiMode> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "v0" | "0" => Some(ApiMode::V0),
            "v2" | "2" => Some(ApiMode::V2),
            _ => None,
        }
    }

    /// Where it answers when no address is given.
    pub fn default_url(self) -> &'static str {
        match self {
            ApiMode::V0 => DEFAULT_URL,
            ApiMode::V2 => V2_URL,
        }
    }
}

/// The `api_version` a JSON credential names, if any: `v0` or `v2`.
pub fn asked_version(raw: &str) -> Result<Option<ApiMode>, String> {
    let raw = raw.trim();
    if !raw.starts_with('{') {
        return Ok(None);
    }
    let v: Value = serde_json::from_str(raw).map_err(|_| "the Daytona credential starts with `{` and is not JSON".to_owned())?;
    match ["api_version", "apiVersion"].iter().find_map(|n| v.get(*n).and_then(Value::as_str)) {
        None => Ok(None),
        Some(said) => ApiMode::parse(said).map(Some).ok_or_else(|| "the Daytona credential's `api_version` is `v0` or `v2`".to_owned()),
    }
}

/// Whether `url`'s host is Daytona v2's: `api.daytona.com`, or a region's
/// `api.<region>.daytona.com`.
pub fn is_v2_host(url: &str) -> bool {
    v2_host_region(url).is_some()
}

/// `Some(None)` for `api.daytona.com`, `Some(Some(region))` for
/// `api.<region>.daytona.com`, `None` for any other host.
pub fn v2_host_region(url: &str) -> Option<Option<String>> {
    let rest = url.trim().strip_prefix("https://").or_else(|| url.trim().strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    // A user name (`api.daytona.com:x@evil.example`) is another host: never v2's.
    if authority.contains('@') {
        return None;
    }
    let host = authority.split(':').next()?.to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    if host == "api.daytona.com" {
        return Some(None);
    }
    let region = host.strip_prefix("api.")?.strip_suffix(".daytona.com")?;
    (!region.is_empty() && region.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')).then(|| Some(region.to_owned()))
}

/// Which Daytona a credential is for: its `api_version` (or `version`,
/// the environment's), then its address (`url`), then its key.
pub fn api_mode(asked: Option<ApiMode>, url: Option<&str>, key: &str) -> ApiMode {
    if let Some(mode) = asked {
        return mode;
    }
    if let Some(url) = url {
        return if is_v2_host(url) { ApiMode::V2 } else { ApiMode::V0 };
    }
    if key.starts_with("dtn_") && key.len() <= V2_KEY_MOST {
        ApiMode::V2
    } else {
        ApiMode::V0
    }
}

/// What the kept secret holds.
#[derive(Clone, PartialEq, Eq)]
pub struct Credential {
    pub key: String,
    /// A self-hosted or regional API (`https://`).
    pub url: Option<String>,
    /// The region sandboxes are made in (`target`).
    pub target: Option<String>,
    /// The snapshot sandboxes start from: then no size is sent.
    pub snapshot: Option<String>,
}

impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credential").field("key", &"[redacted]").field("url", &self.url).field("target", &self.target).field("snapshot", &self.snapshot).finish()
    }
}

/// The kept secret read: a plain key, or JSON `{"api_key", "url"?,
/// "target"?, "snapshot"?}`. Its reasons never show it.
pub fn credential(raw: &str) -> Result<Credential, String> {
    let raw = raw.trim();
    if !raw.starts_with('{') {
        return Ok(Credential { key: raw.to_owned(), url: None, target: None, snapshot: None });
    }
    let v: Value = serde_json::from_str(raw).map_err(|_| "the Daytona credential starts with `{` and is not JSON".to_owned())?;
    let text = |names: &[&str]| names.iter().find_map(|n| v.get(*n).and_then(Value::as_str)).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let key = text(&["api_key", "apiKey", "key"]).ok_or("the Daytona credential's JSON has no `api_key`")?;
    let target = text(&["target", "region"]);
    if let Some(t) = &target {
        if t.len() > 64 || !t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) {
            return Err("the Daytona credential's `target` is a region's name: letters, digits, `-`, `_` or `.`".into());
        }
    }
    let snapshot = text(&["snapshot"]);
    if snapshot.as_ref().is_some_and(|s| s.chars().count() > 256 || s.chars().any(char::is_control)) {
        return Err("the Daytona credential's `snapshot` is a snapshot's name, at most 256 characters".into());
    }
    Ok(Credential { key, url: text(&["url", "api_url", "apiUrl"]), target, snapshot })
}

/// Where the plugin runs: its environment, read once.
pub struct Env {
    /// The kept secret as given.
    pub raw: Option<String>,
    /// `DAYTONA_API_URL`, which wins over the credential's `url`.
    pub url: Option<String>,
    /// `PILL_SANDBOX_DAYTONA_API_VERSION`, which the credential's own
    /// `api_version` wins over.
    pub version: Option<String>,
    pub started: Instant,
    pub poll: Duration,
    pub create_wait: Duration,
    pub resume_wait: Duration,
    pub exec_wait: Duration,
    pub overall: Duration,
}

impl Env {
    pub fn from_process() -> Env {
        use pill_sandbox_sdk::util::{first_var, millis, var};
        let started = Instant::now();
        let call_s = call_timeout(var(pill_sandbox_sdk::TIMEOUT_VAR).as_deref());
        let wait = |name: &str, given: u64, not_given: u64| {
            let asked: Option<u64> = var(name).and_then(|v| v.parse().ok());
            within_call(Duration::from_millis(asked.unwrap_or(if call_s.is_some() { given } else { not_given })), call_s)
        };
        Env {
            raw: first_var(&[KEY_VAR, CREDENTIAL_VAR]),
            url: var(URL_VAR),
            version: var(VERSION_VAR),
            started,
            poll: millis("PILL_SANDBOX_DAYTONA_POLL_MS", 1_000),
            create_wait: wait("PILL_SANDBOX_DAYTONA_CREATE_WAIT_MS", CREATE_WAIT_MS, CREATE_WAIT_MS),
            resume_wait: wait("PILL_SANDBOX_DAYTONA_RESUME_WAIT_MS", RESUME_WAIT_MS, OVERALL_MS),
            exec_wait: millis("PILL_SANDBOX_DAYTONA_EXEC_WAIT_MS", 30_000),
            overall: millis("PILL_SANDBOX_DAYTONA_DEADLINE_MS", OVERALL_MS),
        }
    }

    /// Every value never to be printed: the secret as given, and its key.
    pub fn secrets(&self) -> Vec<String> {
        let mut held: Vec<String> = self.raw.iter().cloned().collect();
        if let Some(Ok(c)) = self.raw.as_deref().map(credential) {
            held.push(c.key);
        }
        held
    }

    fn credential(&self) -> Result<Credential, Fail> {
        let raw = self.raw.as_deref().ok_or_else(|| Fail::new(1, codes::NO_CREDENTIAL, format!("no Daytona key: set {KEY_VAR} (or {CREDENTIAL_VAR})")))?;
        credential(raw).map_err(|why| Fail::new(1, codes::NO_CREDENTIAL, why))
    }

    /// Which Daytona the credential is for ([`api_mode`]).
    pub fn mode(&self, cred: &Credential) -> Result<ApiMode, Fail> {
        let raw = self.raw.as_deref().unwrap_or("");
        let said = asked_version(raw).map_err(|why| Fail::new(1, codes::NO_CREDENTIAL, why))?;
        let env = match self.version.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            Some(v) => Some(ApiMode::parse(v).ok_or_else(|| Fail::new(1, codes::NO_CREDENTIAL, format!("{VERSION_VAR} is `v0` or `v2`")))?),
            None => None,
        };
        let url = self.url.clone().or_else(|| cred.url.clone());
        Ok(api_mode(said.or(env), url.as_deref(), &cred.key))
    }

    /// The client, what the credential says besides the key, and which
    /// Daytona it is for.
    pub fn connect(&self) -> Result<(Api, Credential, ApiMode), Fail> {
        let cred = self.credential()?;
        let mode = self.mode(&cred)?;
        let base = self.base_for(&cred, mode);
        let api = client(&base, &cred.key).map_err(|why| Fail::new(1, codes::INTERNAL, why))?;
        Ok((api, cred, mode))
    }

    /// The address asked of: `DAYTONA_API_URL`, else the credential's
    /// `url`, else the mode's own.
    pub fn base_for(&self, cred: &Credential, mode: ApiMode) -> String {
        self.url.clone().or_else(|| cred.url.clone()).unwrap_or_else(|| mode.default_url().to_owned()).trim_end_matches('/').to_owned()
    }

    fn base(&self, cred: &Credential) -> String {
        self.url.clone().or_else(|| cred.url.clone()).unwrap_or_else(|| DEFAULT_URL.to_owned())
    }

    fn deadline(&self, wait: Duration, what: &'static str) -> Deadline {
        Deadline::within(wait.saturating_sub(self.started.elapsed()), what)
    }
}

/// A client of Daytona at `base` (its Platform API or a toolbox proxy),
/// sending its key as `Authorization: Bearer`.
pub fn client(base: &str, key: &str) -> Result<Api, String> {
    Api::new(&DAYTONA, base, Auth::Bearer(key.to_owned()), concat!("pill-sandbox-daytona/", env!("CARGO_PKG_VERSION")))
}

/// The toolbox proxy a sandbox's commands go through: the one Daytona
/// names, else its default. The key goes there too, so it is `https://`
/// (plain `http://` only to a loopback address, and only when the API
/// itself is one: a test's stand-in).
pub fn toolbox_base(api_base: &str, given: Option<&str>) -> Result<String, Fail> {
    let url = given.map(str::trim).filter(|u| !u.is_empty()).unwrap_or(DEFAULT_TOOLBOX).trim_end_matches('/').to_owned();
    check_base(&url).map_err(|why| Fail::bad_answer(format!("Daytona's toolbox proxy is not an address its key may go to: {why}")))?;
    if url.starts_with("http://") && !api_base.starts_with("http://") {
        return Err(Fail::bad_answer("Daytona named a plain http:// toolbox proxy for an https:// API"));
    }
    Ok(url)
}

/// An API's refusal as the spec says it: Daytona's own error names
/// (`"Not Found"`, `"Conflict"`) become `http_<status>`; 401, 403, 404, 402
/// and 429 the spec's codes.
pub(crate) fn fail(err: ApiError) -> Fail {
    let status = err.status();
    let odd = !err.code().bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    let mut fail: Fail = err.into();
    if let (Some(status), true) = (status, odd) {
        if !matches!(status, 401..=404 | 410 | 429) {
            fail.code = format!("http_{status}");
        }
    }
    fail
}

pub(crate) fn gone(err: &ApiError) -> bool {
    matches!(err.status(), Some(404 | 410))
}

pub(crate) fn passing(err: &ApiError) -> bool {
    err.is_network() || err.status().is_some_and(|s| s >= 500)
}

pub fn size(raw: &str) -> Result<&'static str, Fail> {
    one_of("--size", raw, &SIZE_NAMES)
}

pub fn resources(size: &str) -> Option<(u32, u32)> {
    SIZES.iter().find(|(name, _, _)| *name == size).map(|(_, cpu, ram)| (*cpu, *ram))
}

fn size_named(vcpu: u32, ram_gb: u32) -> Option<&'static str> {
    SIZES.iter().find(|(_, c, r)| *c == vcpu && *r == ram_gb).map(|(name, _, _)| *name)
}

/// Daytona's sizes as `describe.resources` says them (v1.2). CPU-only:
/// its GPU sandboxes are deleted when they stop, so pill offers none.
pub fn describe_resources() -> DescribeResources {
    DescribeResources {
        sizes: SIZES.iter().map(|(name, cpu, ram)| SizeTier::new(name, *cpu, *ram)).collect(),
        max_vcpu: Some(MAX_VCPU),
        max_ram_gb: Some(MAX_RAM_GB),
        // A sandbox asked no size is Daytona's default snapshot's.
        default_vcpu: Some(BASE_VCPU),
        default_ram_gb: Some(BASE_RAM_GB.into()),
        gpus: Vec::new(),
        // v2 keys alone (a v0 one refuses `--os macos`): a whole Apple
        // Silicon Mac of a model Daytona picks, with Xcode and the iOS
        // Simulator, billed 24 hours at least.
        macos: Some(DescribeMacos { min_lease_hours: Some(MACOS_LEASE_HOURS), vcpu: None, ram_gb: None, xcode_preinstalled: true }),
        ..DescribeResources::default()
    }
}

/// The handshake: no network, no key needed.
pub fn describe() -> Value {
    let d = Describe {
        api: API,
        name: "daytona.io".into(),
        secrets: vec![KEY_VAR.into()],
        setup_url: Some(SETUP_URL.into()),
        create: ["project", "ttl", "isolated", "os", "size", "vcpu", "ram_gb"].map(String::from).to_vec(),
        fields: Fields { active_count: true, live_sandboxes: true, owning_thread: true, image: false, age: true, resources: true, stop_action: true, warm_bases: false },
        // A Daytona sandbox's preview is private by default (`public:
        // false`): no inbound mode to name.
        capabilities: Some(Capabilities { endpoint: true, resume: true, closed_inbound: None, bind_all_interfaces: false, endpoint_revoke: false, renew: true, ..Capabilities::default() }),
        resources: Some(describe_resources()),
        tier: None,
    };
    serde_json::to_value(d).unwrap_or(Value::Null)
}

fn state_of(sandbox: &Value) -> &str {
    sandbox.get("state").and_then(Value::as_str).unwrap_or("")
}

/// Deleted, or being deleted: `destroyed`/`destroying`, or asked to be
/// (`desiredState: destroyed`).
pub fn is_gone(sandbox: &Value) -> bool {
    GONE.contains(&state_of(sandbox)) || sandbox.get("desiredState").and_then(Value::as_str) == Some("destroyed")
}

/// The spec's state for a Daytona sandbox.
pub fn spec_state(sandbox: &Value) -> &'static str {
    let state = state_of(sandbox);
    if state == "started" {
        "running"
    } else if STARTING.contains(&state) || BUSY.contains(&state) {
        "starting"
    } else {
        "stopped"
    }
}

/// Active, and pill's own (label `pill=1`): checked here too, so a server
/// that ignored the filter never shows another sandbox to pill.
fn active(sandbox: &Value) -> bool {
    let state = state_of(sandbox);
    let pill = sandbox.get("labels").and_then(|l| l.get("pill")).and_then(Value::as_str) == Some("1");
    pill && (state == "started" || STARTING.contains(&state) || BUSY.contains(&state))
}

fn reason(sandbox: &Value) -> String {
    sandbox.get("errorReason").and_then(Value::as_str).filter(|e| !e.is_empty()).map(|e| format!(": {}", e.chars().take(300).collect::<String>())).unwrap_or_default()
}

/// One sandbox as `list` shows it: the declared fields alone.
pub fn list_item(sandbox: &Value, now: i64) -> Option<Value> {
    let id = sandbox.get("id")?.as_str()?;
    let mut item = Map::new();
    item.insert("id".into(), json!(id));
    let labels = sandbox.get("labels");
    for (label, key) in [("pill_thread", "thread"), ("pill_project", "project")] {
        if let Some(v) = labels.and_then(|l| l.get(label)).and_then(Value::as_str).filter(|v| !v.is_empty()) {
            item.insert(key.into(), json!(v));
        }
    }
    if let Some(created) = sandbox.get("createdAt").and_then(epoch_s) {
        item.insert("up_s".into(), json!((now - created).max(0)));
    }
    if let Some(name) = sandbox.get("name").and_then(Value::as_str).map(clean_name).filter(|n| !n.is_empty() && n.as_str() != id) {
        item.insert("name".into(), json!(name));
    }
    if let Some(cpu) = positive(sandbox.get("cpu")) {
        item.insert("vcpu".into(), cpu);
    }
    if let Some(ram) = positive(sandbox.get("memory")) {
        item.insert("mem_gb".into(), ram);
    }
    Some(Value::Object(item))
}

/// Runs one command. `stdin` is read by `exec` alone. Its arguments are
/// read before the credential, then it goes to the Daytona the credential
/// is for ([`ApiMode`]).
pub fn run(args: &[String], env: &Env, stdin: &mut dyn FnMut() -> Result<Option<Vec<u8>>, Fail>) -> Result<Done, Fail> {
    let Some(command) = args.first() else {
        return Err(Fail::usage("name a command: describe, count, list, create, status, exec, sync, stop, kill, destroy, endpoint or resume"));
    };
    let rest = &args[1..];
    match command.as_str() {
        "describe" => Ok(Done::Json(describe())),
        "count" => {
            options(rest, &[])?;
            match env.connect()? {
                (api, _, ApiMode::V0) => count(&api, env),
                (api, cred, ApiMode::V2) => v2::count(&v2::V2::new(api, env, &cred)?, env),
            }
            .map(Done::Json)
        }
        "list" => {
            let given = options(rest, &["--cursor", "--project"])?;
            match env.connect()? {
                (api, _, ApiMode::V0) => list(&api, option(&given, "--cursor"), option(&given, "--project")),
                (api, cred, ApiMode::V2) => v2::list(&v2::V2::new(api, env, &cred)?, env, option(&given, "--project")),
            }
            .map(Done::Json)
        }
        "create" => {
            let (valued, isolated) = flag(rest, "--isolated")?;
            let given = options(&valued, &["--image", "--thread", "--project", "--ttl", "--size", "--vcpu", "--ram-gb", "--os"])?;
            let image = option(&given, "--image").ok_or_else(|| Fail::usage("`create` needs `--image`"))?;
            let thread = label("--thread", option(&given, "--thread").ok_or_else(|| Fail::usage("`create` needs `--thread`"))?)?;
            let macos = option(&given, "--os").map(|os| one_of("--os", &os.to_ascii_lowercase(), &OS_NAMES)).transpose()? == Some("macos");
            // A Mac's model holds its numbers, not the Linux sizes'.
            let (most_vcpu, most_ram) = if macos { (MACOS_MAX_VCPU, MACOS_MAX_RAM_GB) } else { (MAX_VCPU, MAX_RAM_GB) };
            let opts = CreateOpts {
                project: option(&given, "--project").map(|p| label("--project", p)).transpose()?,
                ttl_s: option(&given, "--ttl").map(|t| ttl_s(t, TTL_LEAST_S, TTL_MOST_S)).transpose()?,
                size: option(&given, "--size").map(size).transpose()?,
                vcpu: option(&given, "--vcpu").map(|v| count_up_to("--vcpu", v, most_vcpu)).transpose()?,
                ram_gb: option(&given, "--ram-gb").map(|v| count_up_to("--ram-gb", v, most_ram)).transpose()?,
                isolated,
                macos,
            };
            if opts.size.is_some() && (opts.vcpu.is_some() || opts.ram_gb.is_some()) {
                return Err(Fail::invalid_input("name a `--size`, or `--vcpu` and `--ram-gb`, not both"));
            }
            if macos && opts.size.is_some() {
                return Err(Fail::invalid_input("Daytona's macOS sandboxes are a whole Apple Silicon Mac, never a named size: leave out `--size` (`--vcpu` and `--ram-gb` may ask its share)"));
            }
            match env.connect()? {
                (_, _, ApiMode::V0) if macos => Err(Fail::unsupported(format!(
                    "Daytona macOS sandboxes require a Daytona v2 project API key from app.daytona.com (api.daytona.com); this credential is for Daytona v0 (app.daytona.io). Make one at {V2_SETUP_URL}"
                ))),
                (api, cred, ApiMode::V0) => create(&api, env, &cred, image, thread, &opts),
                (api, cred, ApiMode::V2) => v2::create(&v2::V2::new(api, env, &cred)?, env, &cred, image, thread, &opts),
            }
            .map(Done::Json)
        }
        "status" | "stop" | "kill" | "destroy" | "resume" => {
            let (before, id, more) = after_dashes(rest, command)?;
            options(before, &[])?;
            no_more(more, command)?;
            match env.connect()? {
                (api, _, ApiMode::V0) => match command.as_str() {
                    "status" => status(&api, id),
                    "stop" => stop(&api, env, id, false),
                    "kill" => stop(&api, env, id, true),
                    "destroy" => destroy(&api, env, id),
                    _ => resume(&api, env, id),
                },
                (api, cred, ApiMode::V2) => {
                    let d = v2::V2::new(api, env, &cred)?;
                    match command.as_str() {
                        "status" => v2::status(&d, env, id),
                        "stop" => v2::stop(&d, env, id, false),
                        "kill" => v2::stop(&d, env, id, true),
                        "destroy" => v2::destroy(&d, env, id),
                        _ => v2::resume(&d, env, id),
                    }
                }
            }
            .map(Done::Json)
        }
        "exec" => {
            let (before, id, cmd) = after_dashes(rest, "exec")?;
            options(before, &[])?;
            if cmd.is_empty() {
                return Err(Fail::usage("`exec` takes a command after the sandbox's id"));
            }
            let (api, cred, mode) = env.connect()?;
            let input = stdin()?;
            match mode {
                ApiMode::V0 => exec(&api, env, &cred, id, cmd, input),
                ApiMode::V2 => v2::exec(&v2::V2::new(api, env, &cred)?, env, id, cmd, input),
            }
        }
        "sync" => {
            let (before, id, more) = after_dashes(rest, "sync")?;
            no_more(more, "sync")?;
            let given = options(before, &["--to"])?;
            let to = option(&given, "--to").ok_or_else(|| Fail::usage("`sync` needs `--to <path>`"))?;
            match env.connect()? {
                (api, cred, ApiMode::V0) => sync(&api, env, &cred, id, Path::new(to)),
                (api, cred, ApiMode::V2) => v2::sync(&v2::V2::new(api, env, &cred)?, env, id, Path::new(to)),
            }
            .map(Done::Json)
        }
        "endpoint" => {
            let (before, id, more) = after_dashes(rest, "endpoint")?;
            let opts: Vec<String> = before.iter().chain(more).cloned().collect();
            let (valued, public) = flag(&opts, "--public")?;
            let given = options(&valued, &["--port"])?;
            let port = port(option(&given, "--port").ok_or_else(|| Fail::usage("`endpoint` needs `--port <p>`"))?)?;
            if RESERVED_PORTS.contains(&port) {
                return Err(Fail::invalid_input(format!("port {port} is Daytona's own (2280, 22222 and 33333 are kept for its daemon)")));
            }
            if public {
                return Err(Fail::unsupported("Daytona makes a whole sandbox public, never one port: `endpoint --public` is not offered"));
            }
            match env.connect()? {
                (api, _, ApiMode::V0) => endpoint(&api, env, id, port),
                (api, cred, ApiMode::V2) => {
                    if v2::RESERVED_PORTS.contains(&port) {
                        return Err(Fail::invalid_input(format!("port {port} is Daytona's own (2280, 2281, 22220, 22222 and 33333 are kept for its daemon)")));
                    }
                    v2::endpoint(&v2::V2::new(api, env, &cred)?, env, id, port)
                }
            }
            .map(Done::Json)
        }
        "warm" => Err(Fail::unsupported("Daytona keeps no warm bases for pill (`warm_bases` is not declared)")),
        other => Err(Fail::unknown_command(other)),
    }
}

fn label<'a>(option: &str, raw: &'a str) -> Result<&'a str, Fail> {
    if raw.is_empty() || raw.chars().count() > 256 || raw.chars().any(char::is_control) {
        return Err(Fail::invalid_input(format!("`{option}` is 1 to 256 characters, none of them a control character")));
    }
    Ok(raw)
}

/// `labels=` for Daytona's list: URL-encoded JSON.
pub(crate) fn labels_query(labels: &[(&str, &str)]) -> String {
    let map: Map<String, Value> = labels.iter().map(|(k, v)| ((*k).to_owned(), json!(v))).collect();
    query(&Value::Object(map).to_string())
}

/// One page of sandboxes with `labels`, and the next's cursor.
fn page(api: &Api, labels: &[(&str, &str)], cursor: Option<&str>, within: Duration) -> Result<(Vec<Value>, Option<String>), Fail> {
    let mut path = format!("/sandbox?labels={}&limit={PAGE}", labels_query(labels));
    if let Some(cursor) = cursor {
        path.push_str(&format!("&cursor={}", query(cursor)));
    }
    let got = api.call(Method::GET, &path, None, &[], within).map_err(fail)?;
    // `{items, nextCursor}`; an older API answers the list alone.
    let (items, next) = match &got {
        Value::Array(items) => (items.clone(), None),
        _ => match got.get("items") {
            Some(Value::Array(items)) => (items.clone(), got.get("nextCursor").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_owned)),
            _ => return Err(Fail::bad_answer("Daytona's list of sandboxes is not a list")),
        },
    };
    Ok((items, next))
}

pub fn count(api: &Api, env: &Env) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, "count");
    let (mut n, mut cursor) = (0u64, None::<String>);
    for _ in 0..500 {
        let (items, next) = page(api, &[("pill", "1")], cursor.as_deref(), deadline.request()?)?;
        n += items.iter().filter(|s| active(s)).count() as u64;
        match next {
            Some(next) if Some(&next) != cursor.as_ref() => cursor = Some(next),
            _ => return Ok(json!({ "active": n })),
        }
    }
    Err(Fail::timeout("Daytona's list of sandboxes did not end within 500 pages"))
}

pub fn list(api: &Api, cursor: Option<&str>, project: Option<&str>) -> Result<Value, Fail> {
    let mut labels = vec![("pill", "1")];
    if let Some(project) = project {
        labels.push(("pill_project", project));
    }
    let (items, next) = page(api, &labels, cursor, REQUEST)?;
    let now = now_s();
    let sandboxes: Vec<Value> = items.iter().filter(|s| active(s)).filter_map(|s| list_item(s, now)).collect();
    Ok(json!({ "sandboxes": sandboxes, "next": next }))
}

fn get(api: &Api, id: &str, within: Duration) -> Result<Value, ApiError> {
    api.call(Method::GET, &format!("/sandbox/{}", segment(id)), None, &[], within)
}

/// What `create` is given besides its base and thread.
#[derive(Debug, Clone, Default)]
pub struct CreateOpts<'a> {
    pub project: Option<&'a str>,
    /// `autoStopInterval`: stopped (files kept) once idle this long; none
    /// is a day ([`TTL_MOST_S`]), never Daytona's 15-minute default.
    pub ttl_s: Option<u64>,
    pub size: Option<&'static str>,
    pub vcpu: Option<u32>,
    pub ram_gb: Option<u32>,
    /// None of the account's environment: Daytona gives a sandbox none
    /// unless asked (no `env`, `secrets` or `volumes` are sent).
    pub isolated: bool,
    /// v1.3 `--os macos`: a whole Apple Silicon Mac (Daytona v2 alone).
    pub macos: bool,
}

impl CreateOpts<'_> {
    /// The vCPUs and GiB asked for, and the size's name when it is one;
    /// `None` when none was: `--size`, `--vcpu` or `--ram-gb`, or an
    /// `--image` naming a size other than `default`.
    pub(crate) fn sized(&self, image: &str) -> Option<((u32, u32), Option<&'static str>)> {
        match (self.vcpu, self.ram_gb) {
            (Some(c), Some(r)) => Some(((c, r), size_named(c, r))),
            (Some(c), None) => Some(((c, (c * 2).min(MAX_RAM_GB)), size_named(c, (c * 2).min(MAX_RAM_GB)))),
            (None, Some(r)) => Some((((r / 2).max(1), r), size_named((r / 2).max(1), r))),
            (None, None) => {
                let name = self.size.or_else(|| SIZE_NAMES.iter().copied().find(|s| *s == image && *s != DEFAULT_SIZE))?;
                Some((resources(name).unwrap_or((2, 4)), Some(name)))
            }
        }
    }
}

/// GiB of disk for a sized sandbox, as Daytona's own sizes have it
/// (`daytona-small` 3, `-medium` 8, `-large` 10).
pub fn disk_gb(vcpu: u32, ram_gb: u32) -> u32 {
    if vcpu <= 1 && ram_gb <= 2 {
        3
    } else if vcpu <= 2 && ram_gb <= 4 {
        8
    } else {
        10
    }
}

/// The body `create` sends Daytona (`CreateSandbox`). Asked no size: no
/// `cpu`, `memory`, `disk` or snapshot, so Daytona gives its default
/// snapshot (a size beside any snapshot, its default one too, is refused).
/// A configured snapshot: that, and no size. Sized: `cpu`, `memory` and
/// `disk`, built `FROM` [`SIZED_IMAGE`]. `tag` labels it, so an answer
/// lost on the way finds it again.
pub fn create_body(image: &str, thread: &str, opts: &CreateOpts, cred: &Credential, tag: &str) -> Value {
    let mut body = json!({ "labels": label_map(thread, opts.project, tag), "public": false });
    if let Some(target) = &cred.target {
        body["target"] = json!(target);
    }
    match (&cred.snapshot, opts.sized(image)) {
        (Some(snapshot), _) => body["snapshot"] = json!(snapshot),
        (None, Some(((cpu, memory), _))) => {
            body["cpu"] = json!(cpu);
            body["memory"] = json!(memory);
            body["disk"] = json!(disk_gb(cpu, memory));
            body["buildInfo"] = json!({ "dockerfileContent": format!("FROM {SIZED_IMAGE}\n") });
        }
        (None, None) => {}
    }
    let ttl = opts.ttl_s.unwrap_or(TTL_MOST_S);
    body["autoStopInterval"] = json!(ttl.clamp(TTL_LEAST_S, TTL_MOST_S).div_ceil(60));
    body
}

/// A pill sandbox's labels: `pill`, its thread, its project, and the tag
/// its create is found again by.
pub(crate) fn label_map(thread: &str, project: Option<&str>, tag: &str) -> Map<String, Value> {
    let mut labels = Map::new();
    labels.insert("pill".into(), json!("1"));
    labels.insert("pill_thread".into(), json!(thread));
    if let Some(project) = project.filter(|p| !p.is_empty()) {
        labels.insert("pill_project".into(), json!(project));
    }
    labels.insert("pill_create".into(), json!(tag));
    labels
}

/// The sandbox labelled `pill_create=tag`, if one was made: an error when
/// Daytona could not say.
fn made_with(api: &Api, tag: &str, within: Duration) -> Result<Option<Value>, Fail> {
    Ok(page(api, &[("pill_create", tag)], None, within)?.0.into_iter().find(|s| s.get("id").and_then(Value::as_str).is_some()))
}

/// A `POST /sandbox` whose answer was lost: the sandbox it made, looked for
/// by its label. Daytona's list is eventually consistent, so it is looked
/// for again after each wait; asked again only once two looks in a row
/// answered that there is none, never after a look that failed. Looks
/// that keep failing end it after [`RECOVER_MOST`] with their error.
fn recover(api: &Api, env: &Env, body: &Value, tag: &str, deadline: &Deadline, lost: ApiError) -> Result<Value, Fail> {
    let mut why = fail(lost);
    let mut none_seen = 0;
    let started = Instant::now();
    while deadline.left() > env.poll + Duration::from_secs(1) && started.elapsed() < RECOVER_MOST {
        std::thread::sleep(env.poll);
        match made_with(api, tag, deadline.request()?) {
            Ok(Some(found)) => return Ok(found),
            Ok(None) if none_seen >= 1 => return api.call(Method::POST, "/sandbox", Some(body), &[], deadline.request()?).map_err(fail),
            Ok(None) => none_seen += 1,
            Err(failed) => {
                none_seen = 0;
                why = failed;
            }
        }
    }
    Err(why)
}

/// `create`: a sandbox for `thread`, waited for until it has started, its
/// work folder made. Still starting when the time is up: `starting`. A
/// sandbox that failed is deleted, and one that could not be deleted is
/// `starting` too, for pill to destroy.
pub fn create(api: &Api, env: &Env, cred: &Credential, image: &str, thread: &str, opts: &CreateOpts) -> Result<Value, Fail> {
    let deadline = env.deadline(env.create_wait, "create");
    let tag: String = idempotency_key("").chars().take(24).collect();
    let body = create_body(image, thread, opts, cred, &tag);
    // The size it was built at, when it is one of the named sizes; unsized,
    // Daytona's default snapshot, which is `default` (so the hub can warn a
    // job that asked for another image that it started from `default`).
    let started_as = if cred.snapshot.is_some() {
        None
    } else {
        match opts.sized(image) {
            Some((_, name)) => name,
            None => Some(DEFAULT_SIZE),
        }
    };
    let said = |mut out: Value| {
        if let Some(size) = started_as {
            out["image"] = json!(size);
        }
        out
    };
    // Daytona takes no idempotency key: an answer lost on the way is looked
    // for by its label before it is asked again, so it is never made twice.
    let made = match api.call(Method::POST, "/sandbox", Some(&body), &[], deadline.request()?) {
        Err(err) if err.is_transient() => recover(api, env, &body, &tag, &deadline, err)?,
        got => got.map_err(fail)?,
    };
    let id = made.get("id").and_then(Value::as_str).ok_or_else(|| Fail::bad_answer("Daytona made a sandbox and gave no id"))?.to_owned();
    sandbox_id(&id).map_err(|_| Fail::bad_answer("Daytona gave a sandbox id pill cannot pass on"))?;
    // Never left running up a bill because the create's time was spent.
    // Not deleted, it is `starting`, so pill knows of it and destroys it.
    let failed = |fail: Fail| {
        let deleted = destroy_within(api, env, &id, deadline.cleanup());
        let held = env.secrets();
        failed_create(said(json!({ "id": id, "state": "starting" })), fail, deleted, &held.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let mut sandbox = made;
    while state_of(&sandbox) != "started" {
        let state = state_of(&sandbox).to_owned();
        if FAILED.contains(&state.as_str()) || GONE.contains(&state.as_str()) || STOPPED.contains(&state.as_str()) {
            let why = reason(&sandbox);
            return failed(Fail::new(1, codes::CREATE_FAILED, format!("Daytona's sandbox {id} did not start (it is {state}){why}")));
        }
        if deadline.left() < env.poll + Duration::from_millis(500) {
            return Ok(said(json!({ "id": id, "state": "starting" })));
        }
        std::thread::sleep(env.poll);
        // The id is known from here on: out of time is `starting` with it,
        // and a refusal deletes the sandbox before it is told.
        let Ok(within) = deadline.request() else {
            return Ok(said(json!({ "id": id, "state": "starting" })));
        };
        match get(api, &id, within) {
            Ok(now) => sandbox = now,
            // A moment's trouble, a sandbox not listed yet, or asked too often: look again.
            Err(err) if passing(&err) || gone(&err) || err.status() == Some(429) => {}
            Err(err) => return failed(fail(err)),
        }
    }
    // `exec` runs in the work folder, and `sync` copies it back. Making it
    // now proves the sandbox takes commands; with too little time left it
    // is left to `exec`, which makes it before every command.
    if deadline.left() < MKDIR_LEAST {
        return Ok(said(json!({ "id": id, "state": "running" })));
    }
    let asking = Asking { retry_for: Duration::from_secs(10), poll: env.poll, most: deadline.left() };
    let made_dir = toolbox(api, env, cred, &id, &deadline).and_then(|tb| command(&tb, &id, &format!("mkdir -p {WORK_DIR}"), 15, asking));
    let broke = match made_dir {
        Ok(Ran { code: 0, .. }) => None,
        Ok(ran) => Some(format!("it exited {}", ran.code)),
        Err(fail) => Some(fail.message),
    };
    if let Some(why) = broke {
        return failed(Fail::new(1, codes::CREATE_FAILED, format!("Daytona's sandbox {id} could not make its work folder: {why}")));
    }
    Ok(said(json!({ "id": id, "state": "running" })))
}

/// `status`: the spec's state; a sandbox deleted or being deleted is
/// `not_found`, never `stopped`.
pub fn status(api: &Api, id: &str) -> Result<Value, Fail> {
    let sandbox = get(api, id, REQUEST).map_err(fail)?;
    if is_gone(&sandbox) {
        return Err(Fail::new(1, codes::NOT_FOUND, format!("Daytona's sandbox {id} is {}", state_of(&sandbox))));
    }
    Ok(json!({ "id": id, "state": spec_state(&sandbox) }))
}

/// `stop` (`POST /stop`, its files kept: pill syncs before it asks) and
/// `kill` (`POST /stop?force=true`, SIGKILL). `kill` takes a sandbox
/// already gone as stopped; `stop` reports it not found. One already
/// stopped is stopped.
pub fn stop(api: &Api, env: &Env, id: &str, kill: bool) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, if kill { "kill" } else { "stop" });
    let path = format!("/sandbox/{}/stop{}", segment(id), if kill { "?force=true" } else { "" });
    match api.call(Method::POST, &path, None, &[], deadline.request()?) {
        Ok(_) => {}
        Err(err) if kill && gone(&err) => {}
        Err(err) if matches!(err.status(), Some(400 | 409)) => {
            let now = get(api, id, deadline.request()?).map_err(fail)?;
            let state = state_of(&now);
            if state == "started" || STARTING.contains(&state) || BUSY.contains(&state) {
                return Err(fail(err));
            }
        }
        Err(err) => return Err(fail(err)),
    }
    Ok(json!({ "id": id, "state": "stopped" }))
}

/// `destroy`: `DELETE /sandbox/{id}`. One already gone is destroyed; one
/// in the middle of a change is asked again until the time is up. Daytona
/// deletes after it answers (`destroying`), so it is looked at until it is
/// gone (404, or `destroyed`) while there is time: what pill asks next
/// (`status`, `list`) sees it gone.
pub fn destroy(api: &Api, env: &Env, id: &str) -> Result<Value, Fail> {
    destroy_by(api, env, id, &env.deadline(env.overall, "destroy"))
}

/// `destroy` within `within`, not `destroy`'s own time: a failed `create`'s
/// cleanup, in what is left of the create's ([`Deadline::cleanup`]).
pub fn destroy_within(api: &Api, env: &Env, id: &str, within: Duration) -> Result<Value, Fail> {
    destroy_by(api, env, id, &Deadline::within(within, "destroy"))
}

fn destroy_by(api: &Api, env: &Env, id: &str, deadline: &Deadline) -> Result<Value, Fail> {
    let path = format!("/sandbox/{}", segment(id));
    loop {
        match api.call(Method::DELETE, &path, None, &[], deadline.request()?) {
            Ok(_) => break,
            Err(err) if gone(&err) => break,
            Err(err) if matches!(err.status(), Some(400 | 409)) && deadline.left() > env.poll + Duration::from_secs(1) => std::thread::sleep(env.poll),
            Err(err) => return Err(fail(err)),
        }
    }
    // Asked: destroyed, however the looks end.
    let looking = Instant::now();
    while deadline.left() > env.poll + Duration::from_secs(1) && looking.elapsed() < GONE_WAIT {
        let Ok(within) = deadline.request() else { break };
        match get(api, id, within) {
            Ok(now) if state_of(&now) == "destroyed" => break,
            Ok(_) => {}
            Err(err) if gone(&err) => break,
            Err(err) if passing(&err) || err.status() == Some(429) => {}
            Err(_) => break,
        }
        std::thread::sleep(env.poll);
    }
    Ok(json!({ "id": id, "state": "destroyed" }))
}

/// Starts a running sandbox's idle timer again (`path`: v0's
/// `last-activity`, v2's `reset-idle-timer`). A few seconds of what
/// `resume` has left at most, and never its failure: refused or not
/// answered, the timer is as it was, which is said on stderr.
pub(crate) fn still_used(api: &Api, path: &str, deadline: &Deadline) {
    if let Ok(within) = deadline.request() {
        if let Err(err) = api.call(Method::POST, path, None, &[], within.min(Duration::from_secs(10))) {
            eprintln!("warning: the sandbox's idle timer was not started again: {err}");
        }
    }
}

/// `resume`: wakes a stopped, paused or archived sandbox (`POST /start`)
/// and waits until it has started. Started is running, waking is waited
/// for, a stop still going is waited out. Back to stopped once its start
/// was taken (past a few looks Daytona may need to say so) is
/// `resume_failed`; gone is `not_found`. Still waking when the time is up:
/// `starting`. One found running has its idle timer started again.
pub fn resume(api: &Api, env: &Env, id: &str) -> Result<Value, Fail> {
    let deadline = env.deadline(env.resume_wait, "resume");
    let running = || Ok(json!({ "id": id, "state": "running" }));
    let out_of_time = |waking: bool| {
        if waking {
            Ok(json!({ "id": id, "state": "starting" }))
        } else {
            Err(Fail::timeout(format!("`resume` did not finish within {} ms", env.resume_wait.as_millis())))
        }
    };
    let (mut waking, mut asked, mut stale) = (false, false, 0u32);
    loop {
        let Ok(within) = deadline.request() else { return out_of_time(waking) };
        let sandbox = match get(api, id, within) {
            Ok(s) => s,
            Err(err) if passing(&err) => {
                if deadline.left() < env.poll + Duration::from_millis(200) {
                    return out_of_time(waking);
                }
                std::thread::sleep(env.poll);
                continue;
            }
            Err(err) => return Err(fail(err)),
        };
        let state = state_of(&sandbox);
        if is_gone(&sandbox) {
            return Err(Fail::new(1, codes::NOT_FOUND, format!("Daytona's sandbox {id} is {state}")));
        }
        if state == "started" {
            if !waking {
                still_used(api, &format!("/sandbox/{}/last-activity", segment(id)), &deadline);
            }
            return running();
        }
        if STARTING.contains(&state) || BUSY.contains(&state) {
            waking = true;
        } else if STOPPING.contains(&state) {
            // A stop, pause or archive still going: waited out, then woken.
        } else if FAILED.contains(&state) {
            return Err(Fail::new(1, codes::RESUME_FAILED, format!("Daytona's sandbox {id} did not start again (it is {state}){}", reason(&sandbox))));
        } else if STOPPED.contains(&state) && asked {
            stale += 1;
            if stale > 3 {
                return Err(Fail::new(1, codes::RESUME_FAILED, format!("Daytona's sandbox {id} did not start again (it is {state}){}", reason(&sandbox))));
            }
        } else if STOPPED.contains(&state) {
            match api.call(Method::POST, &format!("/sandbox/{}/start", segment(id)), None, &[], deadline.request()?) {
                Ok(now) => {
                    asked = true;
                    waking = true;
                    if state_of(&now) == "started" {
                        return running();
                    }
                    continue;
                }
                Err(err) if gone(&err) => return Err(fail(err)),
                // A change under way: look again.
                Err(err) if matches!(err.status(), Some(400 | 409)) => {}
                Err(err) => return Err(fail(err)),
            }
        }
        if deadline.left() < env.poll + Duration::from_millis(200) {
            return out_of_time(waking);
        }
        std::thread::sleep(env.poll);
    }
}

/// How a command is asked: again for `retry_for` while its sandbox is not
/// taking commands yet, each request within `most`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Asking {
    pub(crate) retry_for: Duration,
    pub(crate) poll: Duration,
    pub(crate) most: Duration,
}

/// A sandbox's toolbox: its proxy, and the key that goes there.
pub struct Toolbox {
    pub(crate) api: Api,
    pub(crate) base: String,
    pub(crate) key: String,
}

/// The toolbox of sandbox `id`: its proxy as Daytona names it.
fn toolbox(api: &Api, env: &Env, cred: &Credential, id: &str, deadline: &Deadline) -> Result<Toolbox, Fail> {
    let got = api.call(Method::GET, &format!("/sandbox/{}/toolbox-proxy-url", segment(id)), None, &[], deadline.request()?).map_err(fail)?;
    let base = toolbox_base(&env.base(cred), got.get("url").and_then(Value::as_str))?;
    let api = client(&base, &cred.key).map_err(|why| Fail::new(1, codes::INTERNAL, why))?;
    Ok(Toolbox { api, base, key: cred.key.clone() })
}

/// How a command in the sandbox ended: its exit code and its output
/// (stdout and stderr as one, as Daytona gives them), or stopped for
/// running past its time (exit 124, with what it had printed).
pub(crate) struct Ran {
    pub(crate) code: i32,
    pub(crate) output: String,
    pub(crate) timed_out: bool,
}

/// The exit code of a command stopped for running too long (as `timeout`).
pub const TIMED_OUT_EXIT: i32 = 124;

/// Runs `script` in the sandbox as `sh -c '<script>'` and waits up to
/// `timeout_s`. Asked again only while the sandbox is not taking commands
/// (409, 423, 425), never once it may have run. Daytona's own timeout
/// (408) is exit 124, as `timeout` has it.
fn command(tb: &Toolbox, id: &str, script: &str, timeout_s: u64, how: Asking) -> Result<Ran, Fail> {
    let started = Instant::now();
    let path = format!("/{}/process/execute", segment(id));
    let body = json!({ "command": shell_line(&["sh".to_owned(), "-c".to_owned(), script.to_owned()]), "timeout": timeout_s });
    loop {
        match tb.api.call(Method::POST, &path, Some(&body), &[], Duration::from_secs(timeout_s + 15).min(how.most)) {
            Ok(done) => {
                let code = done.get("exitCode").and_then(Value::as_i64).ok_or_else(|| Fail::bad_answer("Daytona ran the command and gave no exit code"))?;
                let output = done.get("result").and_then(Value::as_str).unwrap_or("").to_owned();
                return Ok(Ran { code: exit_code(code), output, timed_out: false });
            }
            Err(err) if err.status() == Some(408) => {
                let output = err.body().and_then(|b| b.get("result")).and_then(Value::as_str).unwrap_or("").to_owned();
                return Ok(Ran { code: TIMED_OUT_EXIT, output, timed_out: true });
            }
            Err(err) if matches!(err.status(), Some(409 | 423 | 425)) && started.elapsed() < how.retry_for => std::thread::sleep(how.poll),
            Err(err) => return Err(fail(err)),
        }
    }
}

/// The script `exec` runs: the command in the work folder, made first if
/// it is not there yet. With `stdin_dir` (its owner's alone, holding the
/// stdin uploaded as `in`), stdin is opened, then its file removed, before
/// the command runs.
pub fn exec_script(cmd: &[String], stdin_dir: Option<&str>) -> String {
    let line = shell_line(cmd);
    match stdin_dir {
        None => format!("mkdir -p {WORK_DIR} && cd {WORK_DIR} && {line}"),
        Some(dir) => format!("exec < {dir}/in && rm -f {dir}/in && mkdir -p {WORK_DIR} && cd {WORK_DIR} && {line}"),
    }
}

/// Prints the stdout and stderr `$d` holds (`o`, `e`) in base64 after
/// `marker`'s lines (`-o`, `-e`, then `-z` once both are whole), then
/// removes `$d`. Each file goes to `base64` on its stdin: a Mac's BSD
/// `base64` takes no file argument as GNU's does (it reads `-i <file>`).
fn print_frame(marker: &str) -> String {
    format!("printf '\\n%s\\n' {marker}-o; base64 < \"$d/o\" 2>/dev/null; printf '%s\\n' {marker}-e; base64 < \"$d/e\" 2>/dev/null; printf '%s\\n' {marker}-z; rm -rf \"$d\"")
}

/// `script` with its output made binary-safe: Daytona gives a command's
/// stdout and stderr as one JSON string, every byte that is not UTF-8
/// lost. So the command writes them to files in `dir` (its owner's alone:
/// made here, or by `exec` beforehand when `made`), printed in base64
/// once it ends ([`frame_output`] reads them back), and `dir` removed; the
/// exit code is the command's. A command it starts in the background
/// (`setsid ... &`) is never waited for: it holds a file, not Daytona's
/// pipe.
pub fn frame_script(script: &str, dir: &str, marker: &str, made: bool) -> String {
    let make = if made { "" } else { "mkdir -m 700 \"$d\" || exit 125; " };
    format!("d={dir}; {make}( {script} ) >\"$d/o\" 2>\"$d/e\"; c=$?; {}; exit $c", print_frame(marker))
}

/// What a framed command stopped before it printed (Daytona's own timeout
/// kills it) had written, printed as [`frame_script`] prints it and `dir`
/// removed; nothing when `dir` is gone.
pub fn leftover_script(dir: &str, marker: &str) -> String {
    format!("d={dir}; [ -d \"$d\" ] || exit 0; {}", print_frame(marker))
}

/// A [`frame_script`]'s output back as stdout and stderr, byte for byte;
/// `None` unless both arrived whole. The last of each marker line is the
/// frame's (base64 holds no `-`), so anything printed before it is passed
/// over.
pub fn frame_output(output: &str, marker: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let (o, e, z) = (format!("{marker}-o"), format!("{marker}-e"), format!("{marker}-z"));
    let end = output.rfind(&z)?;
    let err_at = output[..end].rfind(&e)?;
    let out_at = output[..err_at].rfind(&o)?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let decode = |text: &str| b64.decode(text.bytes().filter(|b| !b.is_ascii_whitespace()).collect::<Vec<u8>>()).ok();
    Some((decode(&output[out_at + o.len()..err_at])?, decode(&output[err_at + e.len()..end])?))
}

/// A path under `/tmp` no other call names.
pub(crate) fn scratch(what: &str) -> String {
    let tag: String = idempotency_key("").chars().take(16).collect();
    format!("/tmp/pill-{what}-{tag}")
}

/// `exec`: the command's stdout, stderr and exit code, passed through byte
/// for byte ([`frame_script`]). Its output goes to a folder its owner
/// alone may read, removed however it ends. stdin never goes in a command
/// line (where `ps` shows it): it is uploaded through the toolbox's Files
/// API into that folder, opened, and removed before the command runs.
pub fn exec(api: &Api, env: &Env, cred: &Credential, id: &str, cmd: &[String], stdin: Option<Vec<u8>>) -> Result<Done, Fail> {
    let deadline = env.deadline(env.exec_wait.max(Duration::from_secs(30)), "exec");
    let tb = toolbox(api, env, cred, id, &deadline)?;
    let how = Asking { retry_for: env.exec_wait, poll: env.poll, most: Duration::from_secs(COMMAND_S + 15) };
    let dir = scratch("exec");
    let marker = format!("pill-out-{}", idempotency_key("").chars().take(16).collect::<String>());
    let ran = match stdin.filter(|s| !s.is_empty()) {
        None => command(&tb, id, &frame_script(&exec_script(cmd, None), &dir, &marker, false), COMMAND_S, how),
        Some(bytes) => {
            let made = command(&tb, id, &format!("mkdir -m 700 {dir}"), 15, how)?;
            if made.code != 0 {
                return Err(Fail::new(1, codes::BAD_STDIN, format!("stdin could not be passed to the sandbox: {}", made.output.chars().take(300).collect::<String>().trim())));
            }
            upload::upload(&DAYTONA, &tb.base, &tb.key, &format!("/{}/files/upload?path={}", segment(id), query(&format!("{dir}/in"))), &bytes, Duration::from_secs(60))
                .map_err(fail)
                .and_then(|()| command(&tb, id, &frame_script(&exec_script(cmd, Some(&dir)), &dir, &marker, true), COMMAND_S, how))
        }
    };
    let ran = ran.inspect_err(|_| {
        let _ = command(&tb, id, &format!("rm -rf {dir}"), 15, how);
    })?;
    let (stdout, mut stderr) = match frame_output(&ran.output, &marker) {
        Some(both) => both,
        // Stopped before it printed its output: what it wrote, read back.
        None => match command(&tb, id, &leftover_script(&dir, &marker), 30, how).ok().and_then(|left| frame_output(&left.output, &marker)) {
            Some(both) => both,
            // Never the frame's text passed off as the command's output.
            None => {
                let _ = command(&tb, id, &format!("rm -rf {dir}"), 15, how);
                if !ran.timed_out {
                    return Err(Fail::bad_answer("Daytona's toolbox answered the command's output without its frame, and it could not be read back"));
                }
                (Vec::new(), Vec::new())
            }
        },
    };
    if ran.timed_out {
        stderr.extend_from_slice(format!("\npill-sandbox-daytona: the command ran past {COMMAND_S} s and was stopped\n").as_bytes());
    }
    Ok(Done::Passed { stdout, stderr, exit: ran.code })
}

/// The script that packs the work folder into `file` (its owner's alone)
/// and prints its size, or `none` with no work folder. tar's complaints are
/// printed only when packing fails (Daytona gives stdout and stderr as one).
/// POSIX for a Mac too: no `._` files of its attributes in the pack
/// (`COPYFILE_DISABLE`), and the size without the spaces BSD `wc` pads.
pub fn sync_pack_script(file: &str) -> String {
    format!("d={WORK_DIR}; if [ ! -d \"$d\" ]; then echo none; exit 0; fi; umask 077; f={file}; err=$(COPYFILE_DISABLE=1 tar -C \"$d\" -czf \"$f\" . 2>&1) || {{ rm -f \"$f\"; printf '%s\\n' \"$err\"; exit 1; }}; wc -c < \"$f\" | tr -d ' '")
}

pub fn sync_read_script(file: &str, offset: usize) -> String {
    format!("tail -c +{} {file} 2>/dev/null | head -c {SYNC_PIECE} | base64", offset + 1)
}

/// `sync`: the work folder packed in the sandbox, read back in pieces,
/// checked by its size, and unpacked under `to` and nowhere else. The
/// packed file is removed however it ends.
pub fn sync(api: &Api, env: &Env, cred: &Credential, id: &str, to: &Path) -> Result<Value, Fail> {
    let tb = toolbox(api, env, cred, id, &env.deadline(SYNC_WITHIN, "sync"))?;
    let how = Asking { retry_for: Duration::from_secs(10), poll: env.poll, most: Duration::from_secs(COMMAND_S + 15) };
    let file = scratch("sync");
    let fetched = fetch(&tb, id, &file, how);
    let _ = command(&tb, id, &format!("rm -f {file}"), 15, how);
    sync_unpack(fetched?, to)
}

/// The packed work unpacked under `to` and nowhere else; none, nothing.
pub(crate) fn sync_unpack(packed: Option<Vec<u8>>, to: &Path) -> Result<Value, Fail> {
    let Some(gz) = packed else {
        return Ok(json!({ "bytes": 0, "files": 0, "skipped": 0 }));
    };
    let sync_failed = |why: String| Fail::new(1, codes::SYNC_FAILED, why);
    std::fs::create_dir_all(to).map_err(|err| sync_failed(format!("could not make {}: {err}", to.display())))?;
    let root = to.canonicalize().map_err(|err| sync_failed(format!("{}: {err}", to.display())))?;
    let unpacked = pill_sandbox_sdk::untar::unpack_gz(&gz, &root).map_err(|err| sync_failed(err.to_string()))?;
    Ok(json!({ "bytes": unpacked.bytes, "files": unpacked.files, "skipped": unpacked.skipped }))
}

/// The packed work, whole, or `None` when there is no work folder.
fn fetch(tb: &Toolbox, id: &str, file: &str, how: Asking) -> Result<Option<Vec<u8>>, Fail> {
    fetch_with(&mut |script, timeout_s| command(tb, id, script, timeout_s, how), file)
}

/// [`fetch`] through any way of running a script in the sandbox (v0's
/// `process/execute`, or v2's processes): packed, read back in pieces and
/// checked by its size.
pub(crate) fn fetch_with(run: &mut dyn FnMut(&str, u64) -> Result<Ran, Fail>, file: &str) -> Result<Option<Vec<u8>>, Fail> {
    let started = Instant::now();
    let sync_failed = |why: String| Fail::new(1, codes::SYNC_FAILED, why);
    let packed = run(&sync_pack_script(file), COMMAND_S)?;
    if packed.code != 0 {
        return Err(sync_failed(format!("packing the sandbox's work exited {}: {}", packed.code, packed.output.chars().take(400).collect::<String>().trim())));
    }
    let said = packed.output.trim();
    if said == "none" {
        return Ok(None);
    }
    let size: u64 = said.parse().map_err(|_| sync_failed("the sandbox did not say how large its packed work is".into()))?;
    if size > SYNC_MOST {
        return Err(sync_failed(format!("the sandbox's packed work is {} MiB, past the {} MiB `sync` brings back", size / (1024 * 1024), SYNC_MOST / (1024 * 1024))));
    }
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut gz: Vec<u8> = Vec::with_capacity(size as usize);
    while (gz.len() as u64) < size {
        if started.elapsed() > SYNC_WITHIN {
            return Err(sync_failed(format!("bringing the sandbox's work back took more than {} s", SYNC_WITHIN.as_secs())));
        }
        let read = run(&sync_read_script(file, gz.len()), 60)?;
        if read.code != 0 {
            return Err(sync_failed("a piece of the sandbox's work could not be read back".into()));
        }
        let text: String = read.output.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let piece = b64.decode(text.as_bytes()).map_err(|err| sync_failed(format!("the sandbox's work did not arrive whole: {err}")))?;
        if piece.is_empty() {
            return Err(sync_failed(format!("the sandbox's work ended at {} of {size} bytes", gz.len())));
        }
        gz.extend_from_slice(&piece);
    }
    if gz.len() as u64 != size {
        return Err(sync_failed(format!("the sandbox's work arrived as {} bytes, not {size}", gz.len())));
    }
    Ok(Some(gz))
}

pub(crate) fn scrubbed(mut fail: Fail, held: &[&str]) -> Fail {
    fail.scrub(held);
    fail.scrubbed()
}

/// `endpoint`: a private sandbox's (`public: false`) port preview URL
/// (`GET /sandbox/{id}/ports/{port}/preview-url`), within one call's time,
/// with its token as `X-Daytona-Preview-Token` in `headers` (v1.2), and
/// `X-Daytona-Skip-Preview-Warning`, on stdout alone; every failure is
/// scrubbed of it. A URL with no token is not private: `not_private`, and
/// no URL is printed.
pub fn endpoint(api: &Api, env: &Env, id: &str, port: u16) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, "endpoint");
    // A preview always comes with a token, public or not: the sandbox says
    // which. Anything but `public: false` is not private.
    let sandbox = get(api, id, deadline.request()?).map_err(|err| scrubbed(fail(err), &[]))?;
    if sandbox.get("public").and_then(Value::as_bool) != Some(false) {
        return Err(Fail::new(1, codes::NOT_PRIVATE, format!("Daytona's sandbox {id} is public: anyone with its preview URL reaches port {port}; make it private before using it")));
    }
    let got = api.call(Method::GET, &format!("/sandbox/{}/ports/{port}/preview-url", segment(id)), None, &[], deadline.request()?).map_err(|err| scrubbed(fail(err), &[]))?;
    let token = got.get("token").and_then(Value::as_str).filter(|t| t.len() >= 8 && t.bytes().all(|b| b.is_ascii_graphic())).map(str::to_owned);
    let held: Vec<&str> = token.iter().map(String::as_str).collect();
    let raw = got.get("url").and_then(Value::as_str).unwrap_or("");
    let url = raw.split(['?', '#']).next().unwrap_or("");
    if !url.starts_with("https://") || url.len() <= "https://".len() || url.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return Err(scrubbed(Fail::bad_answer(format!("Daytona gave no https:// preview URL for port {port} of {id}")), &held));
    }
    let Some(token) = token.as_deref() else {
        return Err(Fail::new(1, codes::NOT_PRIVATE, format!("Daytona gave port {port} of {id} no preview token: the sandbox is public; make it private before using it")));
    };
    let headers: BTreeMap<String, String> = [("X-Daytona-Preview-Token".to_owned(), token.to_owned()), ("X-Daytona-Skip-Preview-Warning".to_owned(), "true".to_owned())].into();
    let answer = EndpointAnswer { url: url.to_owned(), port: Some(port), public: false, headers, expires_at: None, lifetime: None };
    serde_json::to_value(answer).map_err(|err| scrubbed(Fail::new(1, codes::INTERNAL, err.to_string()), &held))
}

/// stdin, when it is not a terminal: at most [`STDIN_MOST`] bytes.
pub fn read_stdin() -> Result<Option<Vec<u8>>, Fail> {
    pill_sandbox_sdk::args::read_stdin(STDIN_MOST)
}

/// Runs the plugin as a program would be run: the exit code to leave with.
pub fn main_with(args: &[String], env: &Env) -> i32 {
    let held = env.secrets();
    let secrets: Vec<&str> = held.iter().map(String::as_str).collect();
    let result = run(args, env, &mut read_stdin);
    pill_sandbox_sdk::finish(result, &secrets, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> Credential {
        credential("dtn_key_0123456789").unwrap()
    }

    #[test]
    fn a_credential_is_a_key_or_json_and_never_shown() {
        assert_eq!(plain(), Credential { key: "dtn_key_0123456789".into(), url: None, target: None, snapshot: None });
        let c = credential(r#"{"api_key": "dtn_k", "url": "https://daytona.example/api", "target": "eu", "snapshot": "pill-base"}"#).unwrap();
        assert_eq!((c.key.as_str(), c.url.as_deref(), c.target.as_deref(), c.snapshot.as_deref()), ("dtn_k", Some("https://daytona.example/api"), Some("eu"), Some("pill-base")));
        assert!(!format!("{c:?}").contains("dtn_k"));
        for bad in [r#"{"url": "https://x"}"#, "{not json", r#"{"api_key": "k", "target": "eu west"}"#] {
            let why = credential(bad).unwrap_err();
            assert!(!why.contains("https://x"), "{why}");
        }
    }

    /// v0 or v2: `api_version` first, then the address, then the key (a
    /// v2 project key is `dtn_` and short, a v0 one 68 characters).
    #[test]
    fn which_daytona_a_credential_is_for() {
        let v0_key = format!("dtn_{}", "a".repeat(64));
        let v2_key = format!("dtn_{}", "b".repeat(32));
        assert_eq!(api_mode(None, None, &v2_key), ApiMode::V2);
        assert_eq!(api_mode(None, None, &v0_key), ApiMode::V0);
        assert_eq!(api_mode(None, None, "sk_other"), ApiMode::V0);
        for v2 in ["https://api.daytona.com", "https://api.daytona.com/", "https://api.eu-central.daytona.com", "https://API.us-east.daytona.com:443/x"] {
            assert_eq!(api_mode(None, Some(v2), &v0_key), ApiMode::V2, "{v2}");
        }
        for v0 in ["https://app.daytona.io/api", "http://127.0.0.1:9/api", "https://daytona.example/api", "https://api.daytona.com.evil.example", "https://xapi.daytona.com"] {
            assert_eq!(api_mode(None, Some(v0), &v2_key), ApiMode::V0, "{v0}");
        }
        assert_eq!(api_mode(Some(ApiMode::V2), Some("http://127.0.0.1:9"), &v0_key), ApiMode::V2, "said wins");
        assert_eq!(api_mode(Some(ApiMode::V0), None, &v2_key), ApiMode::V0);
        assert_eq!(v2_host_region("https://api.eu-central.daytona.com"), Some(Some("eu-central".into())));
        assert_eq!(v2_host_region("https://api.daytona.com"), Some(None));
        for userinfo in ["https://api.daytona.com:x@evil.example", "https://api.daytona.com@evil.example/api", "https://u:p@api.daytona.com", "https://api.daytona.com\\@evil.example"] {
            assert_eq!(v2_host_region(userinfo), None, "{userinfo}");
            assert_eq!(api_mode(None, Some(userinfo), "dtn_short"), ApiMode::V0, "{userinfo}");
        }
        // Only `api_version` (or `apiVersion`) says it: an unrelated `version` is no answer, and no refusal.
        assert_eq!(asked_version(r#"{"api_key": "k", "version": "2024-01"}"#), Ok(None));
        assert_eq!(asked_version(r#"{"api_key": "k", "apiVersion": "v0"}"#), Ok(Some(ApiMode::V0)));
        assert_eq!(asked_version(r#"{"api_key": "k", "api_version": "V2"}"#), Ok(Some(ApiMode::V2)));
        assert_eq!(asked_version("dtn_plain"), Ok(None));
        assert!(asked_version(r#"{"api_key": "k", "api_version": "v3"}"#).is_err());
        assert_eq!((ApiMode::V0.default_url(), ApiMode::V2.default_url()), (DEFAULT_URL, V2_URL));
    }

    #[test]
    fn a_size_is_built_and_never_sent_beside_a_snapshot() {
        // Sized (an `--image` naming a size): cpu, memory and disk, built from Daytona's base image.
        let body = create_body("large", "thr_1", &CreateOpts { project: Some("prj_1"), ttl_s: Some(3601), ..Default::default() }, &plain(), "tag1");
        assert_eq!(
            body,
            json!({ "labels": { "pill": "1", "pill_thread": "thr_1", "pill_project": "prj_1", "pill_create": "tag1" }, "public": false, "cpu": 4, "memory": 8, "disk": 10, "buildInfo": { "dockerfileContent": "FROM daytonaio/sandbox:0.11.0\n" }, "autoStopInterval": 61 })
        );
        let small = create_body("pill-rust", "t", &CreateOpts { size: Some("small"), ..Default::default() }, &plain(), "x");
        assert_eq!((small["cpu"].clone(), small["memory"].clone(), small["disk"].clone()), (json!(1), json!(2), json!(3)));
        // `--size default` is asked for: its 2 vCPU / 4 GiB, built.
        let named = create_body("pill-rust", "t", &CreateOpts { size: Some("default"), ..Default::default() }, &plain(), "x");
        assert_eq!((named["cpu"].clone(), named["memory"].clone(), named["disk"].clone()), (json!(2), json!(4), json!(8)));
        assert!(named["buildInfo"]["dockerfileContent"].as_str().is_some_and(|d| d.starts_with("FROM ")));
        let snap = Credential { snapshot: Some("pill-base".into()), target: Some("us".into()), ..plain() };
        let body = create_body("large", "thr_1", &CreateOpts { size: Some("xlarge"), vcpu: None, ..Default::default() }, &snap, "tag1");
        assert_eq!((body["snapshot"].clone(), body["target"].clone()), (json!("pill-base"), json!("us")));
        for key in ["cpu", "memory", "disk", "buildInfo"] {
            assert!(body.get(key).is_none(), "{key} beside a snapshot: {body}");
        }
        // No size asked (`--image default` or any other base): Daytona's
        // default snapshot, which refuses a size beside it (live: 400
        // "Cannot specify Sandbox resources when using a snapshot").
        for image in ["default", "pill-rust", "ubuntu:24.04"] {
            let base = create_body(image, "t", &CreateOpts { ttl_s: Some(600), ..Default::default() }, &plain(), "x");
            for key in ["cpu", "memory", "disk", "buildInfo", "snapshot", "image"] {
                assert!(base.get(key).is_none(), "{key} on a base-tier create: {base}");
            }
        }
        assert_eq!(CreateOpts::default().sized("default"), None);
        assert_eq!(CreateOpts { vcpu: Some(8), ..Default::default() }.sized("x"), Some(((8, 16), Some("xlarge"))));
        assert_eq!(CreateOpts { ram_gb: Some(2), ..Default::default() }.sized("x"), Some(((1, 2), Some("small"))));
        assert_eq!(CreateOpts { vcpu: Some(3), ram_gb: Some(5), ..Default::default() }.sized("x"), Some(((3, 5), None)));
        assert_eq!((disk_gb(1, 1), disk_gb(2, 4), disk_gb(3, 5), disk_gb(4, 8)), (3, 8, 10, 10));
    }

    /// `--ttl` becomes `autoStopInterval` minutes, rounded up and held to
    /// 10 minutes to a day; with none (a thread's sandbox), a day, never
    /// Daytona's 15-minute idle stop.
    #[test]
    fn a_ttl_is_idle_minutes_and_none_is_a_day() {
        let stop_after = |ttl_s: Option<u64>| create_body("default", "t", &CreateOpts { ttl_s, ..Default::default() }, &plain(), "x")["autoStopInterval"].clone();
        assert_eq!(stop_after(None), json!(1440));
        assert_eq!(stop_after(Some(600)), json!(10));
        assert_eq!(stop_after(Some(601)), json!(11));
        assert_eq!(stop_after(Some(60)), json!(10), "held to the least");
        assert_eq!(stop_after(Some(864_000)), json!(1440), "held to the most");
        let snap = Credential { snapshot: Some("pill-base".into()), ..plain() };
        let from_snapshot = create_body("large", "t", &CreateOpts::default(), &snap, "x");
        assert_eq!(from_snapshot["autoStopInterval"], json!(1440), "from a snapshot too");
    }

    #[test]
    fn states_are_the_spec_s() {
        let s = |state: &str| json!({ "state": state });
        assert_eq!(spec_state(&s("started")), "running");
        for st in ["creating", "restoring", "starting", "pending_build", "pulling_snapshot", "resuming", "resizing"] {
            assert_eq!(spec_state(&s(st)), "starting", "{st}");
        }
        for st in ["stopped", "stopping", "paused", "archived", "error", "build_failed", "unknown", ""] {
            assert_eq!(spec_state(&s(st)), "stopped", "{st}");
            assert!(!is_gone(&s(st)), "{st}");
        }
        // Deleted or being deleted: gone (`status` says not_found).
        for gone in [s("destroyed"), s("destroying"), json!({ "state": "started", "desiredState": "destroyed" })] {
            assert!(is_gone(&gone), "{gone}");
        }
    }

    #[test]
    fn the_toolbox_proxy_is_one_the_key_may_go_to() {
        assert_eq!(toolbox_base("https://app.daytona.io/api", None).unwrap(), DEFAULT_TOOLBOX);
        assert_eq!(toolbox_base("https://app.daytona.io/api", Some("https://proxy.eu.daytona.io/toolbox/")).unwrap(), "https://proxy.eu.daytona.io/toolbox");
        assert_eq!(toolbox_base("http://127.0.0.1:9/api", Some("http://127.0.0.1:9/toolbox")).unwrap(), "http://127.0.0.1:9/toolbox");
        for bad in ["http://evil.example/toolbox", "http://127.0.0.1:9/toolbox", "ftp://x"] {
            assert_eq!(toolbox_base("https://app.daytona.io/api", Some(bad)).unwrap_err().code, "bad_answer", "{bad}");
        }
    }

    #[test]
    fn scripts_quote_every_argument() {
        let cmd: Vec<String> = ["sh", "-c", "echo 'x'; exit 3"].iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(exec_script(&cmd, None), r#"mkdir -p "${HOME:-/tmp}/work" && cd "${HOME:-/tmp}/work" && sh -c 'echo '\''x'\''; exit 3'"#);
        // Staged stdin is opened, then its file removed, before the command runs.
        assert!(exec_script(&cmd, Some("/tmp/pill-exec-1")).starts_with("exec < /tmp/pill-exec-1/in && rm -f /tmp/pill-exec-1/in && mkdir -p "));
        let m = "pill-out-0123456789abcdef";
        let framed = frame_script("echo hi", "/tmp/pill-exec-1", m, false);
        assert_eq!(
            framed,
            format!("d=/tmp/pill-exec-1; mkdir -m 700 \"$d\" || exit 125; ( echo hi ) >\"$d/o\" 2>\"$d/e\"; c=$?; printf '\\n%s\\n' {m}-o; base64 < \"$d/o\" 2>/dev/null; printf '%s\\n' {m}-e; base64 < \"$d/e\" 2>/dev/null; printf '%s\\n' {m}-z; rm -rf \"$d\"; exit $c")
        );
        assert!(frame_script("echo hi", "/tmp/pill-exec-1", m, true).starts_with("d=/tmp/pill-exec-1; ( echo hi ) >"));
        assert!(leftover_script("/tmp/pill-exec-1", m).starts_with("d=/tmp/pill-exec-1; [ -d \"$d\" ] || exit 0; printf "));
        let line = shell_line(&["sh".to_owned(), "-c".to_owned(), exec_script(&cmd, None)]);
        assert!(line.starts_with("sh -c 'mkdir -p \"${HOME:-/tmp}/work\""), "{line}");
    }

    #[test]
    fn output_comes_back_byte_for_byte_and_apart() {
        let m = "pill-out-0123456789abcdef";
        let b64 = |t: &[u8]| {
            // As GNU base64 prints it: lines of 76.
            let all = base64::engine::general_purpose::STANDARD.encode(t);
            all.as_bytes().chunks(76).map(|c| format!("{}\n", std::str::from_utf8(c).unwrap())).collect::<String>()
        };
        let frame = |out: &[u8], err: &[u8]| format!("\n{m}-o\n{}{m}-e\n{}{m}-z\n", b64(out), b64(err));
        let every: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
        assert_eq!(frame_output(&frame(&every, b"\xff\xfeerr\n"), m), Some((every.clone(), b"\xff\xfeerr\n".to_vec())));
        assert_eq!(frame_output(&frame(b"", b""), m), Some((Vec::new(), Vec::new())));
        // Anything printed before the frame (the shell's own complaints) is passed over.
        assert_eq!(frame_output(&format!("noise {m}-o {m}-z{}", frame(b"out", b"")), m), Some((b"out".to_vec(), Vec::new())));
        // Cut short: not whole.
        let whole = frame(&every, b"e");
        assert_eq!(frame_output(&whole[..whole.find(&format!("{m}-z")).unwrap()], m), None);
        assert_eq!(frame_output("killed before the end", m), None);
        assert_eq!(frame_output(&format!("\n{m}-o\n!!notbase64\n{m}-e\n{m}-z\n"), m), None);
    }

    #[test]
    fn errors_are_spec_codes() {
        let err = |status: u16, code: &str| ApiError::Status { provider: &DAYTONA, status, code: code.into(), message: String::new(), body: Value::Null };
        assert_eq!(fail(err(409, "Conflict")).code, "http_409");
        assert_eq!(fail(err(404, "Not Found")).code, "not_found");
        assert_eq!(fail(err(402, "Payment Required")).code, "payment_required");
        assert_eq!(fail(err(400, "bad_snapshot")).code, "bad_snapshot");
    }

    #[test]
    fn list_items_and_describe() {
        let item = list_item(&json!({ "id": "sb1", "name": "sb1", "createdAt": "1970-01-01T00:00:10Z", "labels": { "pill_thread": "thr_1" }, "cpu": 2, "memory": 4 }), 20).unwrap();
        assert_eq!(item, json!({ "id": "sb1", "up_s": 10, "thread": "thr_1", "vcpu": 2, "mem_gb": 4 }));
        let d: Describe = serde_json::from_value(describe()).unwrap();
        let r = d.resources.unwrap();
        assert_eq!((r.default_vcpu, r.default_ram_gb, r.max_vcpu, r.max_ram_gb, r.gpus.len()), (Some(1), Some(pill_sandbox_sdk::RamGb::gib(1)), Some(8), Some(16), 0));
        assert_eq!(labels_query(&[("pill", "1")]), "%7B%22pill%22%3A%221%22%7D");
    }
}
