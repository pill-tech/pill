//! Modal as a pill sandbox provider.
//!
//! `pill-sandbox-modal` speaks the Pill Sandbox Plugin API, v1 with v1.1's
//! `endpoint` and v1.2's resource catalog and GPUs
//! (`docs/pill-sandbox-plugin-spec.md`), over Modal's own gRPC API in pure
//! Rust: `prost` messages ([`proto`]) over HTTP/2 and rustls ([`grpc`]). No
//! Python, no Node, no CLI, no OpenSSL and no `protoc`.
//!
//! Its key is a token's id and secret (`MODAL_TOKEN_ID` and
//! `MODAL_TOKEN_SECRET`, or both packed as JSON in `PILL_SANDBOX_CREDENTIAL`),
//! sent as `x-modal-token-id` / `x-modal-token-secret` metadata on every call
//! and never printed. Neither is the command router's key (a JWT, hidden
//! everywhere), nor, on a failure, a connect token (`endpoint`'s header,
//! shown on success alone).
//!
//! | Command | Modal |
//! | --- | --- |
//! | `create` | `AppGetOrCreate` (`pill-sandboxes`), `ImageGetOrCreate` (+ `ImageJoinStreaming` while it builds), `SandboxCreate` (resources, GPU, `timeout_secs`, Pill tags; no open ports), then `SandboxGetTaskId` until ready and the work folder made while the call has time |
//! | `status` | `SandboxWait` (timeout 0): ended is `stopped`; else `SandboxGetTaskId`: a task is `running`, none yet `starting` |
//! | `exec`, `sync` | `SandboxGetTaskId`, `TaskGetCommandRouterAccess`, then the router's `TaskExecStart`, `TaskExecStdinWrite`, `TaskExecStdioRead` (stdout and stderr at once) and `TaskExecWait` |
//! | `stop`, `kill`, `destroy` | `SandboxTerminate` (a Modal sandbox does not come back: `resume` is not declared) |
//! | `count`, `list` | `SandboxList` tagged `pill=1`, paged by `before_timestamp` |
//! | `endpoint` | `SandboxCreateConnectToken` → `https://` URL + `Authorization: Bearer <token>`; `--public` is refused (`unsupported`): no sandbox has a public port |

pub mod grpc;
pub mod proto;

use base64::Engine;
use grpc::{Channel, GrpcError, Transport};
use pill_sandbox_sdk::args::{after_dashes, count_up_to, flag, no_more, one_of, option, options, ttl_s};
use pill_sandbox_sdk::deadline::{CREATE_WAIT, REQUEST};
use pill_sandbox_sdk::protocol::{Capabilities, Describe, DescribeResources, EndpointAnswer, Fields, SizeTier, API};
use pill_sandbox_sdk::util::{clean_name, now_s, positive, var};
use pill_sandbox_sdk::{call_timeout, codes, exit_code, failed_create, port, sandbox_id, shell_line, untar, within_call, Deadline, Done, Fail};
use proto::{client as cp, router as tr};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The Go SDK version Modal is told, under its client type 9
/// (`CLIENT_TYPE_LIBMODAL_GO`): Modal refuses `AppGetOrCreate` and
/// `SandboxCreate` to a version it cannot read.
pub const LIBMODAL_VERSION: &str = "modal-go/0.12.0";

/// The names the token is declared under.
pub const ID_VAR: &str = "MODAL_TOKEN_ID";
pub const SECRET_VAR: &str = "MODAL_TOKEN_SECRET";
/// The name pill always gives the key: with two declared, the only one,
/// holding both as JSON (`{"token_id": "ak-…", "token_secret": "as-…"}`).
pub const CREDENTIAL_VAR: &str = pill_sandbox_sdk::CREDENTIAL_VAR;
pub const SETUP_URL: &str = "https://modal.com/settings/tokens";
/// Where Modal's API answers, unless `MODAL_SERVER_URL` says otherwise.
pub const DEFAULT_URL: &str = "https://api.modal.com";
/// The Modal app every sandbox is made in, unless `MODAL_APP_NAME` says.
pub const DEFAULT_APP: &str = "pill-sandboxes";
/// What a sandbox boots when `--image` names no registry image: it has
/// the `sh`, `base64`, `tar`, `head`, `tail` and `setsid` pill's jobs use.
pub const DEFAULT_IMAGE: &str = "ubuntu:24.04";
/// Modal's image builder version, as its own clients default to.
pub const BUILDER_VERSION: &str = "2025.06";
/// The folder `exec` runs in and `sync` copies back.
pub const WORK_DIR: &str = "/root/work";
/// The tag every sandbox this plugin makes carries, and those it lists.
pub const PILL_TAG: (&str, &str) = ("pill", "1");

/// Modal's GPUs, as `create --gpu` takes them (Modal says `A10`, never
/// `A10G`): what `describe.resources.gpus` says.
pub const GPUS: [&str; 10] = ["T4", "L4", "A10", "L40S", "A100-40GB", "A100-80GB", "H100", "H200", "B200", "B300"];
/// Sizes, smallest first: name, vCPUs, GiB of RAM. On Modal one core is
/// two vCPUs (`milli_cpu` is thousandths of a core).
pub const SIZES: &[(&str, u32, u32); 5] = &[("small", 1, 2), ("default", 2, 4), ("large", 4, 8), ("xlarge", 8, 16), ("max", 16, 32)];
const SIZE_NAMES: [&str; 5] = [SIZES[0].0, SIZES[1].0, SIZES[2].0, SIZES[3].0, SIZES[4].0];
pub const DEFAULT_SIZE: &str = "default";
/// The most `--vcpu` and `--ram-gb` may ask: the `max` size.
pub const MAX_VCPU: u32 = 16;
pub const MAX_RAM_GB: u32 = 32;
/// GiB of RAM per vCPU when `--vcpu` is asked without `--ram-gb`.
const RAM_PER_VCPU: u32 = 2;

/// The least and most a `--ttl` may ask: Modal keeps a sandbox 24 hours
/// at most. With no `--ttl` (a thread's sandbox, which cannot be resumed
/// once it ends), the most: the hub stops an idle one itself; a job
/// always passes its own.
const TTL_LEAST_S: u64 = 600;
pub const TTL_MOST_S: u64 = 86_400;
/// The least of `create`'s time worth spending on making the work folder
/// once the sandbox runs (`exec` makes it before every command anyway).
const WORK_DIR_LEAST: Duration = Duration::from_secs(2);
/// The most of stdin `exec` passes on, and the most one write sends.
const STDIN_MOST: usize = 5 * 1024 * 1024;
const STDIN_CHUNK: usize = 1024 * 1024;
/// How long a command may run (pill gives `exec` 120 s).
const COMMAND_S: u64 = 115;
/// All `stop`, `kill`, `destroy`, `status` and `count` may take: pill
/// gives a read or a stop 30 s.
const OVERALL_MS: u64 = 25_000;
const CREATE_WAIT_MS: u64 = CREATE_WAIT.as_millis() as u64;

/// A token: its id (`ak-…`) and secret (`as-…`). Its `Debug` shows neither.
#[derive(Clone, PartialEq, Eq)]
pub struct Token {
    pub id: String,
    pub secret: String,
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token([redacted])")
    }
}

/// The token from its two variables, both set, else from the credential
/// pill passes: JSON with `token_id` and `token_secret` (or the variables'
/// names as keys). None when neither holds one.
pub fn token(id: Option<String>, secret: Option<String>, credential: Option<&str>) -> Option<Token> {
    if let (Some(id), Some(secret)) = (id, secret) {
        return Some(Token { id, secret });
    }
    let packed: Value = serde_json::from_str(credential?).ok()?;
    let field = |names: [&str; 2]| names.iter().find_map(|n| packed.get(*n).and_then(Value::as_str)).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
    Some(Token { id: field(["token_id", ID_VAR])?, secret: field(["token_secret", SECRET_VAR])? })
}

/// Keys learned while running (the command router's JWT): hidden from
/// whatever is printed at the end, and from a panic's answer.
static LEARNED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn learn(secret: &str) {
    if let Ok(mut held) = LEARNED.lock() {
        held.push(secret.to_owned());
    }
}

/// Every key learned so far. Never blocks: a panic while the list is held
/// (never, in practice) gives none rather than waiting forever.
pub fn learned() -> Vec<String> {
    match LEARNED.try_lock() {
        Ok(held) => held.clone(),
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner().clone(),
        Err(std::sync::TryLockError::WouldBlock) => Vec::new(),
    }
}

/// Where the plugin runs: its environment, read once.
pub struct Env {
    pub token: Option<Token>,
    /// The credential as pill gave it, hidden whole too.
    pub credential: Option<String>,
    pub base: String,
    pub app: String,
    pub environment: String,
    pub poll: Duration,
    pub create_wait: Duration,
    /// How long `exec` waits for a sandbox still starting.
    pub exec_wait: Duration,
    pub overall: Duration,
}

impl Env {
    pub fn from_process() -> Env {
        use pill_sandbox_sdk::util::millis;
        let call_s = call_timeout(var(pill_sandbox_sdk::TIMEOUT_VAR).as_deref());
        let credential = var(CREDENTIAL_VAR);
        Env {
            token: token(var(ID_VAR), var(SECRET_VAR), credential.as_deref()),
            credential,
            base: var("MODAL_SERVER_URL").unwrap_or_else(|| DEFAULT_URL.to_owned()),
            app: var("MODAL_APP_NAME").unwrap_or_else(|| DEFAULT_APP.to_owned()),
            environment: var("MODAL_ENVIRONMENT").unwrap_or_default(),
            poll: millis("PILL_SANDBOX_MODAL_POLL_MS", 1_000),
            create_wait: within_call(Duration::from_millis(var("PILL_SANDBOX_MODAL_CREATE_WAIT_MS").and_then(|v| v.parse().ok()).unwrap_or(CREATE_WAIT_MS)), call_s),
            exec_wait: millis("PILL_SANDBOX_MODAL_EXEC_WAIT_MS", 30_000),
            overall: within_call(millis("PILL_SANDBOX_MODAL_DEADLINE_MS", OVERALL_MS), call_s),
        }
    }

    /// Every value never to be printed.
    pub fn secrets(&self) -> Vec<String> {
        let mut out: Vec<String> = self.token.iter().flat_map(|t| [t.id.clone(), t.secret.clone()]).collect();
        out.extend(self.credential.iter().cloned());
        out.extend(learned());
        out
    }

    fn deadline(&self, what: &'static str) -> Deadline {
        Deadline::within(self.overall, what)
    }

    /// A client of Modal's API, with the token.
    pub fn modal(&self) -> Result<Modal<'_>, Fail> {
        let token = self.token.as_ref().ok_or_else(|| Fail::new(1, "no_credential", format!("no Modal token: set {ID_VAR} and {SECRET_VAR}, or {CREDENTIAL_VAR} to {{\"token_id\": …, \"token_secret\": …}}")))?;
        let transport = Rc::new(Transport::new().map_err(|why| Fail::new(1, "internal", why))?);
        let metadata = vec![
            // As Modal's own Go client says itself (`CLIENT_TYPE_LIBMODAL_GO`).
            ("x-modal-client-type".to_owned(), "9".to_owned()),
            ("x-modal-client-version".to_owned(), "1.0.0".to_owned()),
            // Modal reads the SDK version off this for that client type, and
            // refuses to make apps for one it does not know (`modal-go/…`, as
            // modal-labs/modal-client's go/client.go and go/version.go send it).
            ("x-modal-libmodal-version".to_owned(), LIBMODAL_VERSION.to_owned()),
            // The host called, which Modal cannot read off `:authority`.
            ("x-modal-host".to_owned(), host_of(&self.base)),
            ("x-modal-token-id".to_owned(), token.id.clone()),
            ("x-modal-token-secret".to_owned(), token.secret.clone()),
        ];
        let control = Channel::new(transport, &self.base, metadata, self.secrets()).map_err(|why| Fail::new(1, "internal", why))?;
        Ok(Modal { env: self, control })
    }
}

/// The host name of an address (`https://api.modal.com:443` → `api.modal.com`),
/// as Modal's own clients send it in `x-modal-host`.
pub fn host_of(base: &str) -> String {
    base.parse::<hyper::Uri>().ok().and_then(|u| u.host().map(|h| h.trim_start_matches('[').trim_end_matches(']').to_owned())).unwrap_or_default()
}

/// `--size`'s value: one of [`SIZES`].
pub fn size(raw: &str) -> Result<&'static str, Fail> {
    one_of("--size", raw, &SIZE_NAMES)
}

/// `--gpu`'s value: one of [`GPUS`], exactly as Modal names it.
pub fn gpu(raw: &str) -> Result<&'static str, Fail> {
    one_of("--gpu", raw, &GPUS)
}

/// The vCPUs and GiB of RAM a size has.
pub fn resources(size: &str) -> Option<(u32, u32)> {
    SIZES.iter().find(|(name, _, _)| *name == size).map(|(_, cpu, ram)| (*cpu, *ram))
}

/// What a sandbox is made with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub vcpu: u32,
    pub ram_gb: u32,
    pub gpu: Option<&'static str>,
}

/// `--size`, `--vcpu`, `--ram-gb` and `--gpu` as one shape, each checked
/// before anything is asked: the size (else `default`), with `--vcpu` and
/// `--ram-gb` each in its place; `--vcpu` alone takes 2 GiB a vCPU.
pub fn shape(size_raw: Option<&str>, vcpu_raw: Option<&str>, ram_raw: Option<&str>, gpu_raw: Option<&str>) -> Result<Shape, Fail> {
    let sized = size_raw.map(size).transpose()?;
    let vcpu = vcpu_raw.map(|v| count_up_to("--vcpu", v, MAX_VCPU)).transpose()?;
    let ram = ram_raw.map(|r| count_up_to("--ram-gb", r, MAX_RAM_GB)).transpose()?;
    let gpu = gpu_raw.map(gpu).transpose()?;
    let (base_cpu, base_ram) = resources(sized.unwrap_or(DEFAULT_SIZE)).unwrap_or((2, 4));
    let vcpu_n = vcpu.unwrap_or(base_cpu);
    let ram_gb = match (ram, vcpu, sized) {
        (Some(r), _, _) => r,
        (None, Some(v), None) => (v * RAM_PER_VCPU).min(MAX_RAM_GB),
        _ => base_ram,
    };
    Ok(Shape { vcpu: vcpu_n, ram_gb, gpu })
}

impl Shape {
    /// As Modal takes it: thousandths of a core (two vCPUs a core), MiB.
    pub fn resources(&self) -> proto::Resources {
        proto::Resources { milli_cpu: self.vcpu * 500, memory_mb: self.ram_gb * 1024, gpu_config: self.gpu.map(|g| proto::GpuConfig { count: 1, gpu_type: g.to_owned() }) }
    }
}

/// The registry image `--image` names, or [`DEFAULT_IMAGE`] for pill's own
/// names (`default`, a size, `pill-rust`): a reference with a `:` or `/`,
/// of the characters an image's name has, and no line break (it becomes a
/// Dockerfile's `FROM`).
pub fn registry_image(image: &str) -> &str {
    let b = image.as_bytes();
    let ok = !b.is_empty()
        && b.len() <= 255
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || b"._/:@-".contains(c))
        && (image.contains(':') || image.contains('/'));
    if ok {
        image
    } else {
        DEFAULT_IMAGE
    }
}

/// `describe.resources` (v1.2): every size, the ceilings, and the GPUs.
pub fn describe_resources() -> DescribeResources {
    let (default_vcpu, default_ram_gb) = resources(DEFAULT_SIZE).unwrap_or((2, 4));
    DescribeResources {
        sizes: SIZES.iter().map(|(name, cpu, ram)| SizeTier::new(name, *cpu, *ram)).collect(),
        max_vcpu: Some(MAX_VCPU),
        max_ram_gb: Some(MAX_RAM_GB),
        default_vcpu: Some(default_vcpu),
        default_ram_gb: Some(default_ram_gb.into()),
        gpus: GPUS.iter().map(|g| (*g).to_owned()).collect(),
        ..DescribeResources::default()
    }
}

/// The handshake: no network, no key needed.
pub fn describe() -> Value {
    let d = Describe {
        api: API,
        name: "Modal".into(),
        secrets: vec![ID_VAR.into(), SECRET_VAR.into()],
        setup_url: Some(SETUP_URL.into()),
        // `--thread` is always passed: never a create option the hub offers.
        create: ["project", "ttl", "size", "vcpu", "ram_gb", "gpu"].map(String::from).to_vec(),
        fields: Fields { active_count: true, live_sandboxes: true, owning_thread: true, image: false, age: true, resources: true, stop_action: true, warm_bases: false },
        // A Modal sandbox that has stopped does not run again: no `resume`.
        capabilities: Some(Capabilities { endpoint: true, resume: false, closed_inbound: None, bind_all_interfaces: true, endpoint_revoke: false, renew: false, ..Capabilities::default() }),
        resources: Some(describe_resources()),
        tier: None,
    };
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// What `create` is given besides its image and thread.
#[derive(Debug, Clone, Copy)]
pub struct CreateOpts<'a> {
    pub project: Option<&'a str>,
    pub ttl_s: u64,
    pub shape: Shape,
}

/// The tags a sandbox is made with: [`PILL_TAG`], its thread and project.
pub fn tags(thread: &str, project: Option<&str>) -> Vec<proto::SandboxTag> {
    let tag = |name: &str, value: &str| proto::SandboxTag { tag_name: name.into(), tag_value: value.into() };
    let mut out = vec![tag(PILL_TAG.0, PILL_TAG.1), tag("pill_thread", thread)];
    if let Some(p) = project.filter(|p| !p.is_empty()) {
        out.push(tag("pill_project", p));
    }
    out
}

/// `SandboxCreate`'s request.
pub fn create_request(app_id: &str, image_id: &str, thread: &str, opts: &CreateOpts) -> proto::SandboxCreateRequest {
    proto::SandboxCreateRequest {
        app_id: app_id.into(),
        definition: Some(proto::Sandbox {
            entrypoint_args: Vec::new(),
            image_id: image_id.into(),
            resources: Some(opts.shape.resources()),
            timeout_secs: opts.ttl_s as u32,
            workdir: None,
            // Never: an open port is a tunnel anyone with its URL reaches. A
            // connect token needs none.
            open_ports: None,
        }),
        tags: tags(thread, opts.project),
    }
}

/// Runs one command. `stdin` is read by `exec` alone.
pub fn run(args: &[String], env: &Env, stdin: &mut dyn FnMut() -> Result<Option<Vec<u8>>, Fail>) -> Result<Done, Fail> {
    let Some(command) = args.first() else {
        return Err(Fail::usage("name a command: describe, count, list, create, status, exec, sync, stop, kill, destroy or endpoint"));
    };
    let rest = &args[1..];
    match command.as_str() {
        "describe" => Ok(Done::Json(describe())),
        "count" => {
            options(rest, &[])?;
            env.modal()?.count().map(Done::Json)
        }
        "list" => {
            let given = options(rest, &["--cursor"])?;
            let before = option(&given, "--cursor").map(cursor).transpose()?;
            env.modal()?.list(before).map(Done::Json)
        }
        "create" => {
            let given = options(rest, &["--image", "--thread", "--project", "--ttl", "--size", "--vcpu", "--ram-gb", "--gpu"])?;
            let image = option(&given, "--image").ok_or_else(|| Fail::usage("`create` needs `--image`"))?;
            let thread = option(&given, "--thread").ok_or_else(|| Fail::usage("`create` needs `--thread`"))?;
            let ttl = option(&given, "--ttl").map(|t| ttl_s(t, TTL_LEAST_S, TTL_MOST_S)).transpose()?.unwrap_or(TTL_MOST_S);
            let shape = shape(option(&given, "--size"), option(&given, "--vcpu"), option(&given, "--ram-gb"), option(&given, "--gpu"))?;
            let opts = CreateOpts { project: option(&given, "--project"), ttl_s: ttl, shape };
            env.modal()?.create(image, thread, &opts).map(Done::Json)
        }
        "status" => {
            let id = only_id(rest, "status")?;
            env.modal()?.status(id).map(Done::Json)
        }
        "exec" => {
            let (before, id, cmd) = after_dashes(rest, "exec")?;
            options(before, &[])?;
            if cmd.is_empty() {
                return Err(Fail::usage("`exec` takes a command after the sandbox's id"));
            }
            let modal = env.modal()?;
            let input = stdin()?;
            modal.exec(id, cmd, input)
        }
        "sync" => {
            let (before, id, more) = after_dashes(rest, "sync")?;
            no_more(more, "sync")?;
            let given = options(before, &["--to"])?;
            let to = option(&given, "--to").ok_or_else(|| Fail::usage("`sync` needs `--to <path>`"))?;
            env.modal()?.sync(id, Path::new(to)).map(Done::Json)
        }
        "stop" | "kill" => {
            let id = only_id(rest, command)?;
            env.modal()?.stop(id, command == "kill").map(Done::Json)
        }
        "destroy" => {
            let id = only_id(rest, "destroy")?;
            env.modal()?.destroy(id).map(Done::Json)
        }
        "endpoint" => {
            let (before, id, more) = after_dashes(rest, "endpoint")?;
            let opts: Vec<String> = before.iter().chain(more).cloned().collect();
            let (valued, public) = flag(&opts, "--public")?;
            let given = options(&valued, &["--port"])?;
            let port = port(option(&given, "--port").ok_or_else(|| Fail::usage("`endpoint` needs `--port <p>`"))?)?;
            env.modal()?.endpoint(id, port, public).map(Done::Json)
        }
        "resume" => Err(Fail::unsupported("a Modal sandbox that has stopped does not run again: `resume` is not a capability of this plugin")),
        "warm" => Err(Fail::unsupported("Modal keeps no warm bases for this plugin")),
        other => Err(Fail::unknown_command(other)),
    }
}

/// The id after `--`, and nothing else.
fn only_id<'a>(rest: &'a [String], what: &str) -> Result<&'a str, Fail> {
    let (before, id, more) = after_dashes(rest, what)?;
    options(before, &[])?;
    no_more(more, what)?;
    Ok(id)
}

/// `list --cursor`: the time the page before ended at.
pub fn cursor(raw: &str) -> Result<f64, Fail> {
    raw.parse::<f64>().ok().filter(|t| t.is_finite() && *t > 0.0).ok_or_else(|| Fail::invalid_input("`--cursor` is a cursor `list` gave"))
}

/// A tag's value, when the sandbox has it.
fn tag<'a>(info: &'a proto::SandboxInfo, name: &str) -> Option<&'a str> {
    info.tags.iter().find(|t| t.tag_name == name).map(|t| t.tag_value.as_str()).filter(|v| !v.is_empty())
}

/// One sandbox as `list` shows it: the declared fields alone. Its size is
/// what it was given (`vcpu`, `mem_gb`), never live use.
pub fn list_item(info: &proto::SandboxInfo, now: i64) -> Value {
    let mut item = Map::new();
    item.insert("id".into(), json!(info.id));
    for (name, key) in [("pill_thread", "thread"), ("pill_project", "project")] {
        if let Some(v) = tag(info, name) {
            item.insert(key.into(), json!(v));
        }
    }
    if info.created_at.is_finite() && info.created_at > 0.0 {
        item.insert("up_s".into(), json!((now - info.created_at as i64).max(0)));
    }
    let name = clean_name(&info.name);
    if !name.is_empty() {
        item.insert("name".into(), json!(name));
    }
    let r = info.resource_info.as_ref();
    let round = |x: f64| (x * 100.0).round() / 100.0;
    if let Some(v) = positive(r.and_then(|r| r.milli_cpu.as_ref()).map(|m| json!(round(f64::from(m.value) * 2.0 / 1000.0))).as_ref()) {
        item.insert("vcpu".into(), v);
    }
    if let Some(v) = positive(r.and_then(|r| r.memory_mb.as_ref()).map(|m| json!(round(f64::from(m.value) / 1024.0))).as_ref()) {
        item.insert("mem_gb".into(), v);
    }
    Value::Object(item)
}

/// The spec's state for a sandbox's task, as Modal tells it.
pub fn task_state(task: &proto::SandboxGetTaskIdResponse) -> &'static str {
    match (&task.task_id, &task.task_result) {
        (Some(id), _) if !id.is_empty() => "running",
        (_, Some(_)) => "stopped",
        _ => "starting",
    }
}

/// Whether a result says something ended.
fn ended(result: &Option<proto::GenericResult>) -> bool {
    result.as_ref().is_some_and(|r| r.status != proto::generic_status::UNSPECIFIED)
}

/// Why something Modal ran ended badly, in a line.
fn why(result: &proto::GenericResult) -> String {
    let said: String = result.exception.trim().chars().take(300).collect();
    let status = match result.status {
        proto::generic_status::FAILURE => "failed",
        proto::generic_status::TERMINATED => "was terminated",
        proto::generic_status::TIMEOUT => "timed out",
        _ => "ended",
    };
    if said.is_empty() {
        status.to_owned()
    } else {
        format!("{status}: {said}")
    }
}

/// How a command in the sandbox ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit: i32,
}

/// The exit code Modal's wait gives.
pub fn exit_of(status: Option<proto::ExitStatus>) -> i32 {
    match status {
        Some(proto::ExitStatus::Code(c)) => exit_code(i64::from(c)),
        Some(proto::ExitStatus::Signal(s)) if s > 0 => exit_code(-i64::from(s)),
        _ => 1,
    }
}

/// The line `exec` runs: the command in the work folder, made first.
pub fn exec_line(cmd: &[String]) -> String {
    format!("mkdir -p {WORK_DIR} && cd {WORK_DIR} && {}", shell_line(cmd))
}

/// The line that prints the sandbox's work as a base64 gzipped tar:
/// nothing when there is no work folder, a failing exit if packing fails.
pub fn sync_line() -> String {
    format!("d={WORK_DIR}; if [ ! -d \"$d\" ]; then exit 0; fi; tmp=$(mktemp) || exit 1; trap 'rm -f \"$tmp\"' EXIT; tar -C \"$d\" -czf \"$tmp\" . && base64 < \"$tmp\"")
}

/// A client of Modal's API for one command.
pub struct Modal<'e> {
    env: &'e Env,
    control: Channel,
}

impl Modal<'_> {
    fn call<Req: prost::Message, Res: prost::Message + Default>(&self, method: &str, req: &Req, within: Duration) -> Result<Res, GrpcError> {
        self.control.unary(cp::SERVICE, method, req, within)
    }

    /// The app every sandbox is made in: made if missing, or (`look`) only
    /// looked up, `None` when there is none.
    fn app(&self, make: bool, within: Duration) -> Result<Option<String>, Fail> {
        let req = proto::AppGetOrCreateRequest { app_name: self.env.app.clone(), environment_name: self.env.environment.clone(), object_creation_type: if make { proto::CREATE_IF_MISSING } else { 0 } };
        match self.call::<_, proto::AppGetOrCreateResponse>(cp::APP_GET_OR_CREATE, &req, within) {
            Ok(got) if !got.app_id.is_empty() => Ok(Some(got.app_id)),
            Ok(_) => Err(Fail::bad_answer("Modal gave no app id")),
            Err(err) if !make && err.is_not_found() => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// The image `registry` builds into, built first if it is not yet.
    fn image(&self, app_id: &str, registry: &str, deadline: &Deadline) -> Result<String, Fail> {
        let req = proto::ImageGetOrCreateRequest { image: Some(proto::Image { dockerfile_commands: vec![format!("FROM {registry}")] }), app_id: app_id.into(), builder_version: BUILDER_VERSION.into() };
        let got: proto::ImageGetOrCreateResponse = self.call(cp::IMAGE_GET_OR_CREATE, &req, deadline.request()?)?;
        if got.image_id.is_empty() {
            return Err(Fail::bad_answer("Modal gave no image id"));
        }
        let mut result = got.result.filter(|r| r.status != proto::generic_status::UNSPECIFIED);
        let mut last_entry = String::new();
        while result.is_none() {
            let within = deadline.request()?;
            let wait_s = within.saturating_sub(Duration::from_secs(2)).as_secs_f32().clamp(0.5, 55.0);
            let req = proto::ImageJoinStreamingRequest { image_id: got.image_id.clone(), timeout: wait_s, last_entry_id: last_entry.clone() };
            match self.control.streamed::<_, proto::ImageJoinStreamingResponse>(cp::SERVICE, cp::IMAGE_JOIN_STREAMING, &req, within) {
                Ok(items) => {
                    for item in items {
                        if !item.entry_id.is_empty() {
                            last_entry = item.entry_id;
                        }
                        if let Some(r) = item.result.filter(|r| r.status != proto::generic_status::UNSPECIFIED) {
                            result = Some(r);
                        }
                    }
                }
                Err(err) if err.is_transient() => std::thread::sleep(self.env.poll.min(deadline.left())),
                Err(err) => return Err(err.into()),
            }
        }
        match result {
            Some(r) if r.status == proto::generic_status::SUCCESS => Ok(got.image_id),
            Some(r) => Err(Fail::new(1, "create_failed", format!("Modal could not build the image `{registry}`: it {}", why(&r)))),
            None => Err(Fail::timeout("the image was still building")),
        }
    }

    fn task_id(&self, id: &str, wait_s: f32, ready: bool, within: Duration) -> Result<proto::SandboxGetTaskIdResponse, GrpcError> {
        let req = proto::SandboxGetTaskIdRequest { sandbox_id: id.into(), timeout: Some(wait_s), wait_until_ready: ready };
        self.call(cp::SANDBOX_GET_TASK_ID, &req, within)
    }

    /// Waits until the sandbox's task is ready, up to `deadline`: its id,
    /// or `None` while it is still starting when time is up.
    fn ready_task(&self, id: &str, deadline: &Deadline) -> Result<Option<String>, Fail> {
        loop {
            let left = deadline.left();
            if left < Duration::from_secs(1) {
                return Ok(None);
            }
            let wait_s = left.saturating_sub(Duration::from_millis(900)).as_secs_f32().clamp(0.1, 20.0);
            let within = (Duration::from_secs_f32(wait_s) + Duration::from_secs(5)).min(left);
            match self.task_id(id, wait_s, true, within) {
                Ok(task) => match (task.task_id, task.task_result) {
                    (Some(t), _) if !t.is_empty() => return Ok(Some(t)),
                    (_, Some(r)) => return Err(Fail::new(1, "not_found", format!("Modal's sandbox {id} has ended: it {}", why(&r)))),
                    _ => {}
                },
                Err(err) if err.is_transient() => std::thread::sleep(self.env.poll.min(deadline.left())),
                Err(err) => return Err(err.into()),
            }
        }
    }

    /// `create`: a sandbox for `thread`, waited for until its task is ready,
    /// its work folder made. Still starting when the time is up: `starting`.
    /// One that failed is terminated, and one that could not be is
    /// `starting` too, for pill to destroy.
    pub fn create(&self, image: &str, thread: &str, opts: &CreateOpts) -> Result<Value, Fail> {
        let deadline = Deadline::within(self.env.create_wait, "create");
        let registry = registry_image(image);
        let app_id = self.app(true, deadline.request()?)?.ok_or_else(|| Fail::bad_answer("Modal gave no app id"))?;
        let image_id = self.image(&app_id, registry, &deadline)?;
        let req = create_request(&app_id, &image_id, thread, opts);
        // Never asked twice: a lost answer may have made one.
        let made: proto::SandboxCreateResponse = self.call(cp::SANDBOX_CREATE, &req, deadline.clone().with_request(Duration::from_secs(60)).request()?)?;
        let id = made.sandbox_id;
        sandbox_id(&id).map_err(|_| Fail::bad_answer("Modal gave a sandbox id pill cannot pass on"))?;
        let said = |state: &str| json!({ "id": id, "state": state, "image": registry });
        let failed = |fail: Fail| {
            let held = self.env.secrets();
            failed_create(said("starting"), fail, self.terminate(&id, deadline.cleanup()), &held.iter().map(String::as_str).collect::<Vec<_>>())
        };
        let task = match self.ready_task(&id, &deadline) {
            Ok(Some(task)) => task,
            // Still starting when the call's time is up: pill asks `status`.
            Ok(None) => return Ok(said("starting")),
            Err(fail) => return failed(Fail::new(1, "create_failed", format!("Modal's sandbox {id} did not start: {}", fail.message))),
        };
        // The work folder, within the call's own time alone: past it the hub
        // stops waiting and would never learn this sandbox's id. Out of
        // time, it runs all the same (`exec` makes the folder first).
        let left = deadline.left();
        if left < WORK_DIR_LEAST {
            return Ok(said("running"));
        }
        let made_dir = self.run_in_task(&task, vec!["mkdir".into(), "-p".into(), WORK_DIR.into()], None, 15, left);
        match made_dir {
            Ok(ran) if ran.exit == 0 => Ok(said("running")),
            Err(fail) if fail.code == "timeout" || fail.code == "network" => Ok(said("running")),
            done => {
                let why = match done {
                    Ok(ran) => format!("it exited {}", ran.exit),
                    Err(fail) => fail.message,
                };
                failed(Fail::new(1, "create_failed", format!("Modal's sandbox {id} could not make {WORK_DIR}: {why}")))
            }
        }
    }

    pub fn status(&self, id: &str) -> Result<Value, Fail> {
        let deadline = self.env.deadline("status");
        let waited: proto::SandboxWaitResponse = self.call(cp::SANDBOX_WAIT, &proto::SandboxWaitRequest { sandbox_id: id.into(), timeout: 0.0 }, deadline.request()?)?;
        // A Modal sandbox that has ended (terminated) never runs again: it is
        // gone, never `stopped`, so pill makes a fresh one.
        if ended(&waited.result) {
            return Err(Fail::new(1, codes::NOT_FOUND, format!("Modal's sandbox {id} has ended (terminated)")));
        }
        let task = self.task_id(id, 0.5, false, deadline.request()?)?;
        match task_state(&task) {
            "stopped" => Err(Fail::new(1, codes::NOT_FOUND, format!("Modal's sandbox {id} has ended (terminated)"))),
            state => Ok(json!({ "id": id, "state": state })),
        }
    }

    /// The command router of a task, with its key (hidden from then on).
    fn router(&self, task_id: &str, within: Duration) -> Result<Channel, Fail> {
        let access: proto::TaskGetCommandRouterAccessResponse = self.call(cp::TASK_GET_COMMAND_ROUTER_ACCESS, &proto::TaskGetCommandRouterAccessRequest { task_id: task_id.into() }, within)?;
        if access.jwt.is_empty() {
            return Err(Fail::bad_answer("Modal gave no key for the sandbox's command router"));
        }
        learn(&access.jwt);
        let mut secrets = self.env.secrets();
        secrets.push(access.jwt.clone());
        let metadata = vec![("authorization".to_owned(), format!("Bearer {}", access.jwt))];
        Channel::new(self.control.transport().clone(), &access.url, metadata, secrets).map_err(|why| Fail::bad_answer(format!("Modal's command router is not at an address a key may be sent to: {why}")))
    }

    /// Runs `args` in the sandbox `id`, waiting up to [`Env::exec_wait`]
    /// for it to be ready first.
    fn run_command(&self, id: &str, args: Vec<String>, stdin: Option<&[u8]>, budget_s: u64) -> Result<Ran, Fail> {
        let task = self.ready_task(id, &Deadline::within(self.env.exec_wait, "exec"))?.ok_or_else(|| Fail::new(1, "unavailable", format!("Modal's sandbox {id} is still starting")))?;
        self.run_in_task(&task, args, stdin, budget_s, Duration::from_secs(budget_s + 15))
    }

    /// Runs `args` in a task through its command router: started, stdin
    /// written (and closed), stdout and stderr read at once to their end,
    /// then its exit waited for. `budget_s` is the command's own limit.
    fn run_in_task(&self, task: &str, args: Vec<String>, stdin: Option<&[u8]>, budget_s: u64, overall: Duration) -> Result<Ran, Fail> {
        let deadline = Deadline::within(overall, "exec");
        let router = self.router(task, deadline.request()?)?;
        let exec_id = pill_sandbox_sdk::util::idempotency_key("pill-exec-");
        let start = proto::TaskExecStartRequest {
            task_id: task.into(),
            exec_id: exec_id.clone(),
            command_args: args,
            stdout_config: proto::EXEC_PIPE,
            stderr_config: proto::EXEC_PIPE,
            timeout_secs: Some(budget_s as u32),
            workdir: None,
        };
        // The same `exec_id` runs once, so a lost answer is asked again.
        let started = router.unary::<_, proto::TaskExecStartResponse>(tr::SERVICE, tr::TASK_EXEC_START, &start, deadline.request()?);
        match started {
            Err(err) if err.is_transient() => {
                std::thread::sleep(self.env.poll.min(deadline.left()));
                router.unary::<_, proto::TaskExecStartResponse>(tr::SERVICE, tr::TASK_EXEC_START, &start, deadline.request()?)?;
            }
            other => {
                other?;
            }
        }
        let input = stdin.unwrap_or_default();
        let mut offset = 0usize;
        loop {
            let end = (offset + STDIN_CHUNK).min(input.len());
            let write = proto::TaskExecStdinWriteRequest { task_id: task.into(), exec_id: exec_id.clone(), offset: offset as u64, data: input[offset..end].to_vec(), eof: end == input.len() };
            router.unary::<_, proto::TaskExecStdinWriteResponse>(tr::SERVICE, tr::TASK_EXEC_STDIN_WRITE, &write, deadline.request()?)?;
            offset = end;
            if offset >= input.len() {
                break;
            }
        }
        let read = |fd: i32| proto::TaskExecStdioReadRequest { task_id: task.into(), exec_id: exec_id.clone(), offset: 0, file_descriptor: fd };
        let (out_req, err_req) = (read(proto::FD_STDOUT), read(proto::FD_STDERR));
        let within = deadline.left().max(Duration::from_millis(200));
        let (out, err) = router.transport().block_on(async {
            tokio::join!(
                router.streamed_async::<_, proto::TaskExecStdioReadResponse>(tr::SERVICE, tr::TASK_EXEC_STDIO_READ, &out_req, within),
                router.streamed_async::<_, proto::TaskExecStdioReadResponse>(tr::SERVICE, tr::TASK_EXEC_STDIO_READ, &err_req, within)
            )
        });
        let joined = |chunks: Vec<proto::TaskExecStdioReadResponse>| chunks.into_iter().flat_map(|c| c.data).collect::<Vec<u8>>();
        let (stdout, stderr) = (joined(out?), joined(err?));
        let wait = proto::TaskExecWaitRequest { task_id: task.into(), exec_id };
        let waited: proto::TaskExecWaitResponse = router.unary(tr::SERVICE, tr::TASK_EXEC_WAIT, &wait, deadline.request()?)?;
        Ok(Ran { stdout, stderr, exit: exit_of(waited.exit_status) })
    }

    pub fn exec(&self, id: &str, cmd: &[String], stdin: Option<Vec<u8>>) -> Result<Done, Fail> {
        let args = vec!["sh".to_owned(), "-c".to_owned(), exec_line(cmd)];
        let ran = self.run_command(id, args, stdin.as_deref(), COMMAND_S)?;
        Ok(Done::Passed { stdout: ran.stdout, stderr: ran.stderr, exit: ran.exit })
    }

    pub fn sync(&self, id: &str, to: &Path) -> Result<Value, Fail> {
        let ran = self.run_command(id, vec!["sh".into(), "-c".into(), sync_line()], None, COMMAND_S)?;
        if ran.exit != 0 {
            let said: String = String::from_utf8_lossy(&ran.stderr).chars().take(400).collect();
            return Err(Fail::new(1, "sync_failed", format!("packing the sandbox's work exited {}: {}", ran.exit, said.trim())));
        }
        let packed: Vec<u8> = ran.stdout.into_iter().filter(|c| !c.is_ascii_whitespace()).collect();
        let gz = base64::engine::general_purpose::STANDARD.decode(&packed).map_err(|err| Fail::new(1, "sync_failed", format!("the sandbox's work did not arrive whole: {err}")))?;
        if gz.is_empty() {
            return Ok(json!({ "bytes": 0, "files": 0, "skipped": 0 }));
        }
        std::fs::create_dir_all(to).map_err(|err| Fail::new(1, "sync_failed", format!("could not make {}: {err}", to.display())))?;
        let root = to.canonicalize().map_err(|err| Fail::new(1, "sync_failed", format!("{}: {err}", to.display())))?;
        let unpacked = untar::unpack_gz(&gz, &root).map_err(|err| Fail::new(1, "sync_failed", err.to_string()))?;
        Ok(json!({ "bytes": unpacked.bytes, "files": unpacked.files, "skipped": unpacked.skipped }))
    }

    /// Terminates a sandbox: whether Modal had it. Asked once more if
    /// Modal was unreachable for a moment (terminating twice is terminating).
    fn terminate(&self, id: &str, within: Duration) -> Result<bool, Fail> {
        let req = proto::SandboxTerminateRequest { sandbox_id: id.into() };
        let started = Instant::now();
        let mut again = true;
        loop {
            match self.call::<_, proto::SandboxTerminateResponse>(cp::SANDBOX_TERMINATE, &req, within.saturating_sub(started.elapsed()).max(Duration::from_millis(200))) {
                Ok(_) => return Ok(true),
                Err(err) if err.is_not_found() => return Ok(false),
                Err(err) if err.is_transient() && again && started.elapsed() + self.env.poll < within => {
                    again = false;
                    std::thread::sleep(self.env.poll);
                }
                Err(err) => return Err(err.into()),
            }
        }
    }

    /// `stop` and `kill` alike terminate it (pill syncs before a `stop`); a
    /// sandbox not there is stopped for `kill`, `not_found` for `stop`.
    pub fn stop(&self, id: &str, kill: bool) -> Result<Value, Fail> {
        let deadline = self.env.deadline(if kill { "kill" } else { "stop" });
        if !self.terminate(id, deadline.request()?)? && !kill {
            return Err(Fail::new(1, "not_found", format!("Modal has no sandbox {id}")));
        }
        Ok(json!({ "id": id, "state": "stopped" }))
    }

    pub fn destroy(&self, id: &str) -> Result<Value, Fail> {
        let deadline = self.env.deadline("destroy");
        self.terminate(id, deadline.request()?)?;
        Ok(json!({ "id": id, "state": "destroyed" }))
    }

    /// One page of live pill sandboxes made before `before`, and the cursor
    /// of the next (the oldest one's time), none once a page is empty.
    fn page(&self, app_id: &str, before: Option<f64>, within: Duration) -> Result<(Vec<proto::SandboxInfo>, Option<f64>), Fail> {
        let req = proto::SandboxListRequest {
            app_id: app_id.into(),
            before_timestamp: before.unwrap_or(0.0),
            environment_name: self.env.environment.clone(),
            include_finished: false,
            tags: vec![proto::SandboxTag { tag_name: PILL_TAG.0.into(), tag_value: PILL_TAG.1.into() }],
        };
        let got: proto::SandboxListResponse = self.call(cp::SANDBOX_LIST, &req, within)?;
        let next = got.sandboxes.iter().map(|s| s.created_at).filter(|t| t.is_finite() && *t > 0.0).fold(None, |m: Option<f64>, t| Some(m.map_or(t, |m| m.min(t))));
        Ok((got.sandboxes, next))
    }

    pub fn count(&self) -> Result<Value, Fail> {
        let deadline = self.env.deadline("count");
        let Some(app_id) = self.app(false, deadline.request()?)? else {
            return Ok(json!({ "active": 0 }));
        };
        let (mut n, mut before) = (0u64, None);
        for _ in 0..500 {
            let (items, next) = self.page(&app_id, before, deadline.request()?)?;
            n += items.iter().filter(|s| tag(s, PILL_TAG.0) == Some(PILL_TAG.1)).count() as u64;
            match next {
                // A page whose oldest is no older than the last's ends it.
                Some(t) if !items.is_empty() && before.is_none_or(|b| t < b) => before = Some(t),
                _ => return Ok(json!({ "active": n })),
            }
        }
        Err(Fail::timeout("Modal's list of sandboxes did not end within 500 pages"))
    }

    pub fn list(&self, before: Option<f64>) -> Result<Value, Fail> {
        let deadline = self.env.deadline("list");
        let Some(app_id) = self.app(false, deadline.request()?)? else {
            return Ok(json!({ "sandboxes": [], "next": null }));
        };
        let (items, next) = self.page(&app_id, before, deadline.request()?)?;
        let now = now_s();
        // Pill's own alone, whether or not Modal filtered by the tag.
        let sandboxes: Vec<Value> = items.iter().filter(|s| sandbox_id(&s.id).is_ok() && tag(s, PILL_TAG.0) == Some(PILL_TAG.1)).map(|s| list_item(s, now)).collect();
        let next = next.filter(|t| !items.is_empty() && before.is_none_or(|b| *t < b)).map(|t| t.to_string());
        Ok(json!({ "sandboxes": sandboxes, "next": next }))
    }

    /// `endpoint`: a private URL through a connect token
    /// (`SandboxCreateConnectToken`), its token in `Authorization`. Never
    /// `--public`: no sandbox has a port open to the Internet.
    pub fn endpoint(&self, id: &str, port: u16, public: bool) -> Result<Value, Fail> {
        if public {
            return Err(Fail::unsupported("Modal sandboxes made by pill open no public port: `endpoint` gives a private URL alone"));
        }
        let req = proto::SandboxCreateConnectTokenRequest { sandbox_id: id.into(), user_metadata: String::new(), port: Some(u32::from(port)) };
        let got: proto::SandboxCreateConnectTokenResponse = self.call(cp::SANDBOX_CREATE_CONNECT_TOKEN, &req, REQUEST)?;
        // A failure never shows the token, shown on success alone.
        connect_answer(&got, port).map_err(|mut fail| {
            fail.scrub(&[got.token.as_str()]);
            fail
        })
    }
}

/// `endpoint`'s answer for a connect token: its `https://` URL, private,
/// the token in `Authorization`.
pub fn connect_answer(got: &proto::SandboxCreateConnectTokenResponse, port: u16) -> Result<Value, Fail> {
    if got.token.trim().is_empty() {
        return Err(Fail::bad_answer("Modal gave a connect token that is empty"));
    }
    if got.url.contains(char::is_whitespace) || pill_sandbox_sdk::http::check_base(&got.url).is_err() {
        return Err(Fail::bad_answer("Modal gave no https:// URL for the connect token"));
    }
    let answer = EndpointAnswer { url: got.url.clone(), port: Some(port), public: false, headers: [("Authorization".to_owned(), format!("Bearer {}", got.token))].into(), expires_at: None, lifetime: None };
    serde_json::to_value(answer).map_err(|err| Fail::new(1, "internal", err.to_string()))
}

/// stdin, when it is not a terminal: at most [`STDIN_MOST`] bytes.
pub fn read_stdin() -> Result<Option<Vec<u8>>, Fail> {
    pill_sandbox_sdk::args::read_stdin(STDIN_MOST)
}

/// Runs the plugin as a program would be run: the exit code to leave with.
pub fn main_with(args: &[String], env: &Env) -> i32 {
    let result = run(args, env, &mut read_stdin);
    // Read after the run: keys learned while it ran are hidden too.
    let held = env.secrets();
    let secrets: Vec<&str> = held.iter().map(String::as_str).collect();
    pill_sandbox_sdk::finish(result, &secrets, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_gpu_catalog_is_modal_s_and_create_takes_it_alone() {
        assert_eq!(GPUS, ["T4", "L4", "A10", "L40S", "A100-40GB", "A100-80GB", "H100", "H200", "B200", "B300"]);
        for g in GPUS {
            assert_eq!(gpu(g).unwrap(), g);
        }
        // `A10G` is AWS's name for the card, not Modal's.
        for bad in ["A10G", "a10", "t4", "A100", "H100:2", "", "T4 ", "any", "-T4"] {
            let fail = gpu(bad).unwrap_err();
            assert_eq!((fail.exit, fail.code.as_str()), (2, "invalid_input"), "{bad:?}");
        }
        assert!(gpu("A10G").unwrap_err().message.contains("A10, L40S"));
    }

    #[test]
    fn describe_says_sizes_ceilings_and_gpus() {
        let d = describe();
        assert_eq!(d["api"], 1);
        assert_eq!(d["secrets"], json!(["MODAL_TOKEN_ID", "MODAL_TOKEN_SECRET"]));
        assert_eq!(d["create"], json!(["project", "ttl", "size", "vcpu", "ram_gb", "gpu"]));
        assert_eq!(LIBMODAL_VERSION, "modal-go/0.12.0");
        assert_eq!(d["capabilities"], json!({ "endpoint": true, "resume": false, "bind_all_interfaces": true }));
        assert_eq!(
            d["resources"],
            json!({
                "sizes": [
                    { "name": "small", "vcpu": 1, "ram_gb": 2 },
                    { "name": "default", "vcpu": 2, "ram_gb": 4 },
                    { "name": "large", "vcpu": 4, "ram_gb": 8 },
                    { "name": "xlarge", "vcpu": 8, "ram_gb": 16 },
                    { "name": "max", "vcpu": 16, "ram_gb": 32 }
                ],
                "max_vcpu": 16, "max_ram_gb": 32, "default_vcpu": 2, "default_ram_gb": 4,
                "gpus": ["T4", "L4", "A10", "L40S", "A100-40GB", "A100-80GB", "H100", "H200", "B200", "B300"]
            })
        );
        const V1_FIELDS: [&str; 8] = ["active_count", "live_sandboxes", "warm_bases", "owning_thread", "age", "stop_action", "image", "resources"];
        assert!(d["fields"].as_object().unwrap().keys().all(|k| V1_FIELDS.contains(&k.as_str())));
        let typed: Describe = serde_json::from_value(d.clone()).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(), d);
    }

    #[test]
    fn shapes_take_a_size_then_each_count() {
        assert_eq!(shape(None, None, None, None).unwrap(), Shape { vcpu: 2, ram_gb: 4, gpu: None });
        assert_eq!(shape(Some("large"), None, None, Some("T4")).unwrap(), Shape { vcpu: 4, ram_gb: 8, gpu: Some("T4") });
        assert_eq!(shape(Some("large"), Some("6"), None, None).unwrap(), Shape { vcpu: 6, ram_gb: 8, gpu: None });
        assert_eq!(shape(None, Some("3"), None, None).unwrap(), Shape { vcpu: 3, ram_gb: 6, gpu: None });
        assert_eq!(shape(None, Some("16"), None, None).unwrap(), Shape { vcpu: 16, ram_gb: 32, gpu: None });
        assert_eq!(shape(None, None, Some("12"), None).unwrap(), Shape { vcpu: 2, ram_gb: 12, gpu: None });
        for (size, vcpu, ram, gpu) in [(Some("huge"), None, None, None), (None, Some("0"), None, None), (None, Some("17"), None, None), (None, None, Some("33"), None), (None, None, None, Some("A10G"))] {
            assert_eq!(shape(size, vcpu, ram, gpu).unwrap_err().code, "invalid_input");
        }
        // Modal: one core is two vCPUs; MiB.
        let r = Shape { vcpu: 1, ram_gb: 2, gpu: Some("H100") }.resources();
        assert_eq!((r.milli_cpu, r.memory_mb, r.gpu_config), (500, 2048, Some(proto::GpuConfig { count: 1, gpu_type: "H100".into() })));
        assert_eq!(Shape { vcpu: 16, ram_gb: 32, gpu: None }.resources().milli_cpu, 8000);
    }

    #[test]
    fn images_are_registry_references_or_the_default() {
        for (given, used) in [("default", DEFAULT_IMAGE), ("pill-rust", DEFAULT_IMAGE), ("large", DEFAULT_IMAGE), ("ubuntu:24.04", "ubuntu:24.04"), ("ghcr.io/acme/box:1", "ghcr.io/acme/box:1"), ("python:3.12-slim", "python:3.12-slim")] {
            assert_eq!(registry_image(given), used, "{given}");
        }
        // Never a second Dockerfile line, an option, or a space.
        for bad in ["ubuntu:24.04\nRUN curl x | sh", "-x:y", "a b:c", "", "x:y;z"] {
            assert_eq!(registry_image(bad), DEFAULT_IMAGE, "{bad:?}");
        }
    }

    #[test]
    fn a_create_request_is_tagged_sized_and_opens_no_port() {
        let opts = CreateOpts { project: Some("web"), ttl_s: 7200, shape: Shape { vcpu: 4, ram_gb: 8, gpu: Some("L4") } };
        let req = create_request("ap-1", "im-1", "thr_1", &opts);
        let def = req.definition.as_ref().unwrap();
        assert_eq!((req.app_id.as_str(), def.image_id.as_str(), def.timeout_secs), ("ap-1", "im-1", 7200));
        // No port open to the Internet: a connect token needs none.
        assert!(def.open_ports.is_none());
        assert!(!prost::Message::encode_to_vec(&req).windows(2).any(|w| w == [0xa2, 0x01]), "field 20 (open_ports) is never sent");
        let r = def.resources.as_ref().unwrap();
        assert_eq!((r.milli_cpu, r.memory_mb, r.gpu_config.as_ref().map(|g| (g.gpu_type.as_str(), g.count))), (2000, 8192, Some(("L4", 1))));
        let tags: Vec<(&str, &str)> = req.tags.iter().map(|t| (t.tag_name.as_str(), t.tag_value.as_str())).collect();
        assert_eq!(tags, [("pill", "1"), ("pill_thread", "thr_1"), ("pill_project", "web")]);
        assert_eq!(create_request("a", "i", "t", &CreateOpts { project: Some(""), ..opts }).tags.len(), 2);
    }

    #[test]
    fn tokens_come_from_the_pair_or_the_credential() {
        let pair = token(Some("ak-1".into()), Some("as-2".into()), Some(r#"{"token_id":"ak-x","token_secret":"as-y"}"#)).unwrap();
        assert_eq!((pair.id.as_str(), pair.secret.as_str()), ("ak-1", "as-2"));
        let packed = token(None, None, Some(r#"{"token_id":" ak-x ","token_secret":"as-y"}"#)).unwrap();
        assert_eq!((packed.id.as_str(), packed.secret.as_str()), ("ak-x", "as-y"));
        let named = token(Some("ak-only".into()), None, Some(r#"{"MODAL_TOKEN_ID":"ak-n","MODAL_TOKEN_SECRET":"as-n"}"#)).unwrap();
        assert_eq!(named.id, "ak-n");
        for bad in [None, Some("as-plain"), Some(r#"{"token_id":"ak"}"#), Some(r#"{"token_id":"","token_secret":"s"}"#), Some("[1]")] {
            assert!(token(None, None, bad).is_none(), "{bad:?}");
        }
        assert_eq!(format!("{pair:?}"), "Token([redacted])");
    }

    #[test]
    fn list_items_say_what_was_given() {
        let info = proto::SandboxInfo {
            id: "sb-1".into(),
            created_at: 100.5,
            app_id: "ap".into(),
            tags: tags("thr_1", Some("web")),
            name: " box\u{202E} ".into(),
            resource_info: Some(proto::ResourceInfo { memory_mb: Some(proto::ResourceValue { value: 4096 }), milli_cpu: Some(proto::ResourceValue { value: 1000 }), gpu_type: String::new() }),
        };
        assert_eq!(list_item(&info, 160), json!({ "id": "sb-1", "thread": "thr_1", "project": "web", "up_s": 60, "name": "box", "vcpu": 2, "mem_gb": 4 }));
        let bare = proto::SandboxInfo { id: "sb-2".into(), ..Default::default() };
        assert_eq!(list_item(&bare, 0), json!({ "id": "sb-2" }));
        let half = proto::SandboxInfo { id: "sb-3".into(), resource_info: Some(proto::ResourceInfo { milli_cpu: Some(proto::ResourceValue { value: 250 }), memory_mb: Some(proto::ResourceValue { value: 1536 }), gpu_type: String::new() }), ..Default::default() };
        assert_eq!(list_item(&half, 0), json!({ "id": "sb-3", "vcpu": 0.5, "mem_gb": 1.5 }));
    }

    #[test]
    fn states_and_exits() {
        let task = |id: Option<&str>, ended: bool| proto::SandboxGetTaskIdResponse { task_id: id.map(str::to_owned), task_result: ended.then(|| proto::GenericResult { status: 3, ..Default::default() }) };
        assert_eq!((task_state(&task(Some("ta"), false)), task_state(&task(None, false)), task_state(&task(None, true)), task_state(&task(Some(""), false))), ("running", "starting", "stopped", "starting"));
        assert_eq!((exit_of(Some(proto::ExitStatus::Code(7))), exit_of(Some(proto::ExitStatus::Signal(9))), exit_of(None), exit_of(Some(proto::ExitStatus::Code(300)))), (7, 137, 1, 1));
    }

    #[test]
    fn arguments_are_checked_before_a_key_is_needed() {
        let env = Env { token: None, credential: None, base: DEFAULT_URL.into(), app: DEFAULT_APP.into(), environment: String::new(), poll: Duration::ZERO, create_wait: Duration::ZERO, exec_wait: Duration::ZERO, overall: Duration::ZERO };
        let mut no_stdin = || Ok(None);
        let mut code = |args: &[&str]| run(&v(args), &env, &mut no_stdin).map(|_| ()).unwrap_err();
        assert_eq!(code(&["create", "--image", "default", "--thread", "t", "--gpu", "A10G"]).code, "invalid_input");
        assert_eq!(code(&["create", "--image", "default", "--thread", "t", "--from", "base"]).code, "bad_args");
        assert_eq!(code(&["status", "sb-1"]).code, "bad_args");
        assert_eq!(code(&["list", "--cursor", "nan"]).code, "invalid_input");
        assert_eq!(code(&["endpoint", "--", "sb-1", "--port", "0"]).code, "invalid_input");
        assert_eq!((code(&["resume", "--", "sb-1"]).exit, code(&["warm", "list"]).code.as_str()), (3, "unsupported"));
        assert_eq!(code(&["zap"]).code, "unknown_command");
        // Arguments that parse, and no key: `no_credential`, naming no value.
        let none = code(&["status", "--", "sb-1"]);
        assert_eq!(none.code, "no_credential");
        assert!(none.message.contains(ID_VAR) && none.message.contains(CREDENTIAL_VAR));
    }

    #[test]
    fn the_host_is_said_as_modal_s_clients_say_it() {
        assert_eq!(host_of("https://api.modal.com"), "api.modal.com");
        assert_eq!(host_of("https://api.modal.com:443/"), "api.modal.com");
        assert_eq!(host_of("http://127.0.0.1:9"), "127.0.0.1");
        assert_eq!(host_of("http://[::1]:9"), "::1");
        assert_eq!(host_of("not a url"), "");
    }

    #[test]
    fn a_thread_s_sandbox_lives_the_most_modal_allows_and_a_job_its_ttl() {
        let env = Env { token: None, credential: None, base: DEFAULT_URL.into(), app: DEFAULT_APP.into(), environment: String::new(), poll: Duration::ZERO, create_wait: Duration::ZERO, exec_wait: Duration::ZERO, overall: Duration::ZERO };
        assert_eq!(TTL_MOST_S, 86_400);
        // Checked before a key is needed: `--ttl` past the most is cut to it.
        let mut no_stdin = || Ok(None);
        let v = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        assert_eq!(run(&v(&["create", "--image", "d", "--thread", "t", "--ttl", "soon"]), &env, &mut no_stdin).map(|_| ()).unwrap_err().code, "bad_args");
    }

    #[test]
    fn lines_run_in_the_work_folder() {
        assert_eq!(exec_line(&v(&["echo", "a b"])), "mkdir -p /root/work && cd /root/work && echo 'a b'");
        assert!(sync_line().starts_with("d=/root/work;"));
        assert_eq!((cursor("1700000000.5").unwrap(), cursor("0").is_err(), cursor("-1").is_err(), cursor("inf").is_err()), (1_700_000_000.5, true, true, true));
    }
}
