//! boxd (`boxd.sh`, hosted or self-hosted) as a pill sandbox provider.
//!
//! `pill-sandbox-boxd` speaks the Pill Sandbox Plugin API, v1 with the v1.1
//! thread-sandbox additions (`endpoint`, `resume`) and v1.2's resource
//! catalog (`docs/pill-sandbox-plugin-spec.md`): one command per call, one
//! JSON object on stdout, `{"error": {"code", "message"}}` with a non-zero
//! exit for anything that did not work.
//!
//! It speaks boxd's gRPC API (`boxd.api.v1.BoxdApi`) as gRPC-Web over
//! HTTP/1.1 ([`grpc`]), its messages encoded by hand ([`proto`]): no
//! `protoc`, no HTTP/2 stack, no OpenSSL. The `bxd_` key comes from
//! `BOXD_API_KEY` (or `PILL_SANDBOX_CREDENTIAL`), plain or as
//! `{"api_key": "bxd_...", "url": "https://boxd.example.com:9443"}` for a
//! self-hosted boxd; it is exchanged for a short JWT, kept between calls in a
//! file of this user's alone until shortly before it expires
//! ([`grpc::JwtCache`]), and both are hidden from every answer ([`held`]).
//!
//! A machine has nine states ([`STATUSES`]); `resume` wakes each sleeping
//! one the way it sleeps ([`wake_step`]): `hibernated` by `WakeVm`,
//! `suspended` by `ResumeVm`, `stopped` by `StartVm`.

pub mod grpc;
pub mod held;
pub mod net;
pub mod proto;

use base64::Engine;
use grpc::{frame, Boxd};
use pill_sandbox_sdk::args::{after_dashes, flag, no_more, one_of, option, options, ttl_s};
use pill_sandbox_sdk::deadline::{CREATE_WAIT, REQUEST, RESUME_WAIT};
use pill_sandbox_sdk::http::ApiError;
use pill_sandbox_sdk::protocol::{Capabilities, Describe, DescribeResources, EndpointAnswer, Fields, SizeTier, API};
use pill_sandbox_sdk::util::{clean_name, idempotency_key, now_s};
use pill_sandbox_sdk::{codes, failed_create, port, shell_line, untar, Deadline, Done, Fail};
use proto::Vm;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

/// The name the key is declared under.
pub const KEY_VAR: &str = "BOXD_API_KEY";
/// The name pill always gives the key.
pub const CREDENTIAL_VAR: &str = pill_sandbox_sdk::CREDENTIAL_VAR;
/// Where boxd is, unless the credential's `url` or `BOXD_URL` says.
pub const URL_VAR: &str = "BOXD_URL";
pub const DEFAULT_URL: &str = "https://boxd.sh:9443";
/// Where the account and its key are made.
pub const SETUP_URL: &str = "https://boxd.sh";
/// A machine's nine states, as boxd's `MachineStatus` names them.
pub const STATUSES: [&str; 9] = ["pending", "starting", "running", "suspended", "hibernated", "stopped", "failed", "destroyed", "migrating"];
/// The label every machine this plugin makes carries, and its thread's and
/// project's.
pub const PILL_LABEL: &str = "pill";
pub const THREAD_LABEL: &str = "pill.thread";
pub const PROJECT_LABEL: &str = "pill.project";
/// The work folder, as the shell says it: the user's home, whoever it is.
pub const WORK_DIR: &str = "\"${HOME:-/root}/work\"";
/// A named route's prefix: `pill-<port>.<machine>.<zone>`, never the
/// machine's own `<machine>.<zone>` (which Turnstile may guard).
pub const ROUTE_PREFIX: &str = "pill-";
/// boxd's size classes, smallest first: CPUs and GiB. boxd refuses any
/// other pair (`VmConfig`), so these are all `create --size` takes.
pub const SIZES: &[(&str, u32, u32); 3] = &[("small", 1, 4), ("default", 2, 8), ("medium", 4, 16)];
const SIZE_NAMES: [&str; 3] = [SIZES[0].0, SIZES[1].0, SIZES[2].0];
pub const DEFAULT_SIZE: &str = "default";
/// The exit code of a command stopped for running too long (as `timeout`).
pub const TIMED_OUT_EXIT: i32 = 124;
const TTL_LEAST_S: u64 = 600;
const TTL_MOST_S: u64 = 30 * 86_400;
const STDIN_MOST: usize = 5 * 1024 * 1024;
/// stdin goes in `ExecChunk`s of at most this.
const STDIN_PIECE: usize = 256 * 1024;
const COMMAND_MS: u64 = 115_000;
const OVERALL_MS: u64 = 25_000;
const CREATE_WAIT_MS: u64 = CREATE_WAIT.as_millis() as u64;
const RESUME_WAIT_MS: u64 = RESUME_WAIT.as_millis() as u64;

/// The account's key, and where boxd is.
#[derive(Clone, PartialEq, Eq)]
pub struct Creds {
    pub api_key: String,
    pub url: Option<String>,
}

impl std::fmt::Debug for Creds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Creds").field("api_key", &"[redacted]").field("url", &self.url).finish()
    }
}

fn bad_credential(why: &str) -> Fail {
    Fail::new(1, codes::NO_CREDENTIAL, format!("the boxd credential {why}: give the `bxd_` key itself, or {{\"api_key\": \"bxd_...\", \"url\": \"https://...\"}}"))
}

/// The credential pill gives: the key, or JSON holding it and a
/// self-hosted boxd's `url`. Nothing of it is ever said back in an error.
pub fn read_credential(raw: &str) -> Result<Creds, Fail> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(bad_credential("is empty"));
    }
    if !raw.starts_with('{') {
        return Ok(Creds { api_key: raw.to_owned(), url: None });
    }
    let v: Value = serde_json::from_str(raw).map_err(|_| bad_credential("is not JSON"))?;
    let api_key = v.get("api_key").and_then(Value::as_str).map(str::trim).filter(|k| !k.is_empty()).ok_or_else(|| bad_credential("has no `api_key`"))?;
    let url = match v.get("url") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::String(s)) => {
            let url = s.trim().trim_end_matches('/');
            pill_sandbox_sdk::http::check_base(url).map_err(|_| bad_credential("has a `url` that is not an https:// address"))?;
            Some(url.to_owned())
        }
        Some(_) => return Err(bad_credential("has a `url` that is not text")),
    };
    Ok(Creds { api_key: api_key.to_owned(), url })
}

/// Where the plugin runs: its environment, read once.
pub struct Env {
    pub credential: Option<String>,
    pub url: Option<String>,
    pub poll: Duration,
    pub create_wait: Duration,
    pub resume_wait: Duration,
    pub overall: Duration,
    pub command: Duration,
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
            url: var(URL_VAR),
            poll: millis("PILL_SANDBOX_BOXD_POLL_MS", 1_000),
            create_wait: wait("PILL_SANDBOX_BOXD_CREATE_WAIT_MS", CREATE_WAIT_MS, CREATE_WAIT_MS),
            resume_wait: wait("PILL_SANDBOX_BOXD_RESUME_WAIT_MS", RESUME_WAIT_MS, OVERALL_MS),
            overall: millis("PILL_SANDBOX_BOXD_DEADLINE_MS", OVERALL_MS),
            command: millis("PILL_SANDBOX_BOXD_COMMAND_MS", COMMAND_MS),
        }
    }
}

/// A command's client of boxd, the key read and held first.
pub struct Ctx<'a> {
    pub env: &'a Env,
    pub boxd: Boxd,
}

pub fn connect(env: &Env) -> Result<Ctx<'_>, Fail> {
    let raw = env.credential.as_deref().ok_or_else(|| Fail::new(1, codes::NO_CREDENTIAL, format!("no boxd key: set {KEY_VAR} (or {CREDENTIAL_VAR})")))?;
    held::hold(raw);
    let creds = read_credential(raw)?;
    held::hold(&creds.api_key);
    let base = creds.url.clone().or_else(|| env.url.clone()).unwrap_or_else(|| DEFAULT_URL.to_owned());
    let boxd = Boxd::new(&base, &creds.api_key).map_err(|why| Fail::new(1, codes::INTERNAL, why))?;
    Ok(Ctx { env, boxd })
}

/// The spec's state for one of boxd's.
pub fn spec_state(status: &str) -> &'static str {
    match status {
        "running" => "running",
        "pending" | "starting" | "migrating" => "starting",
        _ => "stopped",
    }
}

/// Whether a machine is active: on its way up, up, or moving.
pub fn active(status: &str) -> bool {
    matches!(status, "pending" | "starting" | "running" | "migrating")
}

/// What `resume` does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// It runs: done.
    Running,
    /// On its way up (or moving): look again.
    Wait,
    /// Asleep: wake it by this RPC.
    Ask(&'static str),
    /// It failed, or fell back asleep once woken.
    Failed,
    /// It is gone.
    Gone,
}

/// How long a machine woken may still read the sleep it was woken from
/// (a wake boxd carries out after answering it, as `StartVm` may).
pub const WAKE_GRACE: Duration = Duration::from_secs(15);

/// The step `resume` takes on seeing `status`: each sleeping state woken
/// its own way (`hibernated`: `WakeVm`, as `ResumeVm` refuses it;
/// `suspended`: `ResumeVm`; `stopped`: `StartVm`). `woke_from` is the state
/// it was asked to wake from, and `since` how long ago. Asleep again once
/// woken (another state, or the same one past [`WAKE_GRACE`]) is `Failed`,
/// never a second wake.
pub fn wake_step(status: &str, woke_from: Option<&str>, since: Duration) -> Wake {
    let sleeping = asleep(status);
    match (status, woke_from) {
        ("running", _) => Wake::Running,
        ("pending" | "starting" | "migrating", _) => Wake::Wait,
        ("failed", _) => Wake::Failed,
        ("destroyed", _) => Wake::Gone,
        ("suspended", None) => Wake::Ask("ResumeVm"),
        ("hibernated", None) => Wake::Ask("WakeVm"),
        ("stopped", None) => Wake::Ask("StartVm"),
        // The wake not seen yet: a moment, then it fell back.
        (_, Some(from)) if sleeping && from == status && since < WAKE_GRACE => Wake::Wait,
        (_, Some(_)) if sleeping => Wake::Failed,
        // A state boxd added later: look again until the call's time is up.
        _ => Wake::Wait,
    }
}

/// `create --size`'s value: one of [`SIZES`].
pub fn size(raw: &str) -> Result<&'static str, Fail> {
    one_of("--size", raw, &SIZE_NAMES)
}

pub fn resources(size: &str) -> Option<(u32, u32)> {
    SIZES.iter().find(|(n, _, _)| *n == size).map(|(_, c, r)| (*c, *r))
}

/// boxd's sizes as `describe.resources` says them (v1.2). CPU-only.
pub fn describe_resources() -> DescribeResources {
    let (default_vcpu, default_ram_gb) = resources(DEFAULT_SIZE).unwrap_or((2, 8));
    DescribeResources { sizes: SIZES.iter().map(|(n, c, r)| SizeTier::new(n, *c, *r)).collect(), default_vcpu: Some(default_vcpu), default_ram_gb: Some(default_ram_gb.into()), ..DescribeResources::default() }
}

/// The handshake: no network, no key needed.
pub fn describe() -> Value {
    let d = Describe {
        api: API,
        name: "boxd".into(),
        secrets: vec![KEY_VAR.into()],
        setup_url: Some(SETUP_URL.into()),
        create: ["project", "ttl", "isolated", "size"].map(String::from).to_vec(),
        fields: Fields { active_count: true, live_sandboxes: true, owning_thread: true, image: false, age: true, resources: true, stop_action: true, warm_bases: false },
        // No `endpoint`: boxd's routes have no private form, and a hub
        // that saw it would make a machine for a thread only to fail at
        // its endpoint. `endpoint --public` still works, asked directly.
        capabilities: Some(Capabilities { endpoint: false, resume: true, closed_inbound: None, bind_all_interfaces: false, endpoint_revoke: false, renew: false, ..Capabilities::default() }),
        resources: Some(describe_resources()),
        tier: None,
    };
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// A label's value as boxd takes one: no control characters, 256 at most.
fn label_value(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_control()).take(256).collect()
}

/// The labels a machine is made with.
pub fn labels(thread: &str, project: Option<&str>) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::from([(PILL_LABEL.to_owned(), "1".to_owned()), (THREAD_LABEL.to_owned(), label_value(thread))]);
    if let Some(project) = project.filter(|p| !p.is_empty()) {
        labels.insert(PROJECT_LABEL.to_owned(), label_value(project));
    }
    labels
}

/// A fresh machine name: `pill-` and ten hex digits.
pub fn machine_name() -> String {
    let key = idempotency_key("");
    format!("pill-{}", &key[..10])
}

/// One machine as `list` shows it: the declared fields alone.
pub fn list_item(vm: &Vm, now: i64) -> Value {
    let mut item = Map::new();
    item.insert("id".into(), json!(vm.vm_id));
    let name = clean_name(&vm.name);
    if !name.is_empty() {
        item.insert("name".into(), json!(name));
    }
    for (label, key) in [(THREAD_LABEL, "thread"), (PROJECT_LABEL, "project")] {
        if let Some(v) = vm.labels.get(label).filter(|v| !v.is_empty()) {
            item.insert(key.into(), json!(v));
        }
    }
    if vm.created_at > 0 {
        item.insert("up_s".into(), json!((now - vm.created_at).max(0)));
    }
    if vm.vcpu > 0 {
        item.insert("vcpu".into(), json!(vm.vcpu));
    }
    if vm.memory_bytes > 0 {
        let gb = (vm.memory_bytes as f64 / f64::from(1u32 << 30) * 100.0).round() / 100.0;
        item.insert("mem_gb".into(), if gb.fract() == 0.0 { json!(gb as u64) } else { json!(gb) });
    }
    Value::Object(item)
}

/// Runs one command. `stdin` is read by `exec` alone.
pub fn run(args: &[String], env: &Env, stdin: &mut dyn FnMut() -> Result<Option<Vec<u8>>, Fail>) -> Result<Done, Fail> {
    let Some(command) = args.first() else {
        return Err(Fail::usage("name a command: describe, count, list, create, status, exec, sync, stop, kill, destroy, endpoint or resume"));
    };
    let rest = &args[1..];
    match command.as_str() {
        "describe" => Ok(Done::Json(describe())),
        "warm" => Err(Fail::unsupported("boxd's snapshots are not offered as warm bases by this plugin (`warm_bases` is not declared)")),
        "count" => {
            options(rest, &[])?;
            count(&connect(env)?).map(Done::Json)
        }
        "list" => {
            let given = options(rest, &["--cursor"])?;
            list(&connect(env)?, option(&given, "--cursor")).map(Done::Json)
        }
        "create" => {
            // Every machine is made isolated: `--isolated` asks nothing more.
            let (valued, _isolated) = flag(rest, "--isolated")?;
            let given = options(&valued, &["--image", "--thread", "--project", "--ttl", "--size"])?;
            let image = option(&given, "--image").ok_or_else(|| Fail::usage("`create` needs `--image`"))?;
            let thread = option(&given, "--thread").ok_or_else(|| Fail::usage("`create` needs `--thread`"))?;
            let ttl = option(&given, "--ttl").map(|t| ttl_s(t, TTL_LEAST_S, TTL_MOST_S)).transpose()?;
            let asked = option(&given, "--size").map(size).transpose()?;
            let named = asked.or_else(|| SIZE_NAMES.iter().copied().find(|n| *n == image));
            create(&connect(env)?, thread, option(&given, "--project"), named, ttl).map(Done::Json)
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
            let ctx = connect(env)?;
            exec(&ctx, id, cmd, stdin()?)
        }
        "sync" => {
            let (before, id, more) = after_dashes(rest, "sync")?;
            no_more(more, "sync")?;
            let given = options(before, &["--to"])?;
            let to = option(&given, "--to").ok_or_else(|| Fail::usage("`sync` needs `--to <path>`"))?;
            sync(&connect(env)?, id, Path::new(to)).map(Done::Json)
        }
        "stop" => {
            let id = only_id(rest, "stop")?;
            stop(&connect(env)?, id).map(Done::Json)
        }
        "kill" => {
            let id = only_id(rest, "kill")?;
            kill(&connect(env)?, id).map(Done::Json)
        }
        "destroy" => {
            let id = only_id(rest, "destroy")?;
            destroy(&connect(env)?, id).map(|()| Done::Json(json!({ "id": id, "state": "destroyed" })))
        }
        "endpoint" => {
            let (before, id, more) = after_dashes(rest, "endpoint")?;
            let opts: Vec<String> = before.iter().chain(more).cloned().collect();
            let (valued, public) = flag(&opts, "--public")?;
            let given = options(&valued, &["--port"])?;
            let port = port(option(&given, "--port").ok_or_else(|| Fail::usage("`endpoint` needs `--port <p>`"))?)?;
            // Not declared (`capabilities.endpoint`): a private one is
            // `unsupported`, before anything is asked or any route made.
            if !public {
                return Err(Fail::unsupported("boxd's HTTPS routes take traffic from anyone who has the URL: this plugin gives no private endpoint (`--public` makes a dev preview)"));
            }
            endpoint(&connect(env)?, id, port, public).map(Done::Json)
        }
        "resume" => {
            let id = only_id(rest, "resume")?;
            resume(&connect(env)?, id).map(Done::Json)
        }
        other => Err(Fail::unknown_command(other)),
    }
}

fn only_id<'a>(rest: &'a [String], what: &str) -> Result<&'a str, Fail> {
    let (before, id, more) = after_dashes(rest, what)?;
    options(before, &[])?;
    no_more(more, what)?;
    Ok(id)
}

fn decoded<T>(got: Result<T, proto::WireError>, what: &str) -> Result<T, Fail> {
    got.map_err(|err| Fail::bad_answer(format!("boxd's answer to `{what}` is not one: {err}")))
}

fn get_vm(ctx: &Ctx, id: &str, within: Duration) -> Result<Vm, ApiError> {
    let bytes = ctx.boxd.unary("GetVm", proto::vm_request(id), within)?;
    Vm::decode(&bytes).map_err(|err| ApiError::Network { provider: &grpc::BOXD, why: format!("boxd's `GetVm` answer is not one: {err}") })
}

/// A refusal by gRPC status name (`not_found`, `failed_precondition`).
fn is(err: &ApiError, code: &str) -> bool {
    err.status().is_some() && err.code() == code
}

fn gone(err: &ApiError) -> bool {
    matches!(err.status(), Some(404 | 410))
}

fn pill_machines(ctx: &Ctx, within: Duration) -> Result<Vec<Vm>, Fail> {
    let bytes = ctx.boxd.unary("ListVms", proto::list_vms(&[PILL_LABEL]), within)?;
    decoded(proto::decode_vms(&bytes), "ListVms")
}

pub fn count(ctx: &Ctx) -> Result<Value, Fail> {
    let deadline = Deadline::within(ctx.env.overall, "count");
    let n = pill_machines(ctx, deadline.request()?)?.iter().filter(|vm| active(&vm.status)).count();
    Ok(json!({ "active": n }))
}

/// boxd lists every machine at once: a page asked for by a cursor is past
/// the end.
pub fn list(ctx: &Ctx, cursor: Option<&str>) -> Result<Value, Fail> {
    if cursor.is_some() {
        return Ok(json!({ "sandboxes": [], "next": null }));
    }
    let now = now_s();
    let sandboxes: Vec<Value> = pill_machines(ctx, REQUEST)?.iter().filter(|vm| active(&vm.status)).map(|vm| list_item(vm, now)).collect();
    Ok(json!({ "sandboxes": sandboxes, "next": null }))
}

/// What a failed `create` keeps of its time to destroy the machine it
/// made, so the cleanup ends before the hub's time does.
const CLEANUP: Duration = Duration::from_secs(10);

/// The time a cleanup may take: [`CLEANUP`], never past the end of the
/// whole call (`end`), half a second at least.
fn cleanup_time(end: std::time::Instant) -> Duration {
    end.saturating_duration_since(std::time::Instant::now()).clamp(Duration::from_millis(500), CLEANUP)
}
/// The work folder is made at `create` only with this much time left: with
/// less it is left to `exec`, which makes it before every command.
const WORK_DIR_LEAST: Duration = Duration::from_secs(5);

/// A machine `CreateVm` made: its id (or its name, when boxd gave no id
/// pill can use), and the status it was made in.
struct Made {
    id: String,
    name: String,
    status: String,
}

impl Made {
    /// What `DestroyVm` takes for it: its id, else its name.
    fn handle(&self) -> &str {
        if pill_sandbox_sdk::sandbox_id(&self.id).is_ok() {
            &self.id
        } else {
            &self.name
        }
    }
}

/// `create`'s answer for a machine that failed (`why`), by how its
/// `DestroyVm` ended: `why` once it is gone, else `starting` by `handle`,
/// which `DestroyVm` takes, for pill to destroy.
fn undone(handle: &str, image: &str, why: Fail, destroyed: Result<(), Fail>) -> Result<Value, Fail> {
    let held = [held::always(), held::on_failure()].concat();
    failed_create(json!({ "id": handle, "state": "starting", "image": image }), why, destroyed, &held.iter().map(String::as_str).collect::<Vec<_>>())
}

/// `create`, all of it (the key's exchange, `CreateVm` and its retries,
/// the wait to run, the work folder) within one deadline from its start,
/// less [`CLEANUP`]: a machine made is destroyed on any failure after, with
/// that time kept for it. One that could not be destroyed is `starting`, by
/// the id (or name) `DestroyVm` takes, for pill to destroy.
pub fn create(ctx: &Ctx, thread: &str, project: Option<&str>, size: Option<&'static str>, ttl_s: Option<u64>) -> Result<Value, Fail> {
    let end = std::time::Instant::now() + ctx.env.create_wait;
    let deadline = Deadline::within(ctx.env.create_wait.saturating_sub(CLEANUP).max(Duration::from_secs(1)), "create").with_request(Duration::from_secs(60));
    // `default` asks nothing: the org's own default size.
    let sizing = size.filter(|s| *s != DEFAULT_SIZE).and_then(resources).map(|(cpu, gb)| (cpu, u64::from(gb) << 30));
    let labels = labels(thread, project);
    let image = size.unwrap_or(DEFAULT_SIZE);
    let made = match make_vm(ctx, &labels, sizing, ttl_s, image, &deadline, end) {
        Ok(made) => made,
        Err(answer) => return answer,
    };
    match made_ready(ctx, &made, &deadline) {
        Ok(state) => Ok(json!({ "id": made.id, "state": state, "image": image })),
        Err(fail) => undone(made.handle(), image, fail, destroy_within(ctx, made.handle(), cleanup_time(end))),
    }
}

/// `CreateVm` under a fresh name; with no machine to go on with, `create`'s
/// own answer as the error. A name taken is tried once more, fresh.
/// An answer lost (none, or a gateway's: the machine may be made, see
/// [`Boxd::may_have_taken`]) is asked again under the same name, and that
/// name taken then is the machine the lost ask made: adopted when it is
/// pill's, for this thread, and `starting` by its name when it cannot be
/// looked at. A call with no answer is asked again twice at most, so a boxd
/// that keeps failing is told at once and the hub moves on. A machine that
/// may exist when this gives up is destroyed by its name, and `starting` by
/// it when that fails. One gap is left: a `CreateVm` that ran out of time
/// may still make its machine after `DestroyVm` said there is none, and that
/// machine is left to its time to live (`ttl_s`, which jobs send). To say
/// `starting` then would not close it: pill's own `status` and `destroy`
/// would be told the same a moment later.
fn make_vm(ctx: &Ctx, labels: &BTreeMap<String, String>, sizing: Option<(u32, u64)>, ttl_s: Option<u64>, image: &str, deadline: &Deadline, end: std::time::Instant) -> Result<Made, Result<Value, Fail>> {
    let mut name = machine_name();
    let mut fresh_left = 1;
    let mut lost = false;
    let mut retries_left = 2;
    // A machine a lost answer may have made: one `DestroyVm` by its name,
    // never retried (it may not exist, and boxd is failing already).
    let give_up = |name: &str, lost: bool, fail: Fail| {
        if !lost {
            return Err(fail);
        }
        let destroyed = match ctx.boxd.unary("DestroyVm", proto::vm_request(name), cleanup_time(end)) {
            Err(err) if !gone(&err) => Err(err.into()),
            _ => Ok(()),
        };
        undone(name, image, fail, destroyed)
    };
    loop {
        let within = deadline.request().map_err(|fail| give_up(&name, lost, fail))?;
        let asked = ctx.boxd.unary("CreateVm", proto::create_vm(&name, labels, true, sizing, ttl_s), within);
        lost |= asked.as_ref().is_err_and(ApiError::is_transient) && ctx.boxd.may_have_taken();
        match asked {
            Ok(bytes) => {
                let c = decoded(proto::Created::decode(&bytes), "CreateVm").map_err(|fail| give_up(&name, true, fail))?;
                let status = c.machine.as_ref().map(|m| m.status.clone()).filter(|s| !s.is_empty()).unwrap_or(c.status);
                return Ok(Made { id: c.vm_id, name, status });
            }
            Err(err) if is(&err, "already_exists") && lost => {
                let looked = deadline.request().and_then(|within| get_vm(ctx, &name, within).map_err(Fail::from));
                return match looked {
                    Ok(vm) if vm.labels.get(THREAD_LABEL) == labels.get(THREAD_LABEL) && vm.labels.contains_key(PILL_LABEL) => Ok(Made { id: vm.vm_id, name, status: vm.status }),
                    Ok(_) => Err(Err(Fail::new(1, codes::CREATE_FAILED, format!("boxd's machine name {name} was taken by a machine not made for this thread")))),
                    // There, and maybe well: pill asks its `status`, and
                    // destroys it should it never run.
                    Err(why) => {
                        // A stderr nobody reads any more is no reason to fail.
                        let _ = writeln!(std::io::stderr(), "warning: boxd's machine {name} was made and could not be looked at, and is said to be starting: {}", held::hidden(&why.message));
                        Err(Ok(json!({ "id": name, "state": "starting", "image": image })))
                    }
                };
            }
            Err(err) if is(&err, "already_exists") && fresh_left > 0 => {
                fresh_left -= 1;
                name = machine_name();
            }
            Err(err) if err.is_transient() && retries_left > 0 && deadline.left() > ctx.env.poll + Duration::from_millis(500) => {
                retries_left -= 1;
                std::thread::sleep(ctx.env.poll);
            }
            Err(err) if is(&err, "resource_exhausted") && !err.to_string().to_ascii_lowercase().contains("rate") => return Err(give_up(&name, lost, Fail::new(1, codes::CAPACITY_EXHAUSTED, err.to_string()))),
            Err(err) => return Err(give_up(&name, lost, err.into())),
        }
    }
}

/// Whether a failure may pass in a moment: no answer, a gateway's, or a
/// machine not taking commands yet.
fn passing(fail: &Fail) -> bool {
    matches!(fail.code.as_str(), "network" | "unavailable" | "http_502" | "http_503" | "http_504")
}

/// A machine just made, made ready: an id pill can pass on, running, and
/// (time allowing) its work folder, where `exec` runs and `sync` copies
/// back from. Its state: `running`, or `starting` when still on its way up
/// at the deadline. An `Exec` refused while the machine first reads running
/// is asked again in the time left (upstream `machines.ts::waitUntilReady`).
fn made_ready(ctx: &Ctx, made: &Made, deadline: &Deadline) -> Result<&'static str, Fail> {
    let id = made.id.as_str();
    if pill_sandbox_sdk::sandbox_id(id).is_err() {
        return Err(Fail::bad_answer("boxd made a machine and gave no id pill can pass on"));
    }
    let mut status = made.status.clone();
    while status != "running" {
        if matches!(status.as_str(), "failed" | "destroyed" | "stopped") {
            return Err(Fail::new(1, codes::CREATE_FAILED, format!("boxd's machine {id} did not start (it is {status})")));
        }
        if deadline.left() < ctx.env.poll + Duration::from_millis(200) {
            return Ok("starting");
        }
        std::thread::sleep(ctx.env.poll);
        match get_vm(ctx, id, deadline.request()?) {
            Ok(vm) => status = vm.status,
            Err(err) if err.is_transient() || err.status().is_some_and(|s| s >= 500 || s == 404) => {}
            Err(err) => return Err(err.into()),
        }
    }
    loop {
        let left = deadline.left();
        if left < WORK_DIR_LEAST {
            return Ok("running");
        }
        match run_line(ctx, id, &format!("mkdir -p {WORK_DIR}"), None, left.min(Duration::from_secs(30))) {
            Ok(ran) if ran.exit == Some(0) => return Ok("running"),
            Ok(ran) if ran.exit.is_none() => {}
            Ok(ran) => return Err(Fail::new(1, codes::CREATE_FAILED, format!("boxd's machine {id} could not make its work folder: it exited {}", ran.exit.unwrap_or(1)))),
            Err(fail) if passing(&fail) => {}
            Err(fail) => return Err(Fail::new(1, codes::CREATE_FAILED, format!("boxd's machine {id} could not make its work folder: {}", fail.message))),
        }
        std::thread::sleep(ctx.env.poll);
    }
}

pub fn status(ctx: &Ctx, id: &str) -> Result<Value, Fail> {
    let vm = get_vm(ctx, id, REQUEST)?;
    // A destroyed machine is gone, never `stopped`.
    if vm.status == "destroyed" {
        return Err(Fail::new(1, codes::NOT_FOUND, format!("boxd's machine {id} is destroyed")));
    }
    Ok(json!({ "id": id, "state": spec_state(&vm.status) }))
}

/// What a command did: its output, and its exit (`None` past its time).
#[derive(Debug, Default)]
pub struct Ran {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit: Option<i32>,
}

/// Runs `line` (boxd runs it with `/bin/sh -c`) on machine `id`: `Exec`,
/// half-duplex, every stdin chunk sent before the answer streams back.
/// The last chunk boxd sends carries the exit code. Past `budget` the call
/// is dropped, which boxd's agent answers by killing the command.
pub fn run_line(ctx: &Ctx, id: &str, line: &str, stdin: Option<&[u8]>, budget: Duration) -> Result<Ran, Fail> {
    let mut frames = vec![frame(&proto::exec_start(id, line))];
    for piece in stdin.unwrap_or_default().chunks(STDIN_PIECE) {
        frames.push(frame(&proto::exec_stdin(piece)));
    }
    let answer = ctx.boxd.call("Exec", frames, budget)?;
    let mut ran = Ran::default();
    let mut last = None;
    for message in &answer.messages {
        let chunk = decoded(proto::ExecChunk::decode(message), "Exec")?;
        if chunk.is_stderr {
            ran.stderr.extend(&chunk.data);
        } else {
            ran.stdout.extend(&chunk.data);
        }
        last = Some(chunk.exit_code);
    }
    if answer.timed_out {
        return Ok(ran);
    }
    ran.exit = Some(last.ok_or_else(|| Fail::bad_answer("boxd's `Exec` ended with no exit code"))?);
    Ok(ran)
}

/// The line `exec` runs: the command in the work folder, made first.
pub fn exec_line(cmd: &[String]) -> String {
    format!("mkdir -p {WORK_DIR} && cd {WORK_DIR} && {}", shell_line(cmd))
}

pub fn exec(ctx: &Ctx, id: &str, cmd: &[String], stdin: Option<Vec<u8>>) -> Result<Done, Fail> {
    let ran = run_line(ctx, id, &exec_line(cmd), stdin.as_deref(), ctx.env.command)?;
    // The sandbox's bytes as they are: binary output is never made UTF-8.
    let stdout = ran.stdout;
    let mut stderr = ran.stderr;
    let exit = match ran.exit {
        Some(code) => pill_sandbox_sdk::exit_code(i64::from(code)),
        None => {
            stderr.extend_from_slice(format!("\npill-sandbox-boxd: the command ran past {} s and was stopped\n", ctx.env.command.as_secs()).as_bytes());
            TIMED_OUT_EXIT
        }
    };
    Ok(Done::Passed { stdout, stderr, exit })
}

/// The shell line that prints the machine's work as a base64 gzipped tar.
pub fn sync_line() -> String {
    format!("d={WORK_DIR}; if [ ! -d \"$d\" ]; then exit 0; fi; tmp=$(mktemp) || exit 1; trap 'rm -f \"$tmp\"' EXIT; tar -C \"$d\" -czf \"$tmp\" . && base64 < \"$tmp\"")
}

pub fn sync(ctx: &Ctx, id: &str, to: &Path) -> Result<Value, Fail> {
    let ran = run_line(ctx, id, &sync_line(), None, ctx.env.command)?;
    let Some(code) = ran.exit else {
        return Err(Fail::new(1, codes::SYNC_FAILED, "packing the machine's work took too long"));
    };
    if code != 0 {
        // Secrets hidden before the cut, so none is left half shown.
        let said: String = held::hidden(&String::from_utf8_lossy(&ran.stderr)).chars().take(400).collect();
        return Err(Fail::new(1, codes::SYNC_FAILED, format!("packing the machine's work exited {code}: {}", said.trim())));
    }
    let packed: Vec<u8> = ran.stdout.into_iter().filter(|b| !b.is_ascii_whitespace()).collect();
    let gz = base64::engine::general_purpose::STANDARD.decode(&packed).map_err(|err| Fail::new(1, codes::SYNC_FAILED, format!("the machine's work did not arrive whole: {err}")))?;
    std::fs::create_dir_all(to).map_err(|err| Fail::new(1, codes::SYNC_FAILED, format!("could not make {}: {err}", to.display())))?;
    let root = to.canonicalize().map_err(|err| Fail::new(1, codes::SYNC_FAILED, format!("{}: {err}", to.display())))?;
    if gz.is_empty() {
        return Ok(json!({ "bytes": 0, "files": 0, "skipped": 0 }));
    }
    let unpacked = untar::unpack_gz(&gz, &root).map_err(|err| Fail::new(1, codes::SYNC_FAILED, err.to_string()))?;
    Ok(json!({ "bytes": unpacked.bytes, "files": unpacked.files, "skipped": unpacked.skipped }))
}

/// `stop`: the machine suspended (`SuspendVm`): its memory kept warm,
/// `resume` back in a moment. One already asleep (suspended, hibernated or
/// stopped) is stopped.
pub fn stop(ctx: &Ctx, id: &str) -> Result<Value, Fail> {
    let deadline = Deadline::within(ctx.env.overall, "stop");
    match ctx.boxd.unary("SuspendVm", proto::vm_request(id), deadline.request()?) {
        Ok(_) => {}
        Err(err) if is(&err, "failed_precondition") => {
            let now = get_vm(ctx, id, deadline.request()?)?;
            if !asleep(&now.status) {
                return Err(err.into());
            }
        }
        Err(err) => return Err(err.into()),
    }
    Ok(json!({ "id": id, "state": "stopped" }))
}

/// `kill`: the machine stopped now (`StopVm`): its memory and unsynced
/// work lost, its disk kept, so `resume` starts it again (`StartVm`). One
/// already asleep (suspended, hibernated or stopped) is stopped. Never
/// destroyed: a thread's `resume` after a kill then finds it.
pub fn kill(ctx: &Ctx, id: &str) -> Result<Value, Fail> {
    let deadline = Deadline::within(ctx.env.overall, "kill");
    match ctx.boxd.unary("StopVm", proto::vm_request(id), deadline.request()?) {
        Ok(_) => {}
        Err(err) if is(&err, "failed_precondition") => {
            let now = get_vm(ctx, id, deadline.request()?)?;
            if !asleep(&now.status) {
                return Err(err.into());
            }
        }
        Err(err) => return Err(err.into()),
    }
    Ok(json!({ "id": id, "state": "stopped" }))
}

/// A machine's states that hold no running work: `kill` and `stop` of one
/// is done already.
pub fn asleep(status: &str) -> bool {
    matches!(status, "suspended" | "hibernated" | "stopped")
}

/// `destroy`: the machine destroyed for good (`DestroyVm`), within the
/// call's time.
pub fn destroy(ctx: &Ctx, id: &str) -> Result<(), Fail> {
    destroy_within(ctx, id, ctx.env.overall)
}

/// The machine (by id or name) destroyed within `time`. One already gone
/// is what was asked.
fn destroy_within(ctx: &Ctx, id: &str, time: Duration) -> Result<(), Fail> {
    let deadline = Deadline::within(time, "destroy");
    loop {
        match ctx.boxd.unary("DestroyVm", proto::vm_request(id), deadline.request()?) {
            Ok(_) => return Ok(()),
            Err(err) if gone(&err) => return Ok(()),
            Err(err) if err.is_transient() && deadline.left() > ctx.env.poll + Duration::from_secs(1) => std::thread::sleep(ctx.env.poll),
            Err(err) => return Err(err.into()),
        }
    }
}

/// How often a wake boxd refuses (`failed_precondition`: a quota, the
/// plan, a machine in between) is asked again before `resume` gives up.
const WAKE_REFUSALS_MOST: u32 = 3;

/// `resume`: looks first (`GetVm`) and wakes the machine the way it sleeps
/// ([`wake_step`]), then waits for it to run, a poll between looks. Running
/// is running; one on its way up is waited for. Fallen back asleep, or
/// failed, it is `resume_failed`; a wake refused again and again, too,
/// with boxd's reason. Gone, `not_found` (pill then makes a fresh one).
/// Still waking when the call's time is up: `starting`.
pub fn resume(ctx: &Ctx, id: &str) -> Result<Value, Fail> {
    let deadline = Deadline::within(ctx.env.resume_wait, "resume");
    let mut woke: Option<(String, std::time::Instant)> = None;
    let mut refusals = 0u32;
    let mut waking = false;
    let mut wait = false;
    loop {
        let out_of_time = |waking: bool| {
            if waking {
                Ok(json!({ "id": id, "state": "starting" }))
            } else {
                Err(Fail::timeout(format!("`resume` did not finish within {} ms", ctx.env.resume_wait.as_millis())))
            }
        };
        if wait {
            if deadline.left() < ctx.env.poll + Duration::from_millis(200) {
                return out_of_time(waking);
            }
            std::thread::sleep(ctx.env.poll);
        }
        wait = true;
        let Ok(within) = deadline.request() else {
            return out_of_time(waking);
        };
        let vm = match get_vm(ctx, id, within) {
            Ok(vm) => vm,
            Err(err) if gone(&err) => return Err(err.into()),
            // A moment's trouble: look again.
            Err(err) if err.is_transient() || err.status().is_some_and(|s| s >= 500) => continue,
            Err(err) => return Err(err.into()),
        };
        let since = woke.as_ref().map(|(_, at)| at.elapsed()).unwrap_or_default();
        match wake_step(&vm.status, woke.as_ref().map(|(from, _)| from.as_str()), since) {
            Wake::Running => return Ok(json!({ "id": id, "state": "running" })),
            Wake::Wait => waking |= active(&vm.status) || woke.is_some(),
            Wake::Gone => return Err(Fail::new(1, codes::NOT_FOUND, format!("boxd's machine {id} is destroyed"))),
            Wake::Failed => return Err(Fail::new(1, codes::RESUME_FAILED, format!("boxd's machine {id} did not start again (it is {})", vm.status))),
            Wake::Ask(rpc) => {
                let Ok(within) = deadline.request() else {
                    return out_of_time(waking);
                };
                match ctx.boxd.unary(rpc, proto::vm_request(id), within) {
                    Ok(_) => {
                        woke = Some((vm.status, std::time::Instant::now()));
                        waking = true;
                        wait = false;
                    }
                    // Refused as it stands: look again after a poll, and
                    // ask again only a few times.
                    Err(err) if is(&err, "failed_precondition") => {
                        refusals += 1;
                        if refusals >= WAKE_REFUSALS_MOST {
                            return Err(Fail::new(1, codes::RESUME_FAILED, format!("boxd would not wake {id}: {err}")));
                        }
                    }
                    Err(err) if gone(&err) => return Err(err.into()),
                    Err(err) if err.is_transient() => {}
                    Err(err) => return Err(Fail::new(1, codes::RESUME_FAILED, format!("boxd could not wake {id}: {err}"))),
                }
            }
        }
    }
}

/// A route's full host, as boxd gives it or as it is made: letters,
/// digits, dots and dashes.
fn host(raw: &str) -> Option<String> {
    let h = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    (!h.is_empty() && h.contains('.') && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')).then_some(h)
}

/// `endpoint --public`: a machine's port on a named HTTPS route of its
/// own, `pill-<port>.<machine>.<zone>`, every ask within one call's time:
/// boxd's proxy ends TLS there and passes a WebSocket's upgrade through,
/// and Cloudflare's Turnstile, which may guard the machine's own
/// `<machine>.<zone>`, is not in the way. The route is made once and found
/// again after. boxd's routes take traffic from anyone who has the URL, so
/// there is no private endpoint: `capabilities.endpoint` is not declared,
/// and a private one is refused before this is reached (and here too).
pub fn endpoint(ctx: &Ctx, id: &str, port: u16, public: bool) -> Result<Value, Fail> {
    if !public {
        return Err(Fail::new(1, codes::NOT_PRIVATE, format!("boxd's HTTPS routes take traffic from anyone who has the URL: port {port} of {id} cannot be private")));
    }
    let deadline = Deadline::within(ctx.env.overall, "endpoint");
    let vm = get_vm(ctx, id, deadline.request()?)?;
    let name = format!("{ROUTE_PREFIX}{port}");
    let routes = |within: Duration| -> Result<Vec<proto::Proxy>, Fail> { decoded(proto::decode_proxies(&ctx.boxd.unary("ListProxies", proto::list_proxies(id), within)?), "ListProxies") };
    let mut found = routes(deadline.request()?)?.into_iter().find(|p| p.name == name);
    match &found {
        Some(p) if p.port == u32::from(port) || (p.port == 0 && p.effective_port == u32::from(port)) => {}
        Some(_) => {
            ctx.boxd.unary("SetProxyPort", proto::set_proxy_port(&name, id, port), deadline.request()?)?;
        }
        None => {
            match ctx.boxd.unary("CreateProxy", proto::create_proxy(&name, id, port), deadline.request()?) {
                Ok(_) => {}
                Err(err) if is(&err, "already_exists") => {}
                Err(err) => return Err(err.into()),
            }
            found = routes(deadline.request()?)?.into_iter().find(|p| p.name == name);
        }
    }
    let zone = host(&vm.access_domain).unwrap_or_else(|| "boxd.sh".to_owned());
    let domain = found.and_then(|p| host(&p.domain)).or_else(|| host(&format!("{name}.{}.{zone}", vm.name))).ok_or_else(|| Fail::bad_answer(format!("boxd gave no host for the route to port {port} of {id}")))?;
    let answer = EndpointAnswer { url: format!("https://{domain}"), port: Some(port), public: true, headers: BTreeMap::new(), expires_at: None, lifetime: None };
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

    #[test]
    fn kill_and_stop_of_a_sleeping_machine_are_done() {
        for status in ["suspended", "hibernated", "stopped"] {
            assert!(asleep(status), "{status}");
        }
        for status in ["running", "pending", "starting", "migrating", "failed", "destroyed"] {
            assert!(!asleep(status), "{status}");
        }
        // A killed machine is `stopped`: `resume` starts it (`StartVm`).
        assert_eq!(wake_step("stopped", None, Duration::ZERO), Wake::Ask("StartVm"));
    }

    #[test]
    fn every_one_of_the_nine_states_has_its_step() {
        // Not woken yet.
        let first: Vec<(&str, Wake)> = STATUSES.iter().map(|s| (*s, wake_step(s, None, Duration::ZERO))).collect();
        assert_eq!(
            first,
            [
                ("pending", Wake::Wait),
                ("starting", Wake::Wait),
                ("running", Wake::Running),
                ("suspended", Wake::Ask("ResumeVm")),
                ("hibernated", Wake::Ask("WakeVm")),
                ("stopped", Wake::Ask("StartVm")),
                ("failed", Wake::Failed),
                ("destroyed", Wake::Gone),
                ("migrating", Wake::Wait),
            ]
        );
        // `resume` never asked of a hibernated machine: boxd refuses it.
        assert_ne!(wake_step("hibernated", None, Duration::ZERO), Wake::Ask("ResumeVm"));
    }

    #[test]
    fn once_woken_a_machine_asleep_again_failed() {
        let secs = Duration::from_secs;
        // Its wake not seen yet: the same sleep, within the grace.
        assert_eq!(wake_step("stopped", Some("stopped"), secs(1)), Wake::Wait);
        assert_eq!(wake_step("hibernated", Some("hibernated"), secs(14)), Wake::Wait);
        assert_eq!(wake_step("hibernated", Some("hibernated"), WAKE_GRACE), Wake::Failed);
        // Asleep another way: it fell back at once.
        assert_eq!(wake_step("stopped", Some("suspended"), secs(1)), Wake::Failed);
        // On its way up, or up: never a second wake.
        assert_eq!(wake_step("starting", Some("stopped"), secs(60)), Wake::Wait);
        assert_eq!(wake_step("running", Some("stopped"), secs(60)), Wake::Running);
        assert_eq!(wake_step("failed", Some("stopped"), secs(1)), Wake::Failed);
        // A state boxd adds later: look again.
        assert_eq!(wake_step("resizing", None, Duration::ZERO), Wake::Wait);
    }

    #[test]
    fn states_map_to_the_spec_s() {
        let mapped: Vec<&str> = STATUSES.iter().map(|s| spec_state(s)).collect();
        assert_eq!(mapped, ["starting", "starting", "running", "stopped", "stopped", "stopped", "stopped", "stopped", "starting"]);
        let counted: Vec<bool> = STATUSES.iter().map(|s| active(s)).collect();
        assert_eq!(counted, [true, true, true, false, false, false, false, false, true]);
    }

    #[test]
    fn describe_declares_boxd_s_size_classes() {
        let d = describe();
        assert_eq!(
            d["resources"],
            json!({
                "sizes": [{ "name": "small", "vcpu": 1, "ram_gb": 4 }, { "name": "default", "vcpu": 2, "ram_gb": 8 }, { "name": "medium", "vcpu": 4, "ram_gb": 16 }],
                "default_vcpu": 2,
                "default_ram_gb": 8
            })
        );
        assert!(d["resources"].get("gpus").is_none());
        assert_eq!(d["create"], json!(["project", "ttl", "isolated", "size"]));
        // No private endpoint: not declared, so no hub makes a thread here.
        assert_eq!(d["capabilities"], json!({ "endpoint": false, "resume": true }));
        let typed: Describe = serde_json::from_value(d.clone()).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(), d);
        for bad in ["large", "xlarge", "LARGE", ""] {
            assert_eq!(size(bad).unwrap_err().code, "invalid_input", "{bad}");
        }
    }

    #[test]
    fn a_credential_is_the_key_or_json_with_a_self_hosted_url() {
        assert_eq!(read_credential("bxd_abc").unwrap(), Creds { api_key: "bxd_abc".into(), url: None });
        let c = read_credential(r#"{"api_key":"bxd_k","url":"https://boxd.example.com:9443/"}"#).unwrap();
        assert_eq!((c.api_key.as_str(), c.url.as_deref()), ("bxd_k", Some("https://boxd.example.com:9443")));
        assert_eq!(read_credential(r#"{"api_key":"bxd_k","url":""}"#).unwrap().url, None);
        for bad in ["", "{", r#"{"url":"https://x.y"}"#, r#"{"api_key":"bxd_k","url":"http://boxd.example.com"}"#, r#"{"api_key":"bxd_k","url":5}"#] {
            let fail = read_credential(bad).unwrap_err();
            assert_eq!(fail.code, "no_credential", "{bad}");
            assert!(!fail.message.contains("bxd_k"), "{bad}: {}", fail.message);
        }
        assert!(!format!("{:?}", read_credential("bxd_s3cr3t").unwrap()).contains("s3cr3t"));
    }

    #[test]
    fn labels_and_names() {
        let l = labels("thr_\u{7}1", Some("web"));
        assert_eq!(l, BTreeMap::from([("pill".into(), "1".into()), ("pill.project".into(), "web".into()), ("pill.thread".into(), "thr_1".into())]));
        assert!(!labels("t", Some("")).contains_key("pill.project"));
        assert_eq!(labels(&"x".repeat(300), None)["pill.thread"].len(), 256);
        let (a, b) = (machine_name(), machine_name());
        assert!(a != b && a.len() == 15 && a.starts_with("pill-") && a[5..].bytes().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn a_list_item_has_the_declared_fields_alone() {
        let vm = Vm { vm_id: "vm_1".into(), name: "pill-abc".into(), status: "running".into(), access_domain: "boxd.sh".into(), vcpu: 2, memory_bytes: 8 << 30, created_at: 60, labels: labels("thr_1", Some("web")) };
        assert_eq!(list_item(&vm, 120), json!({ "id": "vm_1", "name": "pill-abc", "thread": "thr_1", "project": "web", "up_s": 60, "vcpu": 2, "mem_gb": 8 }));
        assert_eq!(list_item(&Vm { vm_id: "v".into(), memory_bytes: 3 << 29, ..Vm::default() }, 0), json!({ "id": "v", "mem_gb": 1.5 }));
    }

    #[test]
    fn the_exec_line_runs_in_the_home_s_work_folder() {
        let cmd: Vec<String> = ["echo", "a b"].iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(exec_line(&cmd), "mkdir -p \"${HOME:-/root}/work\" && cd \"${HOME:-/root}/work\" && echo 'a b'");
        assert!(sync_line().starts_with("d=\"${HOME:-/root}/work\";"));
    }

    #[test]
    fn route_hosts_are_host_names() {
        assert_eq!(host("pill-80.m.boxd.sh."), Some("pill-80.m.boxd.sh".into()));
        assert_eq!(host("evil.com/x"), None);
        assert_eq!(host(""), None);
    }
}
