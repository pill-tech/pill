//! E2B (`e2b.dev`) as a pill sandbox provider.
//!
//! `pill-sandbox-e2b` speaks the Pill Sandbox Plugin API, v1 with the v1.1
//! thread-sandbox additions (`endpoint`, `resume`) and v1.2's resource
//! catalog and header-authenticated endpoints
//! (`docs/pill-sandbox-plugin-spec.md`): one command per call, one JSON
//! object on stdout, `{"error": {"code", "message"}}` with a non-zero exit
//! for anything that did not work.
//!
//! Two hosts, two secrets, never mixed:
//! - the control plane (`https://api.<domain>`, `E2B_API_URL`) takes the
//!   account's key as `X-API-Key`, and nothing else;
//! - a sandbox's envd (`https://sandbox.<domain>`, `E2B_SANDBOX_URL`) takes
//!   that sandbox's `envdAccessToken` as `X-Access-Token`, routed by
//!   `E2b-Sandbox-Id` and `E2b-Sandbox-Port: 49983`, and never the key.
//!
//! The key comes from `E2B_API_KEY` (or `PILL_SANDBOX_CREDENTIAL`), plain or
//! as `{"api_key": "...", "domain": "...", "template": "..."}`. It and every
//! sandbox token are hidden from every answer ([`held`]); a private
//! endpoint's `trafficAccessToken` is shown in its answer's `headers` alone.

pub mod envd;
pub mod held;
pub mod net;
pub mod rpc;

use base64::Engine;
use envd::{Ran, Target};
use hyper::body::Bytes;
use net::Net;
use pill_sandbox_sdk::args::{after_dashes, count_up_to, flag, no_more, one_of, option, options, ttl_s};
use pill_sandbox_sdk::deadline::{CREATE_WAIT, REQUEST, RESUME_WAIT};
use pill_sandbox_sdk::http::{answer_hiding, query, segment, Api, ApiError, Method};
use pill_sandbox_sdk::protocol::{Capabilities, Describe, DescribeResources, EndpointAnswer, Fields, RamGb, SizeTier, API};
use pill_sandbox_sdk::util::{idempotency_key, now_s, positive};
use pill_sandbox_sdk::{codes, epoch_s, failed_create, port, shell_line, untar, Auth, Deadline, Done, Fail, Provider};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::Duration;

/// The name the key is declared under.
pub const KEY_VAR: &str = "E2B_API_KEY";
/// The name pill always gives the key.
pub const CREDENTIAL_VAR: &str = pill_sandbox_sdk::CREDENTIAL_VAR;
/// Where the account and its key are made.
pub const SETUP_URL: &str = "https://e2b.dev/dashboard";
/// E2B's own domain, unless the credential or `E2B_DOMAIN` names another
/// (a region, or a self-hosted or BYOC deployment).
pub const DEFAULT_DOMAIN: &str = "e2b.app";
/// The template a sandbox starts from, unless the credential names one.
pub const DEFAULT_TEMPLATE: &str = "base";
/// The folder a sandbox's work is in, and is synced back from.
pub const WORK_DIR: &str = "/home/user/work";
const USER_AGENT: &str = concat!("pill-sandbox-e2b/", env!("CARGO_PKG_VERSION"));

/// A thread's sandbox (made with no `--ttl`) runs for E2B Pro's most, 24 h,
/// or its Hobby plan's, 1 h, when that is all the plan allows; and pauses
/// then (`autoPause`), never killed, so its work stays. Each `endpoint`
/// and `resume` extends it as far again, whatever keep-alive time pill
/// asks: it is marked a thread's ([`THREAD_LIFETIME`]) when made. A job's
/// sandbox lives its own `--ttl` (kept as [`JOB_TTL_KEY`]), between the
/// least and the most here, and is killed then; one woken or reused for a
/// job is extended by the keep-alive time pill asks (`PILL_SANDBOX_TTL_S`,
/// [`keep_alive_s`]). Neither `endpoint` nor a `resume` that asks no time
/// (a member's wake in Settings) gives it more than its own time.
const THREAD_TTL_S: u64 = 86_400;
const TTL_LEAST_S: u64 = 60;
const TTL_MOST_S: u64 = 86_400;
const HOBBY_MOST_S: u64 = 3600;
/// The margin the hub adds to a job's own time limit in its `--ttl`
/// (`TTL_MARGIN_S`): a default one-hour job asks `--ttl 4500`.
const HUB_TTL_MARGIN_S: u64 = 900;
/// The most of stdin `exec` passes on.
const STDIN_MOST: usize = 5 * 1024 * 1024;
/// How long a command in a sandbox may run (pill gives `exec` 120 s).
const COMMAND_MS: u64 = 115_000;
/// All `stop`, `kill`, `destroy` and `count` may take (pill gives 30 s).
const OVERALL_MS: u64 = 25_000;
const CREATE_WAIT_MS: u64 = CREATE_WAIT.as_millis() as u64;
const RESUME_WAIT_MS: u64 = RESUME_WAIT.as_millis() as u64;
/// The exit code of a command stopped for running too long (as `timeout`).
pub const TIMED_OUT_EXIT: i32 = 124;
/// E2B's machine sizes as pill names them, least RAM first: CPUs and RAM.
/// `default` asks nothing: the template's own size, here the stock `base`'s.
/// The rest are asked for, which an account must be allowed (E2B's
/// "resizable templates").
pub const SIZES: &[(&str, u32, RamGb); 5] = &[("default", 2, RamGb::mib(512)), ("small", 1, RamGb::gib(1)), ("medium", 2, RamGb::gib(4)), ("large", 4, RamGb::gib(8)), ("xlarge", 8, RamGb::gib(8))];
const SIZE_NAMES: [&str; 5] = [SIZES[0].0, SIZES[1].0, SIZES[2].0, SIZES[3].0, SIZES[4].0];
pub const DEFAULT_SIZE: &str = "default";
/// The most `--vcpu` and `--ram-gb` take (E2B Pro's; the template may allow less).
pub const MOST_VCPU: u32 = 32;
pub const MOST_RAM_GB: u32 = 32;
/// The metadata every sandbox this plugin makes carries.
pub const PILL_LABEL: (&str, &str) = ("pill", "1");
/// The metadata a thread's sandbox (made with no `--ttl`) carries: its
/// time to live is a thread's ([`THREAD_TTL_S`]), never a job's.
pub const THREAD_LIFETIME: (&str, &str) = ("pill_lifetime", "thread");
/// The metadata a job's sandbox keeps its `--ttl` in (seconds, as text).
pub const JOB_TTL_KEY: &str = "pill_ttl_s";

/// E2B's control plane as its errors name it. 402 is `payment_required`
/// and 429 `rate_limited` (Protocol v1.2).
pub static E2B: Provider = Provider { name: "E2B", passed_on: &[], v12_codes: true };

/// The account's key, and where it is used.
#[derive(Clone, PartialEq, Eq)]
pub struct Creds {
    pub api_key: String,
    pub domain: Option<String>,
    pub template: Option<String>,
}

impl std::fmt::Debug for Creds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Creds").field("api_key", &"[redacted]").field("domain", &self.domain).field("template", &self.template).finish()
    }
}

fn bad_credential(why: &str) -> Fail {
    Fail::new(1, codes::NO_CREDENTIAL, format!("the E2B credential {why}: give the key itself, or {{\"api_key\": \"...\", \"domain\": \"...\"}}"))
}

/// The credential pill gives: the key, or JSON holding it. Nothing of it is
/// ever said back in an error.
pub fn read_credential(raw: &str) -> Result<Creds, Fail> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(bad_credential("is empty"));
    }
    if !raw.starts_with('{') {
        return Ok(Creds { api_key: raw.to_owned(), domain: None, template: None });
    }
    let v: Value = serde_json::from_str(raw).map_err(|_| bad_credential("is not JSON"))?;
    let api_key = v.get("api_key").and_then(Value::as_str).map(str::trim).filter(|k| !k.is_empty()).ok_or_else(|| bad_credential("has no `api_key`"))?;
    let text = |key: &str| -> Result<Option<&str>, Fail> {
        match v.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.trim())),
            Some(_) => Err(bad_credential(&format!("has a `{key}` that is not text"))),
        }
    };
    let domain = text("domain")?.map(domain_name).transpose().map_err(|_| bad_credential("has a `domain` that is not a host name"))?;
    let template = text("template")?.map(template_name).transpose().map_err(|_| bad_credential("has a `template` that is not a template's name"))?;
    Ok(Creds { api_key: api_key.to_owned(), domain, template })
}

/// A domain E2B runs under (`e2b.app`, a BYOC deployment's): a host name,
/// never a URL.
pub fn domain_name(raw: &str) -> Result<String, Fail> {
    let d = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    let ok = (1..=253).contains(&d.len())
        && d.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && !d.starts_with(['.', '-'])
        && !d.ends_with('-')
        && !d.contains("..")
        && d.contains('.');
    if ok {
        Ok(d)
    } else {
        Err(Fail::invalid_input("an E2B domain is a host name such as `e2b.app`, not a URL"))
    }
}

/// A template's name or id, as E2B takes one.
pub fn template_name(raw: &str) -> Result<String, Fail> {
    let ok = (1..=128).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./:".contains(&b));
    if ok {
        Ok(raw.to_owned())
    } else {
        Err(Fail::invalid_input("an E2B template is 1 to 128 letters, digits or `-_./:`"))
    }
}

/// Where the plugin runs: its environment, read once.
pub struct Env {
    pub credential: Option<String>,
    /// `E2B_DOMAIN`, `E2B_API_URL`, `E2B_SANDBOX_URL`: where E2B is.
    pub domain: Option<String>,
    pub api_url: Option<String>,
    pub sandbox_url: Option<String>,
    pub poll: Duration,
    pub create_wait: Duration,
    pub resume_wait: Duration,
    /// All `stop`, `kill`, `destroy` and `count` may take.
    pub overall: Duration,
    /// How long one command in the sandbox may run.
    pub command: Duration,
    /// `PILL_SANDBOX_TTL_S`: the keep-alive time `resume` extends a
    /// sandbox by, when pill asks one ([`keep_alive_s`]).
    pub keep_alive_s: Option<u64>,
}

impl Env {
    pub fn from_process() -> Env {
        use pill_sandbox_sdk::util::{millis, var};
        let call_s = pill_sandbox_sdk::call_timeout(var(pill_sandbox_sdk::TIMEOUT_VAR).as_deref());
        let wait = |name: &str, given: u64, not_given: u64| {
            let asked: Option<u64> = var(name).and_then(|v| v.parse().ok());
            pill_sandbox_sdk::within_call(Duration::from_millis(asked.unwrap_or(if call_s.is_some() { given } else { not_given })), call_s)
        };
        Env {
            credential: pill_sandbox_sdk::util::first_var(&[KEY_VAR, CREDENTIAL_VAR]),
            domain: var("E2B_DOMAIN"),
            api_url: var("E2B_API_URL"),
            sandbox_url: var("E2B_SANDBOX_URL"),
            poll: millis("PILL_SANDBOX_E2B_POLL_MS", 1_000),
            create_wait: wait("PILL_SANDBOX_E2B_CREATE_WAIT_MS", CREATE_WAIT_MS, CREATE_WAIT_MS),
            resume_wait: wait("PILL_SANDBOX_E2B_RESUME_WAIT_MS", RESUME_WAIT_MS, OVERALL_MS),
            overall: millis("PILL_SANDBOX_E2B_DEADLINE_MS", OVERALL_MS),
            command: millis("PILL_SANDBOX_E2B_COMMAND_MS", COMMAND_MS),
            keep_alive_s: keep_alive_s(var(pill_sandbox_sdk::TTL_VAR).as_deref()),
        }
    }
}

/// `resume`'s keep-alive time (`PILL_SANDBOX_TTL_S`): a positive number of
/// seconds, held between [`TTL_LEAST_S`] and [`TTL_MOST_S`]. Anything else
/// is no time asked, never a failure.
pub fn keep_alive_s(raw: Option<&str>) -> Option<u64> {
    raw.and_then(|t| t.trim().parse::<u64>().ok()).filter(|t| *t > 0).map(|t| t.clamp(TTL_LEAST_S, TTL_MOST_S))
}

/// A command's connection to E2B: the control plane's client with the key,
/// and the client envd is reached by (with each sandbox's token alone).
pub struct E2b<'a> {
    pub env: &'a Env,
    pub api: Api,
    pub net: Net,
    pub key: String,
    pub api_base: String,
    pub domain: String,
    pub template: String,
}

/// The credential read and both clients made, before anything is asked.
pub fn connect(env: &Env) -> Result<E2b<'_>, Fail> {
    let raw = env.credential.as_deref().ok_or_else(|| Fail::new(1, codes::NO_CREDENTIAL, format!("no E2B key: set {KEY_VAR} (or {CREDENTIAL_VAR})")))?;
    held::hold(raw);
    let creds = read_credential(raw)?;
    held::hold(&creds.api_key);
    let domain = match (creds.domain.clone(), env.domain.as_deref()) {
        (Some(d), _) => d,
        (None, Some(d)) => domain_name(d).map_err(|fail| Fail::new(1, &fail.code, format!("E2B_DOMAIN: {}", fail.message)))?,
        (None, None) => DEFAULT_DOMAIN.to_owned(),
    };
    let api_base = env.api_url.clone().unwrap_or_else(|| format!("https://api.{domain}"));
    let api = Api::new(&E2B, &api_base, Auth::Header("X-API-Key".into(), creds.api_key.clone()), USER_AGENT).map_err(|why| Fail::new(1, codes::INTERNAL, why))?;
    let net = Net::new().map_err(|why| Fail::new(1, codes::INTERNAL, why))?;
    let template = creds.template.clone().unwrap_or_else(|| DEFAULT_TEMPLATE.to_owned());
    Ok(E2b { env, api, net, key: creds.api_key, api_base: api_base.trim_end_matches('/').to_owned(), domain, template })
}

/// E2B's own domains, whose envd answers at `https://sandbox.<domain>`
/// (upstream js-sdk `connectionConfig.ts`, `supportedDomains`: "only
/// guaranteed for E2B prod").
pub const SANDBOX_HOST_DOMAINS: &[&str] = &["e2b.app", "e2b.dev", "e2b.pro", "e2b-staging.dev", "e2b-tango.dev", "e2b-juliett.dev", "foxtrot-2.e2b.dev"];

/// envd's address for sandbox `id` under `domain`, as upstream's
/// `getSandboxUrl` makes it: `E2B_SANDBOX_URL` when set; on one of E2B's
/// own domains `https://sandbox.<domain>`; anywhere else (a region, BYOC,
/// self-hosted) the sandbox's own host, `https://49983-<id>.<domain>`.
/// The routing headers go either way.
pub fn envd_base(sandbox_url: Option<&str>, domain: &str, id: &str) -> Result<String, Fail> {
    let base = match sandbox_url {
        Some(url) => url.to_owned(),
        None if SANDBOX_HOST_DOMAINS.contains(&domain) => format!("https://sandbox.{domain}"),
        None => {
            let host_id = id.to_ascii_lowercase();
            if host_id.is_empty() || !host_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return Err(Fail::bad_answer("E2B's sandbox id cannot be a host name"));
            }
            format!("https://{}-{host_id}.{domain}", envd::ENVD_PORT)
        }
    };
    pill_sandbox_sdk::http::check_base(&base).map_err(|why| Fail::new(1, codes::INTERNAL, why))?;
    Ok(base)
}

impl E2b<'_> {
    fn target(&self, sandbox: &Sandbox) -> Result<Target, Fail> {
        let base = envd_base(self.env.sandbox_url.as_deref(), sandbox.domain.as_deref().unwrap_or(&self.domain), &sandbox.id)?;
        Ok(Target { base, sandbox: sandbox.id.clone(), token: sandbox.envd_token.clone(), user_agent: USER_AGENT })
    }
}

/// A sandbox as the control plane tells it. Its `Debug` never shows its
/// envd token.
#[derive(Clone, Default)]
pub struct Sandbox {
    pub id: String,
    pub state: String,
    pub envd_token: Option<String>,
    pub domain: Option<String>,
}

impl std::fmt::Debug for Sandbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sandbox").field("id", &self.id).field("state", &self.state).field("envd_token", &self.envd_token.as_ref().map(|_| "[redacted]")).field("domain", &self.domain).finish()
    }
}

impl Sandbox {
    /// From a `Sandbox` or `SandboxDetail`, its tokens held as secrets.
    fn from_answer(id: &str, v: &Value) -> Result<Sandbox, Fail> {
        let text = |key: &str| v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
        let envd_token = text("envdAccessToken");
        if let Some(token) = &envd_token {
            held::hold(token);
        }
        let domain = text("domain").map(|d| domain_name(&d)).transpose().map_err(|_| Fail::bad_answer("E2B gave a sandbox domain that is not a host name"))?;
        Ok(Sandbox { id: text("sandboxID").unwrap_or_else(|| id.to_owned()), state: text("state").unwrap_or_default(), envd_token, domain })
    }
}

/// The spec's state for one of E2B's.
pub fn spec_state(state: &str) -> &'static str {
    match state {
        "running" => "running",
        "resuming" | "starting" | "creating" => "starting",
        _ => "stopped",
    }
}

/// `create --size`'s value: one of [`SIZES`].
pub fn size(raw: &str) -> Result<&'static str, Fail> {
    one_of("--size", raw, &SIZE_NAMES)
}

/// The CPUs and RAM a size has.
pub fn resources(size: &str) -> Option<(u32, RamGb)> {
    SIZES.iter().find(|(name, _, _)| *name == size).map(|(_, cpu, ram)| (*cpu, *ram))
}

/// E2B's sizes as `describe.resources` says them (v1.2). CPU-only: no `gpus`.
pub fn describe_resources() -> DescribeResources {
    let (default_vcpu, default_ram_gb) = resources(DEFAULT_SIZE).unwrap_or((2, RamGb::mib(512)));
    DescribeResources { sizes: SIZES.iter().map(|(n, c, r)| SizeTier::new(n, *c, *r)).collect(), default_vcpu: Some(default_vcpu), default_ram_gb: Some(default_ram_gb), ..DescribeResources::default() }
}

/// The handshake: no network, no key needed.
pub fn describe() -> Value {
    let d = Describe {
        api: API,
        name: "E2B".into(),
        secrets: vec![KEY_VAR.into()],
        setup_url: Some(SETUP_URL.into()),
        create: ["project", "ttl", "isolated", "size", "vcpu", "ram_gb"].map(String::from).to_vec(),
        fields: Fields { active_count: true, live_sandboxes: true, owning_thread: true, image: false, age: true, resources: true, stop_action: true, warm_bases: false },
        capabilities: Some(Capabilities { endpoint: true, resume: true, closed_inbound: None, bind_all_interfaces: false, endpoint_revoke: false, renew: false, ..Capabilities::default() }),
        resources: Some(describe_resources()),
        tier: None,
    };
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// The size `create` asks: what `--vcpu` and `--ram-gb` say, else `--size`,
/// else a size `--image` names. `default` asks nothing (the template's own).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    /// The size it is said to start at (`image` in the answer).
    pub name: &'static str,
    pub vcpu: Option<u32>,
    pub ram_gb: Option<RamGb>,
}

impl Shape {
    /// Whether it asks E2B for a size at all, rather than the template's own.
    pub fn sized(&self) -> bool {
        self.vcpu.is_some() || self.ram_gb.is_some()
    }
}

pub fn shape(image: &str, size: Option<&'static str>, vcpu: Option<u32>, ram_gb: Option<u32>) -> Shape {
    let named = size.or_else(|| SIZE_NAMES.iter().copied().find(|n| *n == image)).unwrap_or(DEFAULT_SIZE);
    let (cpu, ram) = match resources(named) {
        Some(r) if named != DEFAULT_SIZE => (Some(r.0), Some(r.1)),
        _ => (None, None),
    };
    let custom = vcpu.is_some() || ram_gb.is_some();
    Shape { name: if custom { "custom" } else { named }, vcpu: vcpu.or(cpu), ram_gb: ram_gb.map(RamGb::gib).or(ram) }
}

/// What `create` is given besides its thread.
#[derive(Debug, Clone, Copy)]
pub struct CreateOpts<'a> {
    pub project: Option<&'a str>,
    /// A job's `--ttl`; none for a thread's sandbox.
    pub ttl_s: Option<u64>,
    pub shape: Shape,
}

/// The body `create` sends: a private sandbox (its URLs need its traffic
/// token), with Pill's metadata, the internet open, never the account's
/// environment. A thread's pauses at its time (`autoPause`), keeping its
/// work; a job's is killed at its `--ttl`.
pub fn create_body(template: &str, thread: &str, opts: &CreateOpts) -> Value {
    let mut metadata = Map::new();
    metadata.insert(PILL_LABEL.0.into(), json!(PILL_LABEL.1));
    metadata.insert("pill_thread".into(), json!(thread.chars().filter(|c| !c.is_control()).take(200).collect::<String>()));
    if let Some(project) = opts.project.filter(|p| !p.is_empty()) {
        metadata.insert("pill_project".into(), json!(project.chars().filter(|c| !c.is_control()).take(200).collect::<String>()));
    }
    match opts.ttl_s {
        None => metadata.insert(THREAD_LIFETIME.0.into(), json!(THREAD_LIFETIME.1)),
        Some(ttl) => metadata.insert(JOB_TTL_KEY.into(), json!(ttl.to_string())),
    };
    let mut body = json!({
        "templateID": template,
        "timeout": opts.ttl_s.unwrap_or(THREAD_TTL_S),
        "autoPause": opts.ttl_s.is_none(),
        "secure": true,
        "allow_internet_access": true,
        "network": { "allowPublicTraffic": false, "exposeLocalhostPorts": true },
        "metadata": metadata,
    });
    if let Some(cpu) = opts.shape.vcpu {
        body["cpuCount"] = json!(cpu);
    }
    if let Some(ram) = opts.shape.ram_gb {
        body["memoryMB"] = json!(ram.as_mib());
    }
    body
}

/// An E2B refusal as the spec's error: no room for a sandbox now is
/// `capacity_exhausted`, so the hub sends the job elsewhere.
pub fn e2b_fail(err: ApiError) -> Fail {
    let semantic = err.body().and_then(|b| b.get("error_code")).and_then(Value::as_str).unwrap_or("");
    if NO_ROOM.contains(&semantic) {
        return Fail::new(1, codes::CAPACITY_EXHAUSTED, err.to_string());
    }
    if invalid_id(&err) {
        return Fail::new(1, codes::NOT_FOUND, err.to_string());
    }
    err.into()
}

/// E2B's answer to an id it could never have given (400 "Invalid sandbox
/// ID"): no such sandbox, as a well-formed id it does not have is (404).
fn invalid_id(err: &ApiError) -> bool {
    err.status() == Some(400) && err.to_string().to_ascii_lowercase().contains("invalid sandbox id")
}

/// What E2B's words name when it refuses a size: the account may not resize
/// a template, or not by so much.
const SIZE_WORDS: &[&str] = &["resizable", "cpucount", "cpu_count", "memorymb", "memory_mb", "maxcpucount", "maxmemorymb", "max_cpu", "max_memory", "vcpu", "memory"];

/// Whether E2B's own code (`error_code`) names a size as what it refused.
fn size_code(code: &str) -> bool {
    let code = code.to_ascii_lowercase();
    code.starts_with("sandbox_cpu_") || code.starts_with("sandbox_memory_") || ["resizable", "cpu_count", "memory"].iter().any(|w| code.contains(w))
}

/// A refusal of the CPUs or RAM asked for (400), and of nothing else: a
/// time to live, an id or a template it does not have are other faults.
/// E2B's code decides where it gives one; its words are read only where it
/// gives none, as they may quote a template whose name holds `memory`.
fn resize_refusal(err: &ApiError) -> bool {
    if err.status() != Some(400) {
        return false;
    }
    let code = semantic(err);
    if !code.is_empty() {
        return size_code(code);
    }
    let said = err.to_string().to_ascii_lowercase();
    !hobby_refusal(err) && !invalid_id(err) && !said.contains("not found") && SIZE_WORDS.iter().any(|w| said.contains(w))
}

/// [`e2b_fail`] for `create`: a size refused is `size_refused`, so the hub
/// tries the next provider and looks for no sandbox here. Only where one
/// was asked for (`sized`): never for the template as it comes.
fn e2b_create_fail(err: ApiError, sized: bool) -> Fail {
    if sized && resize_refusal(&err) {
        return Fail::new(1, codes::SIZE_REFUSED, format!("{err} (custom sizes on E2B require resizable templates; use `default`, or configure a custom fixed-size template via `template` in the credential)"));
    }
    e2b_fail(err)
}

/// Runs one command. `stdin` is read by `exec` alone.
pub fn run(args: &[String], env: &Env, stdin: &mut dyn FnMut() -> Result<Option<Vec<u8>>, Fail>) -> Result<Done, Fail> {
    let Some(command) = args.first() else {
        return Err(Fail::usage("name a command: describe, count, list, create, status, exec, sync, stop, kill, destroy, endpoint or resume"));
    };
    let rest = &args[1..];
    match command.as_str() {
        "describe" => Ok(Done::Json(describe())),
        "warm" => Err(Fail::unsupported("E2B's warm bases are not offered by this plugin (`warm_bases` is not declared)")),
        "count" => {
            options(rest, &[])?;
            count(&connect(env)?).map(Done::Json)
        }
        "list" => {
            let given = options(rest, &["--cursor"])?;
            list(&connect(env)?, option(&given, "--cursor")).map(Done::Json)
        }
        "create" => {
            let (valued, _isolated) = flag(rest, "--isolated")?;
            let given = options(&valued, &["--image", "--thread", "--project", "--ttl", "--size", "--vcpu", "--ram-gb"])?;
            let image = option(&given, "--image").ok_or_else(|| Fail::usage("`create` needs `--image`"))?;
            let thread = option(&given, "--thread").ok_or_else(|| Fail::usage("`create` needs `--thread`"))?;
            let ttl = option(&given, "--ttl").map(|t| ttl_s(t, TTL_LEAST_S, TTL_MOST_S)).transpose()?;
            let size = option(&given, "--size").map(size).transpose()?;
            let vcpu = option(&given, "--vcpu").map(|v| count_up_to("--vcpu", v, MOST_VCPU)).transpose()?;
            let ram = option(&given, "--ram-gb").map(|v| count_up_to("--ram-gb", v, MOST_RAM_GB)).transpose()?;
            // `--isolated` needs nothing more: a sandbox gets none of the
            // account's environment, keys or credentials here, ever.
            let opts = CreateOpts { project: option(&given, "--project"), ttl_s: ttl, shape: shape(image, size, vcpu, ram) };
            create(&connect(env)?, thread, &opts).map(Done::Json)
        }
        "status" => {
            let id = only_id(rest, "status")?;
            status(&connect(env)?, id).map(Done::Json)
        }
        "exec" => {
            let (before, id, cmd) = after_dashes(rest, "exec")?;
            options(before, &[])?;
            if cmd.is_empty() {
                return Err(Fail::usage("`exec` takes a command after the sandbox's id"));
            }
            let e2b = connect(env)?;
            exec(&e2b, id, cmd, stdin()?)
        }
        "sync" => {
            let (before, id, more) = after_dashes(rest, "sync")?;
            no_more(more, "sync")?;
            let given = options(before, &["--to"])?;
            let to = option(&given, "--to").ok_or_else(|| Fail::usage("`sync` needs `--to <path>`"))?;
            sync(&connect(env)?, id, Path::new(to)).map(Done::Json)
        }
        "stop" | "kill" => {
            let id = only_id(rest, command)?;
            stop(&connect(env)?, id, command == "kill").map(Done::Json)
        }
        "destroy" => {
            let id = only_id(rest, "destroy")?;
            destroy(&connect(env)?, id).map(|()| Done::Json(json!({ "id": id, "state": "destroyed" })))
        }
        "endpoint" => {
            // Its options may come before `--` or after the id.
            let (before, id, more) = after_dashes(rest, "endpoint")?;
            let opts: Vec<String> = before.iter().chain(more).cloned().collect();
            let (valued, public) = flag(&opts, "--public")?;
            let given = options(&valued, &["--port"])?;
            let port = port(option(&given, "--port").ok_or_else(|| Fail::usage("`endpoint` needs `--port <p>`"))?)?;
            endpoint(&connect(env)?, id, port, public).map(Done::Json)
        }
        "resume" => {
            let id = only_id(rest, "resume")?;
            resume(&connect(env)?, id).map(Done::Json)
        }
        other => Err(Fail::unknown_command(other)),
    }
}

/// The id after `--`, with no options and nothing after it.
fn only_id<'a>(rest: &'a [String], what: &str) -> Result<&'a str, Fail> {
    let (before, id, more) = after_dashes(rest, what)?;
    options(before, &[])?;
    no_more(more, what)?;
    Ok(id)
}

fn sandbox_path(id: &str) -> String {
    format!("/sandboxes/{}", segment(id))
}

fn look(e2b: &E2b, id: &str, within: Duration) -> Result<Value, ApiError> {
    e2b.api.call(Method::GET, &sandbox_path(id), None, &[], within)
}

fn gone(err: &ApiError) -> bool {
    matches!(err.status(), Some(404 | 410)) || invalid_id(err)
}

/// One page of Pill's running sandboxes, and the cursor of the next (E2B
/// gives it in `X-Next-Token`, a header the SDK's JSON client does not
/// read). Asked of the control plane, with the key alone.
fn page(e2b: &E2b, cursor: Option<&str>, within: Duration) -> Result<(Vec<Value>, Option<String>), Fail> {
    let mut path = format!("/v2/sandboxes?metadata={}&state=running&limit=100", query(&format!("{}={}", PILL_LABEL.0, PILL_LABEL.1)));
    if let Some(cursor) = cursor {
        path.push_str("&nextToken=");
        path.push_str(&query(cursor));
    }
    let req = hyper::Request::builder()
        .method("GET")
        .uri(format!("{}{path}", e2b.api_base))
        .header("X-API-Key", e2b.key.as_str())
        .header("Accept", "application/json")
        .header("User-Agent", USER_AGENT)
        .body(http_body_util::Full::new(Bytes::new()))
        .map_err(|err| Fail::new(1, codes::INTERNAL, format!("the list could not be asked: {err}")))?;
    let got = e2b.net.send(&E2B, req, within, pill_sandbox_sdk::http::ANSWER_MOST)?;
    let v = answer_hiding(&E2B, got.status, &got.body, &[e2b.key.as_str()])?;
    let Value::Array(items) = v else {
        return Err(Fail::bad_answer("E2B's list of sandboxes is not a list"));
    };
    let next = got.headers.get("x-next-token").and_then(|v| v.to_str().ok()).map(str::trim).filter(|t| !t.is_empty() && Some(*t) != cursor).map(str::to_owned);
    Ok((items, next))
}

/// One sandbox as `list` shows it: the declared fields alone.
pub fn list_item(sandbox: &Value, now: i64) -> Option<Value> {
    let id = sandbox.get("sandboxID")?.as_str()?;
    let mut item = Map::new();
    item.insert("id".into(), json!(id));
    let meta = sandbox.get("metadata");
    for (key, field) in [("pill_thread", "thread"), ("pill_project", "project")] {
        if let Some(v) = meta.and_then(|m| m.get(key)).and_then(Value::as_str).filter(|v| !v.is_empty()) {
            item.insert(field.into(), json!(v));
        }
    }
    if let Some(started) = sandbox.get("startedAt").and_then(epoch_s) {
        item.insert("up_s".into(), json!((now - started).max(0)));
    }
    if let Some(cpu) = positive(sandbox.get("cpuCount")) {
        item.insert("vcpu".into(), cpu);
    }
    if let Some(mb) = sandbox.get("memoryMB").and_then(Value::as_f64).filter(|m| m.is_finite() && *m > 0.0) {
        item.insert("mem_gb".into(), positive(Some(&json!((mb / 1024.0 * 100.0).round() / 100.0))).unwrap_or(json!(0)));
    }
    Some(Value::Object(item))
}

pub fn count(e2b: &E2b) -> Result<Value, Fail> {
    let deadline = Deadline::within(e2b.env.overall, "count");
    let mut cursor: Option<String> = None;
    let mut n = 0u64;
    for _ in 0..500 {
        let (items, next) = page(e2b, cursor.as_deref(), deadline.request()?)?;
        n += items.iter().filter(|s| s.get("state").and_then(Value::as_str).is_none_or(|st| st == "running")).count() as u64;
        match next {
            Some(next) => cursor = Some(next),
            None => return Ok(json!({ "active": n })),
        }
    }
    Err(Fail::timeout("E2B's list of sandboxes did not end within 500 pages"))
}

pub fn list(e2b: &E2b, cursor: Option<&str>) -> Result<Value, Fail> {
    let (items, next) = page(e2b, cursor, REQUEST)?;
    let now = now_s();
    let sandboxes: Vec<Value> = items.iter().filter_map(|s| list_item(s, now)).collect();
    Ok(json!({ "sandboxes": sandboxes, "next": next }))
}

/// What a failed `create` keeps of its time to kill the sandbox it made,
/// so the cleanup ends before the hub's time does.
const CLEANUP: Duration = Duration::from_secs(10);
/// The work folder is made at `create` only with this much time left: with
/// less it is left to `exec`, which makes it before every command.
const WORK_DIR_LEAST: Duration = Duration::from_secs(5);

/// The time a cleanup may take: [`CLEANUP`], never past the end of the
/// whole call (`end`), half a second at least.
fn cleanup_time(end: std::time::Instant) -> Duration {
    end.saturating_duration_since(std::time::Instant::now()).clamp(Duration::from_millis(500), CLEANUP)
}

/// E2B's own word for a refusal (`error_code`), if it gave one.
fn semantic(err: &ApiError) -> &str {
    err.body().and_then(|b| b.get("error_code")).and_then(Value::as_str).unwrap_or("")
}

/// A refusal of a time to live past the plan's (Hobby: an hour).
fn hobby_refusal(err: &ApiError) -> bool {
    err.status() == Some(400) && err.to_string().to_ascii_lowercase().contains("timeout")
}

fn out_of_time(what: &str) -> ApiError {
    ApiError::Network { provider: &E2B, why: format!("`{what}` had no time left to ask E2B") }
}

/// E2B's words for no room for a sandbox now: passed on at once as
/// `capacity_exhausted`, never asked again, so the hub moves on.
const NO_ROOM: &[&str] = &["sandbox_capacity_unavailable", "sandbox_no_compatible_node", "sandbox_placement_timeout"];

/// `POST /v2/sandboxes` under one `Idempotency-Key` (the key makes no
/// second sandbox): asked again twice at most after a lost answer or a
/// gateway's, and, until the deadline, while E2B says the first ask is
/// still being made (`409 idempotency_in_progress`), whose answer the same
/// key then replays.
fn post_sandbox(e2b: &E2b, body: &Value, deadline: &Deadline) -> Result<Value, ApiError> {
    let key = idempotency_key("pill-");
    let headers = [("Idempotency-Key", key.as_str())];
    let mut retries_left = 2;
    loop {
        let within = deadline.request().map_err(|_| out_of_time("create"))?;
        let room = deadline.left() > e2b.env.poll + Duration::from_millis(500);
        match e2b.api.call(Method::POST, "/v2/sandboxes", Some(body), &headers, within) {
            Err(err) if room && semantic(&err) == "idempotency_in_progress" => std::thread::sleep(e2b.env.poll),
            Err(err) if room && err.is_transient() && retries_left > 0 && !NO_ROOM.contains(&semantic(&err)) => {
                retries_left -= 1;
                std::thread::sleep(e2b.env.poll);
            }
            got => return got,
        }
    }
}

/// `create`, all of it (the POST and its retries, the plan's fallback, the
/// work folder) within one deadline from its start, less [`CLEANUP`]: a
/// sandbox made is killed on any failure after, with that time kept for it.
/// One that could not be killed is `starting`, for pill to destroy.
pub fn create(e2b: &E2b, thread: &str, opts: &CreateOpts) -> Result<Value, Fail> {
    let end = std::time::Instant::now() + e2b.env.create_wait;
    let deadline = Deadline::within(e2b.env.create_wait.saturating_sub(CLEANUP).max(Duration::from_secs(1)), "create").with_request(Duration::from_secs(60));
    let mut body = create_body(&e2b.template, thread, opts);
    let made = match post_sandbox(e2b, &body, &deadline) {
        // A Hobby account keeps a sandbox an hour at most: ask that for a
        // thread's (it pauses then, and each resume extends it), and for a
        // job whose own time fits in the hour (its `--ttl` less the hub's
        // margin). A longer job's is never cut short: the refusal is passed
        // on, so the hub tries the next provider rather than losing it.
        Err(err) if hobby_refusal(&err) && opts.ttl_s.is_none_or(|ttl| ttl.saturating_sub(HUB_TTL_MARGIN_S) <= HOBBY_MOST_S) => {
            body["timeout"] = json!(HOBBY_MOST_S);
            post_sandbox(e2b, &body, &deadline)
        }
        got => got,
    }
    .map_err(|err| e2b_create_fail(err, opts.shape.sized()))?;
    let id = made.get("sandboxID").and_then(Value::as_str).ok_or_else(|| Fail::bad_answer("E2B made a sandbox and gave no id"))?.to_owned();
    match made_ready(e2b, &id, &made, &deadline) {
        Ok(()) => Ok(json!({ "id": id, "state": "running", "image": opts.shape.name })),
        Err(fail) => {
            let killed = destroy_within(e2b, &id, cleanup_time(end));
            // An id pill cannot pass on is no use to it either.
            if pill_sandbox_sdk::sandbox_id(&id).is_err() {
                return Err(fail);
            }
            let held = [held::always(), held::on_failure()].concat();
            failed_create(json!({ "id": id, "state": "starting", "image": opts.shape.name }), fail, killed, &held.iter().map(String::as_str).collect::<Vec<_>>())
        }
    }
}

/// A sandbox just made, made ready: an id pill can pass on, and (time
/// allowing) its work folder, where `exec` runs and `sync` copies back from.
fn made_ready(e2b: &E2b, id: &str, made: &Value, deadline: &Deadline) -> Result<(), Fail> {
    pill_sandbox_sdk::sandbox_id(id).map_err(|_| Fail::bad_answer("E2B gave an id pill cannot pass on"))?;
    let sandbox = Sandbox::from_answer(id, made)?;
    let left = deadline.left();
    if left < WORK_DIR_LEAST {
        return Ok(());
    }
    let made_dir = e2b.target(&sandbox).and_then(|t| envd::run(&e2b.net, &t, &format!("mkdir -p {WORK_DIR}"), None, left.min(Duration::from_secs(30))).map_err(Fail::from));
    let failed = match made_dir {
        Ok(ran) if ran.timed_out() => Some("it took too long".to_owned()),
        Ok(ran) => match ran.end.as_ref().map(rpc::exit_of) {
            Some(0) => None,
            code => Some(format!("it exited {}", code.unwrap_or(1))),
        },
        Err(fail) => Some(fail.message),
    };
    match failed {
        None => Ok(()),
        Some(why) => Err(Fail::new(1, codes::CREATE_FAILED, format!("E2B's sandbox {id} could not make {WORK_DIR}: {why}"))),
    }
}

pub fn status(e2b: &E2b, id: &str) -> Result<Value, Fail> {
    let got = look(e2b, id, REQUEST).map_err(e2b_fail)?;
    let state = got.get("state").and_then(Value::as_str).unwrap_or("");
    // One being killed, or killed, is gone: never `stopped`.
    if GONE.contains(&state) {
        return Err(Fail::new(1, codes::NOT_FOUND, format!("E2B's sandbox {id} is {state}")));
    }
    Ok(json!({ "id": id, "state": spec_state(state) }))
}

/// States of a sandbox E2B is deleting, or has deleted.
pub const GONE: [&str; 4] = ["killing", "killed", "deleting", "deleted"];

/// A running sandbox's envd, from the control plane (which gives its
/// token): a paused one is refused, as its envd answers nothing.
fn running(e2b: &E2b, id: &str) -> Result<(Sandbox, Target), Fail> {
    let sandbox = Sandbox::from_answer(id, &look(e2b, id, REQUEST).map_err(e2b_fail)?)?;
    if sandbox.state == "paused" {
        return Err(Fail::new(1, "sandbox_paused", format!("E2B's sandbox {id} is paused: resume it first")));
    }
    let target = e2b.target(&sandbox)?;
    Ok((sandbox, target))
}

/// The line `exec` runs: the command in the work folder, made first if it
/// is not there, so it never depends on where envd starts it.
pub fn exec_line(cmd: &[String]) -> String {
    format!("mkdir -p {WORK_DIR} && cd {WORK_DIR} && {}", shell_line(cmd))
}

pub fn exec(e2b: &E2b, id: &str, cmd: &[String], stdin: Option<Vec<u8>>) -> Result<Done, Fail> {
    let (_, target) = running(e2b, id)?;
    let ran = envd::run(&e2b.net, &target, &exec_line(cmd), stdin, e2b.env.command)?;
    Ok(passed(ran, e2b.env.command))
}

fn passed(ran: Ran, budget: Duration) -> Done {
    // The sandbox's bytes as they are: binary output is never made UTF-8.
    let stdout = ran.stdout;
    let mut stderr = ran.stderr;
    let exit = match &ran.end {
        Some(end) => rpc::exit_of(end),
        None => {
            stderr.extend_from_slice(format!("\npill-sandbox-e2b: the command ran past {} s and was stopped\n", budget.as_secs()).as_bytes());
            TIMED_OUT_EXIT
        }
    };
    Done::Passed { stdout, stderr, exit }
}

/// The shell line that prints the sandbox's work as a base64 gzipped tar:
/// nothing when there is no work folder, a failing exit if packing fails.
pub fn sync_line() -> String {
    format!("d={WORK_DIR}; if [ ! -d \"$d\" ]; then exit 0; fi; tmp=$(mktemp) || exit 1; trap 'rm -f \"$tmp\"' EXIT; tar -C \"$d\" -czf \"$tmp\" . && base64 < \"$tmp\"")
}

pub fn sync(e2b: &E2b, id: &str, to: &Path) -> Result<Value, Fail> {
    let (_, target) = running(e2b, id)?;
    let ran = envd::run(&e2b.net, &target, &sync_line(), None, e2b.env.command)?;
    let Some(end) = &ran.end else {
        return Err(Fail::new(1, codes::SYNC_FAILED, "packing the sandbox's work took too long"));
    };
    let code = rpc::exit_of(end);
    if code != 0 {
        // Secrets hidden before the cut, so none is left half shown.
        let said: String = held::hidden(&String::from_utf8_lossy(&ran.stderr)).chars().take(400).collect();
        return Err(Fail::new(1, codes::SYNC_FAILED, format!("packing the sandbox's work exited {code}: {}", said.trim())));
    }
    let packed: Vec<u8> = ran.stdout.into_iter().filter(|b| !b.is_ascii_whitespace()).collect();
    let gz = base64::engine::general_purpose::STANDARD.decode(&packed).map_err(|err| Fail::new(1, codes::SYNC_FAILED, format!("the sandbox's work did not arrive whole: {err}")))?;
    std::fs::create_dir_all(to).map_err(|err| Fail::new(1, codes::SYNC_FAILED, format!("could not make {}: {err}", to.display())))?;
    let root = to.canonicalize().map_err(|err| Fail::new(1, codes::SYNC_FAILED, format!("{}: {err}", to.display())))?;
    if gz.is_empty() {
        return Ok(json!({ "bytes": 0, "files": 0, "skipped": 0 }));
    }
    let unpacked = untar::unpack_gz(&gz, &root).map_err(|err| Fail::new(1, codes::SYNC_FAILED, err.to_string()))?;
    Ok(json!({ "bytes": unpacked.bytes, "files": unpacked.files, "skipped": unpacked.skipped }))
}

/// `stop`: pauses the sandbox with its memory (`POST /sandboxes/{id}/pause`,
/// `{"memory": true}`): RAM and disk kept, nothing billed while paused, and
/// `resume` brings it back as it was. One already paused is stopped; a
/// pause E2B cannot take right now (503) is asked again within the call.
///
/// `kill` is the same pause, never a delete: the sandbox stays resumable
/// (`resume` after `kill` brings it back), and one already gone (404, 410,
/// or an id E2B never gave) is stopped, as asked. `stop` reports that one
/// `not_found`. Only `destroy` deletes.
pub fn stop(e2b: &E2b, id: &str, kill: bool) -> Result<Value, Fail> {
    let deadline = Deadline::within(e2b.env.overall, if kill { "kill" } else { "stop" });
    let path = format!("{}/pause", sandbox_path(id));
    loop {
        match e2b.api.call(Method::POST, &path, Some(&json!({ "memory": true })), &[], deadline.request()?) {
            Ok(_) => break,
            Err(err) if kill && gone(&err) => break,
            Err(err) if err.status() == Some(409) => {
                let state = look(e2b, id, deadline.request()?).ok().and_then(|s| s.get("state").and_then(Value::as_str).map(str::to_owned));
                if state.as_deref() != Some("paused") {
                    return Err(e2b_fail(err));
                }
                break;
            }
            Err(err) if err.is_transient() && deadline.left() > e2b.env.poll + Duration::from_secs(1) => std::thread::sleep(e2b.env.poll),
            Err(err) => return Err(e2b_fail(err)),
        }
    }
    Ok(json!({ "id": id, "state": "stopped" }))
}

/// `destroy`: the sandbox killed for good (`DELETE /sandboxes/{id}`),
/// within the call's time.
pub fn destroy(e2b: &E2b, id: &str) -> Result<(), Fail> {
    destroy_within(e2b, id, e2b.env.overall)
}

/// The sandbox killed within `time`. One already gone is what was asked;
/// one busy (a pause still going) is asked again until the time is up.
fn destroy_within(e2b: &E2b, id: &str, time: Duration) -> Result<(), Fail> {
    let deadline = Deadline::within(time, "destroy");
    loop {
        match e2b.api.call(Method::DELETE, &sandbox_path(id), None, &[], deadline.request()?) {
            Ok(_) => return Ok(()),
            Err(err) if gone(&err) => return Ok(()),
            Err(err) if (err.status() == Some(409) || err.is_transient()) && deadline.left() > e2b.env.poll + Duration::from_secs(1) => std::thread::sleep(e2b.env.poll),
            Err(err) => return Err(e2b_fail(err)),
        }
    }
}

/// The body `connect` is sent with, by `resume` and `endpoint` alike:
/// `timeout_s` ([`resume_ttl_s`], [`endpoint_ttl_s`]). Never left out,
/// which would set E2B's 300 s.
fn connect_body(timeout_s: u64) -> Value {
    json!({ "timeout": timeout_s })
}

/// What a sandbox's details (`GET`'s) say its lifetime is. pill's own
/// marks first: [`THREAD_LIFETIME`] a thread's, [`JOB_TTL_KEY`] a job's.
/// One made before the marks were falls back to E2B's own
/// `lifecycle.onTimeout` (optional in `SandboxDetail`): `pause` is how a
/// thread's is made, `kill` a job's. Saying none of these: unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifetime {
    Thread,
    Job,
    Unknown,
}

pub fn lifetime(detail: &Value) -> Lifetime {
    let mark = |key: &str| detail.get("metadata").and_then(|m| m.get(key));
    if mark(THREAD_LIFETIME.0).and_then(Value::as_str) == Some(THREAD_LIFETIME.1) {
        return Lifetime::Thread;
    }
    if mark(JOB_TTL_KEY).is_some() {
        return Lifetime::Job;
    }
    match detail.get("lifecycle").and_then(|l| l.get("onTimeout")).and_then(Value::as_str) {
        Some("pause") => Lifetime::Thread,
        Some("kill") => Lifetime::Job,
        _ => Lifetime::Unknown,
    }
}

/// Whether a sandbox's details say it is a thread's ([`lifetime`]). One
/// that says neither is not: `resume` gives it the time asked.
pub fn is_thread_s(detail: &Value) -> bool {
    lifetime(detail) == Lifetime::Thread
}

/// The time `resume` connects with: the keep-alive time pill asked
/// (`asked`), unless the sandbox is a thread's (`detail`, when it could be
/// read), which keeps a thread's day ([`THREAD_TTL_S`]) as pill's thread
/// wake gives it. Nothing asked (that wake, or a member's in Settings): as
/// `endpoint` at `now` ([`endpoint_ttl_s`]), so a job's sandbox keeps its
/// own time and never gets a day of it; one not read, a thread's day.
pub fn resume_ttl_s(asked: Option<u64>, detail: Option<&Value>, now: i64) -> u64 {
    match (asked, detail) {
        (Some(ttl), detail) if !detail.is_some_and(is_thread_s) => ttl,
        (None, Some(detail)) => endpoint_ttl_s(detail, now),
        _ => THREAD_TTL_S,
    }
}

/// The time `endpoint` connects with, and a `resume` that asks none
/// (`connect` only ever extends): a thread's day for a thread's sandbox,
/// and for one that says neither (made before the marks, its lifecycle
/// unknown), as it always had, so a reconnect still extends an older
/// thread's. For a job's ([`lifetime`]) running, the time it has left
/// (`endAt`), held within [`TTL_LEAST_S`] and [`TTL_MOST_S`], so a preview
/// never stretches it: past its end (in E2B's kill window, or the host's
/// clock ahead), the least. For a job's not running (paused by `stop`, so
/// `connect` resumes it), or its end unknown, its own `--ttl`
/// ([`JOB_TTL_KEY`]); without one, a day.
pub fn endpoint_ttl_s(detail: &Value, now: i64) -> u64 {
    if lifetime(detail) != Lifetime::Job {
        return THREAD_TTL_S;
    }
    let running = detail.get("state").and_then(Value::as_str).is_none_or(|s| s == "running");
    if let Some(end) = detail.get("endAt").and_then(epoch_s).filter(|_| running) {
        return end.saturating_sub(now).clamp(TTL_LEAST_S as i64, TTL_MOST_S as i64) as u64;
    }
    let own = detail.get("metadata").and_then(|m| m.get(JOB_TTL_KEY)).and_then(Value::as_str);
    keep_alive_s(own).unwrap_or(THREAD_TTL_S)
}

/// `connect` (v2): the sandbox's details and fresh tokens, resuming it if
/// paused; its time to live only ever extended, to `body`'s `timeout`, or
/// to the Hobby plan's hour when that is all it allows (kept in `body`).
fn connect_sandbox(e2b: &E2b, id: &str, body: &mut Value, deadline: &Deadline) -> Result<Value, ApiError> {
    let path = format!("/v2{}/connect", sandbox_path(id));
    loop {
        let within = deadline.request().map_err(|_| out_of_time("connect"))?;
        match e2b.api.call(Method::POST, &path, Some(body), &[], within) {
            Err(err) if hobby_refusal(&err) && body["timeout"].as_u64().is_some_and(|t| t > HOBBY_MOST_S) => body["timeout"] = json!(HOBBY_MOST_S),
            got => return got,
        }
    }
}

/// `resume`: a paused sandbox resumed with its memory (`POST
/// /v2/sandboxes/{id}/connect`), its time to live extended to the
/// keep-alive time pill asked (`PILL_SANDBOX_TTL_S`, [`keep_alive_s`]),
/// else a job's to its own; a thread's sandbox is always back to a
/// thread's ([`THREAD_TTL_S`], [`resume_ttl_s`]). On a Hobby account, at
/// most its hour. A running one is running, its time to live extended
/// alike. One still being paused is waited for, then resumed
/// (`sandbox_stopping` if the pause outlasts the call, even if the last
/// ask got no answer). One paused while its agent did not answer can only
/// come back from disk, and is. One E2B no longer has (killed, or paused
/// past its retention) is `not_found`, and pill makes a fresh one. Still
/// resuming when the call's time is up: `starting`.
pub fn resume(e2b: &E2b, id: &str) -> Result<Value, Fail> {
    let deadline = Deadline::within(e2b.env.resume_wait, "resume").with_request(e2b.env.resume_wait);
    // Whose it is: a thread's sandbox keeps its day, even named by a job a
    // member let run in it, and a job's its own time when none is asked.
    // Not read in time, or at all: the time asked, else a thread's day, and
    // `connect` says what is wrong.
    let detail = look(e2b, id, deadline.request()?.min(Duration::from_secs(10))).ok();
    let mut body = connect_body(resume_ttl_s(e2b.env.keep_alive_s, detail.as_ref(), now_s()));
    let room = || deadline.left() > e2b.env.poll + Duration::from_millis(200);
    let still_pausing = |said: &ApiError| Fail::new(1, codes::SANDBOX_STOPPING, format!("E2B was still pausing {id} when the call's time was up: {said}"));
    // E2B's newest answer, when it was that the sandbox is still being
    // paused. An ask with no answer says nothing new, and leaves it.
    let mut pausing: Option<ApiError> = None;
    loop {
        match connect_sandbox(e2b, id, &mut body, &deadline) {
            Ok(got) => {
                let sandbox = Sandbox::from_answer(id, &got)?;
                return Ok(json!({ "id": id, "state": if sandbox.state.is_empty() { "running" } else { spec_state(&sandbox.state) } }));
            }
            // Out of time, or no answer in it: still being paused if that is
            // the last E2B said, else it may still be resuming, and pill
            // asks `status` next.
            Err(ApiError::Network { .. }) if !room() => {
                return match &pausing {
                    Some(said) => Err(still_pausing(said)),
                    None => Ok(json!({ "id": id, "state": "starting" })),
                };
            }
            Err(err) if semantic(&err) == "sandbox_snapshot_guest_agent_unresponsive" && body.get("memory").is_none() => {
                body["memory"] = json!(false);
                pausing = None;
            }
            // Still being paused: wait for the pause, then resume.
            Err(err) if err.status() == Some(409) => {
                if !room() {
                    return Err(still_pausing(&err));
                }
                pausing = Some(err);
                std::thread::sleep(e2b.env.poll);
            }
            Err(err) if err.is_transient() && room() => {
                if err.status().is_some() {
                    pausing = None;
                }
                std::thread::sleep(e2b.env.poll);
            }
            Err(err) if err.status().is_some_and(|s| s >= 500) => return Err(Fail::new(1, codes::RESUME_FAILED, format!("E2B could not resume {id}: {err}"))),
            Err(err) => return Err(e2b_fail(err)),
        }
    }
}

/// `endpoint`: a sandbox's port on `https://<port>-<id>.<domain>`, both
/// asks within one call's time. Private unless `--public`: the sandbox's
/// URLs then need its traffic access token, which the hub sends as the
/// `e2b-traffic-access-token` header on every request (and on the
/// WebSocket's upgrade); it is in the answer's `headers`, on stdout alone,
/// and scrubbed from every failure. A sandbox whose URLs take traffic
/// without the token is not private: asked private, it is `not_private`,
/// and no URL is printed. A job's private one says when its sandbox's time
/// runs out (v1.4, `ttl`): E2B's own `endAt` where `connect` gives it, else
/// the time it was asked. A thread's (or one not known to be a job's) says
/// `until_stopped` and no time: the token is the whole sandbox's, and each
/// later `endpoint` or reconnect extends it, so a time said now would call
/// a link that leaked dead while it still works.
pub fn endpoint(e2b: &E2b, id: &str, port: u16, public: bool) -> Result<Value, Fail> {
    let deadline = Deadline::within(e2b.env.overall, "endpoint");
    let detail = look(e2b, id, deadline.request()?).map_err(e2b_fail)?;
    let private = detail.get("network").and_then(|n| n.get("allowPublicTraffic")).and_then(Value::as_bool) == Some(false);
    if !private && !public {
        return Err(Fail::new(1, codes::NOT_PRIVATE, format!("E2B's sandbox {id} takes traffic without its token: port {port} cannot be private")));
    }
    let sandbox = Sandbox::from_answer(id, &detail)?;
    let mut headers = std::collections::BTreeMap::new();
    let mut domain = sandbox.domain.clone();
    let (mut expires_at, mut lasts) = (None, None);
    if private {
        // The traffic token is in `connect`'s answer alone, not in `GET`'s;
        // `connect` keeps a thread's day, never cut to 300 s, and a job's
        // own time, never stretched to a day ([`endpoint_ttl_s`]).
        let now = now_s();
        let mut body = connect_body(endpoint_ttl_s(&detail, now));
        let got = connect_sandbox(e2b, id, &mut body, &deadline).map_err(e2b_fail)?;
        if lifetime(&detail) == Lifetime::Job {
            lasts = Some("ttl".to_owned());
            // Not said by E2B: the time it was given, `body`'s, cut to the
            // Hobby plan's hour where that is all it allows.
            let ends = got.get("endAt").and_then(epoch_s).or_else(|| body["timeout"].as_i64().map(|ttl| now + ttl));
            expires_at = ends.map(|at| at * 1000);
        } else {
            lasts = Some("until_stopped".to_owned());
        }
        let token = got.get("trafficAccessToken").and_then(Value::as_str).filter(|t| !t.is_empty()).ok_or_else(|| Fail::bad_answer(format!("E2B gave no traffic token for the private sandbox {id}")))?;
        held::hold_on_failure(token);
        domain = Sandbox::from_answer(id, &got)?.domain.or(domain);
        headers.insert("e2b-traffic-access-token".to_owned(), token.to_owned());
    }
    let host_id = sandbox.id.to_ascii_lowercase();
    if host_id.is_empty() || !host_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(Fail::bad_answer("E2B's sandbox id cannot be a host name"));
    }
    let url = format!("https://{port}-{host_id}.{}", domain.as_deref().unwrap_or(&e2b.domain));
    let answer = EndpointAnswer { url, port: Some(port), public: !private, headers, expires_at, lifetime: lasts };
    serde_json::to_value(answer).map_err(|err| Fail::new(1, codes::INTERNAL, err.to_string()))
}

/// stdin, when it is not a terminal: at most [`STDIN_MOST`] bytes.
pub fn read_stdin() -> Result<Option<Vec<u8>>, Fail> {
    pill_sandbox_sdk::args::read_stdin(STDIN_MOST)
}

/// Runs the plugin as a program would be run: the exit code to leave with.
pub fn main_with(args: &[String], env: &Env) -> i32 {
    if let Some(raw) = &env.credential {
        held::hold(raw);
        if let Ok(creds) = read_credential(raw) {
            held::hold(&creds.api_key);
        }
    }
    let result = run(args, env, &mut read_stdin);
    held::finish(result, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The time it is, for [`resume_ttl_s`].
    const NOW: i64 = 1_000_000;

    #[test]
    fn a_credential_is_the_key_or_json_holding_it() {
        assert_eq!(read_credential(" e2b_abc123 ").unwrap(), Creds { api_key: "e2b_abc123".into(), domain: None, template: None });
        let c = read_credential(r#"{"api_key":"e2b_k","domain":"EU.E2B.dev.","template":"pill-base"}"#).unwrap();
        assert_eq!((c.api_key.as_str(), c.domain.as_deref(), c.template.as_deref()), ("e2b_k", Some("eu.e2b.dev"), Some("pill-base")));
        assert_eq!(read_credential(r#"{"api_key":"e2b_k","domain":""}"#).unwrap().domain, None);
        for bad in ["", "  ", "{", r#"{"domain":"e2b.app"}"#, r#"{"api_key":""}"#, r#"{"api_key":"k","domain":"https://e2b.app"}"#, r#"{"api_key":"k","domain":7}"#, r#"{"api_key":"k","template":"a b"}"#] {
            let fail = read_credential(bad).unwrap_err();
            assert!(fail.exit != 0, "{bad}");
            assert!(!fail.message.contains("\"k\""), "{bad}: {}", fail.message);
        }
        // The key is never in its Debug.
        assert!(!format!("{:?}", read_credential("e2b_s3cr3t").unwrap()).contains("s3cr3t"));
    }

    #[test]
    fn resume_s_keep_alive_time_is_held_within_a_ttl_s_bounds() {
        assert_eq!(keep_alive_s(Some("5400")), Some(5400));
        assert_eq!(keep_alive_s(Some(" 4500 ")), Some(4500));
        assert_eq!(keep_alive_s(Some("60")), Some(TTL_LEAST_S));
        assert_eq!(keep_alive_s(Some("1")), Some(TTL_LEAST_S));
        assert_eq!(keep_alive_s(Some("86400")), Some(TTL_MOST_S));
        assert_eq!(keep_alive_s(Some("999999")), Some(TTL_MOST_S));
        for bad in [None, Some(""), Some("  "), Some("0"), Some("-5"), Some("soon"), Some("1.5")] {
            assert_eq!(keep_alive_s(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn domains_are_host_names() {
        assert_eq!(domain_name("e2b.app").unwrap(), "e2b.app");
        for bad in ["e2b", "https://e2b.app", "e2b.app/x", ".e2b.app", "e2b..app", "e2b.app-", "a b.c", ""] {
            assert!(domain_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn states_map_to_the_spec_s() {
        assert_eq!(spec_state("running"), "running");
        assert_eq!(spec_state("paused"), "stopped");
        assert!(GONE.contains(&"killed") && !GONE.contains(&"paused"));
        assert_eq!(spec_state("pausing"), "stopped");
        assert_eq!(spec_state("resuming"), "starting");
        assert_eq!(spec_state(""), "stopped");
    }

    #[test]
    fn describe_declares_e2b_s_sizes_and_capabilities() {
        let d = describe();
        assert_eq!(
            d["resources"],
            json!({
                "sizes": [
                    { "name": "default", "vcpu": 2, "ram_gb": 0.5 },
                    { "name": "small", "vcpu": 1, "ram_gb": 1 },
                    { "name": "medium", "vcpu": 2, "ram_gb": 4 },
                    { "name": "large", "vcpu": 4, "ram_gb": 8 },
                    { "name": "xlarge", "vcpu": 8, "ram_gb": 8 }
                ],
                "default_vcpu": 2,
                "default_ram_gb": 0.5
            })
        );
        assert!(d["resources"].get("gpus").is_none());
        assert_eq!(d["capabilities"], json!({ "endpoint": true, "resume": true }));
        assert_eq!(d["create"], json!(["project", "ttl", "isolated", "size", "vcpu", "ram_gb"]));
        assert_eq!((d["fields"]["warm_bases"].as_bool(), d["fields"]["stop_action"].as_bool()), (Some(false), Some(true)));
        let typed: Describe = serde_json::from_value(d.clone()).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(), d);
        for tier in d["resources"]["sizes"].as_array().unwrap() {
            assert_eq!(size(tier["name"].as_str().unwrap()).unwrap(), tier["name"].as_str().unwrap());
        }
    }

    #[test]
    fn a_shape_is_asked_only_when_one_is_named() {
        // pill's default image asks nothing: the template's own size.
        assert_eq!(shape("default", None, None, None), Shape { name: "default", vcpu: None, ram_gb: None });
        assert_eq!(shape("pill-rust", None, None, None), Shape { name: "default", vcpu: None, ram_gb: None });
        assert_eq!(shape("large", None, None, None), Shape { name: "large", vcpu: Some(4), ram_gb: Some(RamGb::gib(8)) });
        assert_eq!(shape("default", Some("medium"), None, None), Shape { name: "medium", vcpu: Some(2), ram_gb: Some(RamGb::gib(4)) });
        // `--size` wins over `--image`, and `--vcpu`/`--ram-gb` over both.
        assert_eq!(shape("large", Some("small"), None, None), Shape { name: "small", vcpu: Some(1), ram_gb: Some(RamGb::gib(1)) });
        assert_eq!(shape("large", Some("default"), None, None), Shape { name: "default", vcpu: None, ram_gb: None });
        assert_eq!(shape("default", Some("large"), Some(6), None), Shape { name: "custom", vcpu: Some(6), ram_gb: Some(RamGb::gib(8)) });
        assert_eq!(shape("default", None, None, Some(16)), Shape { name: "custom", vcpu: None, ram_gb: Some(RamGb::gib(16)) });
        // The template's own RAM is never asked for beside a number of vCPUs.
        assert_eq!(shape("default", Some("default"), Some(4), None), Shape { name: "custom", vcpu: Some(4), ram_gb: None });
        assert!(!shape("default", Some("default"), None, None).sized() && shape("default", None, Some(1), None).sized() && shape("default", None, None, Some(1)).sized());
    }

    #[test]
    fn a_create_body_is_private_with_pill_s_metadata() {
        // A job's: its own `--ttl`, killed then.
        let opts = CreateOpts { project: Some("web"), ttl_s: Some(7200), shape: shape("xlarge", None, None, None) };
        let body = create_body("base", "thr_1", &opts);
        assert_eq!(
            body,
            json!({
                "templateID": "base", "timeout": 7200, "autoPause": false, "secure": true, "allow_internet_access": true,
                "network": { "allowPublicTraffic": false, "exposeLocalhostPorts": true },
                "metadata": { "pill": "1", "pill_thread": "thr_1", "pill_project": "web", "pill_ttl_s": "7200" },
                "cpuCount": 8, "memoryMB": 8192
            })
        );
        // A thread's: no `--ttl`, a day, and paused then, never killed.
        let plain = create_body("base", "t\u{7}x", &CreateOpts { project: Some(""), ttl_s: None, shape: shape("default", None, None, None) });
        assert_eq!((plain["timeout"].as_u64(), plain["autoPause"].as_bool()), (Some(86_400), Some(true)));
        assert!(plain.get("cpuCount").is_none() && plain.get("memoryMB").is_none() && plain["metadata"].get("pill_project").is_none());
        assert_eq!(plain["metadata"]["pill_thread"], "tx");
        // Marked a thread's, so no job's keep-alive ever cuts its day.
        assert_eq!((plain["metadata"]["pill_lifetime"].as_str(), plain["metadata"].get("pill_ttl_s")), (Some("thread"), None));
        assert!(is_thread_s(&plain) && !is_thread_s(&body));
        assert!(plain.get("envVars").is_none(), "never the account's environment");
    }

    #[test]
    fn a_thread_s_sandbox_keeps_its_day_whatever_keep_alive_is_asked() {
        let thread = json!({ "state": "paused", "metadata": { "pill": "1", "pill_thread": "thr_1", "pill_lifetime": "thread" } });
        let job = json!({ "state": "paused", "metadata": { "pill": "1", "pill_thread": "thr_1", "pill_ttl_s": "4500" } });
        let unmarked = json!({ "state": "paused", "metadata": { "pill": "1", "pill_thread": "thr_1" } });
        // A thread's: its day, asked a job's time or not.
        assert_eq!(resume_ttl_s(Some(4500), Some(&thread), NOW), THREAD_TTL_S);
        assert_eq!(resume_ttl_s(None, Some(&thread), NOW), THREAD_TTL_S);
        // A job's, one made before the marks, or one not read: the time asked.
        assert_eq!(resume_ttl_s(Some(4500), Some(&job), NOW), 4500);
        assert_eq!(resume_ttl_s(Some(4500), Some(&unmarked), NOW), 4500);
        assert_eq!(resume_ttl_s(Some(4500), None, NOW), 4500);
        // Nothing asked: a thread's day where it says neither, or is not read.
        assert_eq!(resume_ttl_s(None, Some(&unmarked), NOW), THREAD_TTL_S);
        assert_eq!(resume_ttl_s(None, None, NOW), THREAD_TTL_S);
        // Only the exact mark counts.
        for not in [json!({ "metadata": { "pill_lifetime": "job" } }), json!({ "metadata": { "pill_lifetime": true } }), json!({ "metadata": null }), json!({})] {
            assert!(!is_thread_s(&not), "{not}");
        }
    }

    #[test]
    fn a_job_s_sandbox_woken_with_no_time_asked_keeps_its_own() {
        let job = |state: &str, end: Value| json!({ "state": state, "endAt": end, "metadata": { "pill": "1", "pill_ttl_s": "4500" } });
        // Stopped, then woken in Settings: its own `--ttl`, never a day.
        assert_eq!(resume_ttl_s(None, Some(&job("paused", json!(NOW - 60))), NOW), 4500);
        assert_eq!(resume_ttl_s(None, Some(&job("paused", Value::Null)), NOW), 4500);
        // Running already: the time it has left, at least the least.
        assert_eq!(resume_ttl_s(None, Some(&job("running", json!(NOW + 1800))), NOW), 1800);
        assert_eq!(resume_ttl_s(None, Some(&job("running", json!(NOW - 5))), NOW), TTL_LEAST_S);
        // A job's time asked wins, whatever is left.
        assert_eq!(resume_ttl_s(Some(7200), Some(&job("running", json!(NOW + 1800))), NOW), 7200);
        // Made before the marks: a day where its lifecycle says a thread's,
        // or nothing; a job's has no `--ttl` to keep once paused.
        let old = |state: &str, on: Value| json!({ "state": state, "endAt": NOW + 900, "metadata": { "pill": "1" }, "lifecycle": { "onTimeout": on } });
        assert_eq!(resume_ttl_s(None, Some(&old("running", json!("pause"))), NOW), THREAD_TTL_S);
        assert_eq!(resume_ttl_s(None, Some(&old("running", Value::Null)), NOW), THREAD_TTL_S);
        assert_eq!(resume_ttl_s(None, Some(&old("running", json!("kill"))), NOW), 900);
        assert_eq!(resume_ttl_s(None, Some(&old("paused", json!("kill"))), NOW), THREAD_TTL_S);
    }

    #[test]
    fn a_sandbox_made_before_the_marks_is_told_by_its_lifecycle() {
        let with = |meta: Value, on: Value| json!({ "metadata": meta, "lifecycle": { "onTimeout": on } });
        let unmarked = json!({ "pill": "1" });
        // pill's marks first, whatever E2B's lifecycle says.
        assert_eq!(lifetime(&with(json!({ "pill_lifetime": "thread" }), json!("kill"))), Lifetime::Thread);
        assert_eq!(lifetime(&with(json!({ "pill_ttl_s": "4500" }), json!("pause"))), Lifetime::Job);
        // Unmarked: paused at its time is a thread's, killed a job's.
        assert_eq!(lifetime(&with(unmarked.clone(), json!("pause"))), Lifetime::Thread);
        assert_eq!(lifetime(&with(unmarked.clone(), json!("kill"))), Lifetime::Job);
        // Saying neither: unknown.
        for unknown in [with(unmarked.clone(), json!("snapshot")), with(unmarked.clone(), Value::Null), json!({ "metadata": unmarked, "lifecycle": null }), json!({})] {
            assert_eq!(lifetime(&unknown), Lifetime::Unknown, "{unknown}");
        }
        // `resume`: an older thread's keeps its day; an unknown one, the time asked.
        assert_eq!(resume_ttl_s(Some(4500), Some(&with(json!({ "pill": "1" }), json!("pause"))), NOW), THREAD_TTL_S);
        assert_eq!(resume_ttl_s(Some(4500), Some(&with(json!({ "pill": "1" }), json!("kill"))), NOW), 4500);
        assert_eq!(resume_ttl_s(Some(4500), Some(&json!({ "metadata": { "pill": "1" } })), NOW), 4500);
    }

    #[test]
    fn endpoint_never_stretches_a_job_s_sandbox_past_its_own_time() {
        let now = 1_000_000;
        let at = |s: i64| json!(s);
        let sandbox = |state: &str, end: Value, meta: Value| json!({ "state": state, "endAt": end, "metadata": meta });
        let job = json!({ "pill": "1", "pill_ttl_s": "4500" });
        let thread = json!({ "pill": "1", "pill_lifetime": "thread" });
        // A thread's: its day, as before.
        assert_eq!(endpoint_ttl_s(&sandbox("running", at(now + 600), thread.clone()), now), THREAD_TTL_S);
        assert_eq!(endpoint_ttl_s(&sandbox("paused", Value::Null, thread), now), THREAD_TTL_S);
        // A job's running: the time it has left, never more (at least the least).
        assert_eq!(endpoint_ttl_s(&sandbox("running", at(now + 1800), job.clone()), now), 1800);
        assert_eq!(endpoint_ttl_s(&sandbox("running", json!("1970-01-12T13:46:40Z"), job.clone()), now - 3600), 3600);
        assert_eq!(endpoint_ttl_s(&sandbox("running", at(now + 5), job.clone()), now), TTL_LEAST_S);
        // A job's running past its end (E2B's kill window, the host's clock
        // ahead): the least, never its whole `--ttl` again.
        assert_eq!(endpoint_ttl_s(&sandbox("running", at(now), job.clone()), now), TTL_LEAST_S);
        assert_eq!(endpoint_ttl_s(&sandbox("running", at(now - 600), job.clone()), now), TTL_LEAST_S);
        assert_eq!(endpoint_ttl_s(&sandbox("running", json!("1970-01-12T13:46:40Z"), job.clone()), now + 30), TTL_LEAST_S);
        // A job's paused (`connect` resumes it), or its end unknown: its own `--ttl`.
        assert_eq!(endpoint_ttl_s(&sandbox("paused", at(now - 60), job.clone()), now), 4500);
        assert_eq!(endpoint_ttl_s(&sandbox("paused", at(now + 600), job.clone()), now), 4500);
        assert_eq!(endpoint_ttl_s(&sandbox("running", Value::Null, job.clone()), now), 4500);
        assert_eq!(endpoint_ttl_s(&sandbox("running", json!("soon"), job.clone()), now), 4500);
        assert_eq!(endpoint_ttl_s(&json!({ "state": "running", "metadata": job }), now), 4500);
        // Made before the marks, saying neither: a day, running or not, so
        // a reconnect still extends an older thread's.
        let unmarked = json!({ "pill": "1" });
        assert_eq!(endpoint_ttl_s(&sandbox("running", at(now + 900), unmarked.clone()), now), THREAD_TTL_S);
        assert_eq!(endpoint_ttl_s(&sandbox("running", at(now - 60), unmarked.clone()), now), THREAD_TTL_S);
        assert_eq!(endpoint_ttl_s(&sandbox("paused", Value::Null, unmarked.clone()), now), THREAD_TTL_S);
        assert_eq!(endpoint_ttl_s(&json!({}), now), THREAD_TTL_S);
        // Told by E2B's lifecycle: paused at its time, a thread's day; killed,
        // a job's time left (its end passed, the least; paused, a day, having
        // no `--ttl` of its own).
        let old = |state: &str, end: Value, on: &str| json!({ "state": state, "endAt": end, "metadata": unmarked, "lifecycle": { "onTimeout": on } });
        assert_eq!(endpoint_ttl_s(&old("running", at(now + 900), "pause"), now), THREAD_TTL_S);
        assert_eq!(endpoint_ttl_s(&old("running", at(now + 900), "kill"), now), 900);
        assert_eq!(endpoint_ttl_s(&old("running", at(now - 5), "kill"), now), TTL_LEAST_S);
        assert_eq!(endpoint_ttl_s(&old("paused", at(now - 5), "kill"), now), THREAD_TTL_S);
    }

    #[test]
    fn a_list_item_has_the_declared_fields_alone() {
        let s = json!({ "sandboxID": "ixyz", "templateID": "base", "startedAt": "1970-01-01T00:01:00Z", "cpuCount": 2, "memoryMB": 1536, "state": "running", "envdVersion": "0.2", "metadata": { "pill_thread": "thr_1", "pill_project": "web", "pill": "1" } });
        assert_eq!(list_item(&s, 120).unwrap(), json!({ "id": "ixyz", "thread": "thr_1", "project": "web", "up_s": 60, "vcpu": 2, "mem_gb": 1.5 }));
        assert_eq!(list_item(&json!({ "sandboxID": "a", "memoryMB": 4096 }), 0).unwrap(), json!({ "id": "a", "mem_gb": 4 }));
        assert!(list_item(&json!({ "id": "x" }), 0).is_none());
    }

    #[test]
    fn capacity_refusals_send_the_job_elsewhere() {
        let err = |status: u16, semantic: &str| ApiError::Status { provider: &E2B, status, code: "http_503".into(), message: "no".into(), body: json!({ "code": status, "error_code": semantic, "message": "no" }) };
        assert_eq!(e2b_fail(err(503, "sandbox_capacity_unavailable")).code, "capacity_exhausted");
        assert_eq!(e2b_fail(err(504, "sandbox_placement_timeout")).code, "capacity_exhausted");
        assert_eq!(e2b_fail(err(429, "x")).code, "rate_limited");
        assert_eq!(e2b_fail(err(402, "x")).code, "payment_required");
    }

    #[test]
    fn a_size_refused_is_the_next_provider_s_to_try() {
        let err = |status: u16, message: &str| ApiError::Status { provider: &E2B, status, code: format!("http_{status}"), message: message.into(), body: json!({ "code": status, "message": message }) };
        for said in ["Resizable templates are not enabled for your team", "cpuCount must be at most 8", "memoryMB must be even", "max_memory exceeded", "too many vCPUs"] {
            let fail = e2b_create_fail(err(400, said), true);
            assert_eq!((fail.exit, fail.code.as_str()), (1, "size_refused"), "{said}");
            assert!(fail.message.contains(said) && fail.message.contains("via `template` in the credential") && !fail.message.contains("E2B_TEMPLATE"), "{}", fail.message);
            // No size asked for: the template's own fault, never the size's.
            assert_eq!(e2b_create_fail(err(400, said), false).code, "http_400", "{said}");
        }
        for (status, said, code) in [
            (400, "Timeout cannot be greater than 1 hours", "http_400"),
            (400, "Invalid sandbox ID: memory", "not_found"),
            (400, "template 'memory-heavy' not found", "http_400"),
            (400, "bad metadata", "http_400"),
            (500, "out of memory", "http_500"),
            (429, "too many vcpu", "rate_limited"),
        ] {
            assert_eq!(e2b_create_fail(err(status, said), true).code, code, "{status} {said}");
        }
    }

    #[test]
    fn e2b_s_own_code_says_whether_a_size_was_refused_before_its_words_do() {
        let err = |status: u16, code: &str, message: &str| ApiError::Status { provider: &E2B, status, code: format!("http_{status}"), message: message.into(), body: json!({ "code": status, "error_code": code, "message": message }) };
        // A code that names a size, whatever the words are.
        for code in ["sandbox_cpu_limit_exceeded", "sandbox_memory_limit_exceeded", "template_not_resizable", "invalid_cpu_count", "invalid_memory_mb", "SANDBOX_MEMORY_INVALID"] {
            assert_eq!(e2b_create_fail(err(400, code, "refused"), true).code, "size_refused", "{code}");
            assert_eq!(e2b_create_fail(err(400, code, "refused"), false).code, "http_400", "{code}: no size asked for");
            assert_eq!(e2b_create_fail(err(500, code, "refused"), true).code, "http_500", "{code}: no refusal");
        }
        // Another code, whatever its words hold.
        for (code, said) in [("template_not_found", "no template 'memory-heavy'"), ("invalid_template", "template 'memory-heavy' is invalid"), ("invalid_metadata", "bad vcpu label")] {
            assert_eq!(e2b_create_fail(err(400, code, said), true).code, "http_400", "{code}");
        }
        // An empty code is none: its words are read.
        assert_eq!(e2b_create_fail(err(400, "", "Resizable templates are not enabled for your team"), true).code, "size_refused");
    }

    #[test]
    fn envd_is_reached_as_upstream_reaches_it() {
        // E2B's own domains: the stable `sandbox.` host.
        for d in ["e2b.app", "e2b.dev", "e2b.pro", "e2b-staging.dev"] {
            assert_eq!(envd_base(None, d, "isbx1").unwrap(), format!("https://sandbox.{d}"));
        }
        // A region, BYOC or self-hosted domain: the sandbox's own envd host.
        assert_eq!(envd_base(None, "eu.byoc.example.com", "iSbx1").unwrap(), "https://49983-isbx1.eu.byoc.example.com");
        assert_eq!(envd_base(Some("http://127.0.0.1:9"), "byoc.example.com", "x").unwrap(), "http://127.0.0.1:9");
        assert_eq!(envd_base(None, "byoc.example.com", "bad id").unwrap_err().code, "bad_answer");
        assert_eq!(envd_base(Some("http://envd.example.com"), "e2b.app", "x").unwrap_err().code, "internal");
    }

    #[test]
    fn a_sandbox_s_debug_never_shows_its_token() {
        let s = Sandbox { id: "i1".into(), state: "running".into(), envd_token: Some("envd-s3cr3t-tok".into()), domain: None };
        let shown = format!("{s:?}");
        assert!(!shown.contains("s3cr3t") && shown.contains("[redacted]"), "{shown}");
    }

    #[test]
    fn the_exec_line_runs_in_the_work_folder() {
        let cmd: Vec<String> = ["echo", "a b", "FOO=bar"].iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(exec_line(&cmd), "mkdir -p /home/user/work && cd /home/user/work && echo 'a b' 'FOO=bar'");
        assert!(sync_line().contains("tar -C \"$d\" -czf"));
    }
}
