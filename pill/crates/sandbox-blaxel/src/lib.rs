//! Blaxel (`blaxel.ai`) as a pill sandbox provider.
//!
//! `pill-sandbox-blaxel` speaks the Pill Sandbox Plugin API, v1 with the
//! v1.1 `endpoint` and `resume`, v1.2's resource catalog and
//! header-authenticated endpoints and v1.4's `endpoint-revoke`
//! (`docs/pill-sandbox-plugin-spec.md`): one command per call, one JSON object on stdout, and
//! `{"error": {"code", "message"}}` with a non-zero exit for anything that
//! did not work.
//!
//! Its credential has several parts: an API key, the workspace it acts in,
//! and optionally a region. pill packs them into `PILL_SANDBOX_CREDENTIAL`
//! as `{"api_key", "workspace", "region"}`; `BL_API_KEY`, `BL_WORKSPACE`
//! and `BL_REGION` are read too. The key is never printed.
//!
//! How pill's commands map onto Blaxel:
//!
//! | pill | Blaxel |
//! | --- | --- |
//! | `create` | `POST /sandboxes` (base image, memory for the size, idle and `--ttl` expiry) |
//! | `status`, `list`, `count` | `GET /sandboxes/{name}`, `GET /sandboxes` (pill's alone) |
//! | `exec`, `sync` | the sandbox's Data Plane: `POST <metadata.url>/process`, its stdin, `GET .../wait`; its output written to private files and read raw (`GET /filesystem/...`) |
//! | `stop`, `kill` | `POST /sandboxes/{name}/archive`: its disk kept, no compute billed; where the workspace cannot archive, its standby waited for |
//! | `resume` | wakes it from standby, or `POST .../unarchive` and waits |
//! | `destroy` | `DELETE /sandboxes/{name}`, then again once it is `TERMINATED`, until it is gone (404) |
//! | `endpoint` | a private preview of the port and a preview token in `headers` |
//! | `endpoint-revoke` | pill's preview tokens deleted, then the preview itself (`DELETE .../previews/{name}`) |
//!
//! A sandbox idle for about 15 seconds goes to standby by itself (memory,
//! processes and files kept, woken by the next request in under a second,
//! no compute billed): `status` says `stopped` then. Warm bases are not
//! offered.
//!
//! A process's own output, as Blaxel's `/process` records it, is text (bytes
//! that are not UTF-8 replaced) and only its last 64 KiB; so `exec` sends
//! its command's stdout and stderr to files of its own under `/tmp` and
//! reads them back exactly.

pub mod api;
pub mod raw;

use api::{segment, ApiError, Client, Given, Method};
use base64::Engine;
use pill_sandbox_sdk::args::{after_dashes, flag, no_more, option, options};
use pill_sandbox_sdk::deadline::{CREATE_WAIT, REQUEST, RESUME_WAIT};
use pill_sandbox_sdk::protocol::{Capabilities, Describe, DescribeResources, EndpointAnswer, EndpointRevokeAnswer, Fields, SizeTier, API};
use pill_sandbox_sdk::util::now_s;
use pill_sandbox_sdk::{call_timeout, codes, epoch_s, exit_code, failed_create, port, sandbox_id, shell_line, untar, within_call, Deadline, Done, Fail};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::{Duration, Instant};

/// The names the credential's parts are declared under: several, so pill
/// packs them into `PILL_SANDBOX_CREDENTIAL` as one JSON object.
pub const KEY_VAR: &str = "BL_API_KEY";
pub const WORKSPACE_VAR: &str = "BL_WORKSPACE";
pub const REGION_VAR: &str = "BL_REGION";
pub const CREDENTIAL_VAR: &str = pill_sandbox_sdk::CREDENTIAL_VAR;
/// Where an account and its key are made.
pub const SETUP_URL: &str = "https://app.blaxel.ai";
/// The image every sandbox starts from.
pub const IMAGE: &str = "blaxel/base-image:latest";
/// The folder `exec` runs in and `sync` copies back.
pub const WORK_DIR: &str = "/blaxel/work";
/// Every sandbox pill makes is named with it and carries the `pill` label.
pub const NAME_PREFIX: &str = "pill-";
/// Ports Blaxel keeps for itself: never a preview's.
pub const RESERVED_PORTS: &[u16] = &[80, 443, 8080];

/// Blaxel's sizes as pill offers them, smallest first: each one's name,
/// vCPUs and GiB of RAM. Blaxel gives a sandbox one vCPU per 2 GiB of
/// memory (`spec.runtime.memory`), so its memory is its size. CPU-only.
pub const SIZES: &[(&str, u32, u32); 4] = &[("small", 1, 2), ("default", 2, 4), ("large", 4, 8), ("xlarge", 8, 16)];
const SIZE_NAMES: [&str; 4] = [SIZES[0].0, SIZES[1].0, SIZES[2].0, SIZES[3].0];
pub const DEFAULT_SIZE: &str = "default";
/// How long a sandbox may sit unused (in standby, or archived) before
/// Blaxel deletes it: a thread's sandbox (no `--ttl`) keeps its work 14
/// days, as boat.dev keeps a stopped sandbox's snapshot; a job's (with
/// `--ttl`) a day, besides its `--ttl` itself.
pub const THREAD_IDLE_EXPIRY: &str = "14d";
pub const JOB_IDLE_EXPIRY: &str = "24h";
/// The shortest and longest a `--ttl` may ask.
const TTL_LEAST_S: u64 = 600;
const TTL_MOST_S: u64 = 7 * 86_400;
/// How long reads of `ARCHIVED` after an unarchive are taken as stale.
const UNARCHIVE_GRACE: Duration = Duration::from_secs(10);
/// How often `resume` asks a sandbox Blaxel still says is in standby to wake.
const WAKE_AGAIN: Duration = Duration::from_secs(3);
/// How long a preview token lasts.
const PREVIEW_TOKEN_DAYS: i64 = 30;

const STDIN_MOST: usize = 5 * 1024 * 1024;
/// How long a command may run (pill gives `exec` 120 s).
const COMMAND_S: u64 = 115;
/// The longest one `wait` holds (Blaxel's own most is 119 s).
const WAIT_MOST_S: u64 = 110;
const OVERALL_MS: u64 = 25_000;
const CREATE_WAIT_MS: u64 = CREATE_WAIT.as_millis() as u64;
const RESUME_WAIT_MS: u64 = RESUME_WAIT.as_millis() as u64;
/// The most `stop` and `kill` take: pill gives them 30 s, less the SDK's
/// answer margin. Where the workspace cannot archive, Blaxel's standby
/// (15 to 22 s after the last request, as seen live) is waited for in it.
const STOP_WAIT_MS: u64 = 27_000;
pub const TIMED_OUT_EXIT: i32 = 124;

/// Blaxel's deployment statuses, as pill reads them.
const RUNNING: &[&str] = &["DEPLOYED"];
const STARTING: &[&str] = &["UPLOADING", "BUILDING", "BUILT", "DEPLOYING", "UNARCHIVING"];
const ARCHIVED: &[&str] = &["ARCHIVED", "ARCHIVING", "DEACTIVATED", "DEACTIVATING"];
/// Deleted, or being so: `not_found` to `status`, never in `list`.
const GONE: &[&str] = &["DELETING", "TERMINATED", "DELETED"];
/// Where `exec` writes a command's stdout and stderr (`<dir>/out`,
/// `<dir>/err`), one folder per command, removed once read.
pub const OUTPUT_DIR_PREFIX: &str = "/tmp/.pill-exec-";
const FAILED: &[&str] = &["FAILED"];

/// Where the plugin runs: its environment, read once.
pub struct Env {
    pub given: Given,
    pub base: String,
    pub poll: Duration,
    pub create_wait: Duration,
    pub resume_wait: Duration,
    /// How long `stop` and `kill` may take: [`STOP_WAIT_MS`].
    pub stop_wait: Duration,
    pub overall: Duration,
    /// How long a command may run: [`COMMAND_S`], or less where
    /// `PILL_SANDBOX_BLAXEL_COMMAND_S` says (a test's seam).
    pub command_s: u64,
}

impl Env {
    pub fn from_process() -> Env {
        use pill_sandbox_sdk::util::{millis, var};
        let call_s = call_timeout(var(pill_sandbox_sdk::TIMEOUT_VAR).as_deref());
        let wait = |name: &str, given: u64, not_given: u64| {
            let asked: Option<u64> = var(name).and_then(|v| v.parse().ok());
            within_call(Duration::from_millis(asked.unwrap_or(if call_s.is_some() { given } else { not_given })), call_s)
        };
        Env {
            given: Given { credential: var(CREDENTIAL_VAR), api_key: var(KEY_VAR), workspace: var(WORKSPACE_VAR), region: var(REGION_VAR) },
            base: var("BLAXEL_API_URL").unwrap_or_else(|| api::DEFAULT_URL.to_owned()),
            poll: millis("PILL_SANDBOX_BLAXEL_POLL_MS", 1_000),
            create_wait: wait("PILL_SANDBOX_BLAXEL_CREATE_WAIT_MS", CREATE_WAIT_MS, CREATE_WAIT_MS),
            resume_wait: wait("PILL_SANDBOX_BLAXEL_RESUME_WAIT_MS", RESUME_WAIT_MS, OVERALL_MS),
            stop_wait: wait("PILL_SANDBOX_BLAXEL_STOP_WAIT_MS", STOP_WAIT_MS, STOP_WAIT_MS),
            overall: within_call(millis("PILL_SANDBOX_BLAXEL_DEADLINE_MS", OVERALL_MS), call_s),
            command_s: var("PILL_SANDBOX_BLAXEL_COMMAND_S").and_then(|v| v.parse::<u64>().ok()).map(|s| s.clamp(1, COMMAND_S)).unwrap_or(COMMAND_S),
        }
    }

    /// The key, and every raw value that may hold it: never printed.
    pub fn secrets(&self) -> Vec<String> {
        let mut held = self.given.raw_secrets();
        if let Ok(cred) = api::credential(&self.given) {
            held.push(cred.api_key);
        }
        held
    }

    fn client(&self) -> Result<Client, Fail> {
        let cred = api::credential(&self.given)?;
        Client::new(&self.base, cred).map_err(|why| Fail::new(1, codes::INTERNAL, why))
    }

    fn deadline(&self, what: &'static str) -> Deadline {
        Deadline::within(self.overall, what)
    }

    fn held(&self) -> Vec<String> {
        self.secrets()
    }
}

/// `text` with every secret hidden first, then cut to `most` characters:
/// a cut never leaves part of a secret behind.
pub fn cut(text: &str, most: usize, secrets: &[String]) -> String {
    let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
    pill_sandbox_sdk::redact_secrets(text, &held).chars().take(most).collect()
}

/// `create --size`'s value: one of [`SIZES`].
pub fn size(raw: &str) -> Result<&'static str, Fail> {
    pill_sandbox_sdk::one_of("--size", raw, &SIZE_NAMES)
}

pub fn resources(size: &str) -> Option<(u32, u32)> {
    SIZES.iter().find(|(name, _, _)| *name == size).map(|(_, cpu, ram)| (*cpu, *ram))
}

pub fn describe_resources() -> DescribeResources {
    let (default_vcpu, default_ram_gb) = resources(DEFAULT_SIZE).unwrap_or((2, 4));
    DescribeResources {
        sizes: SIZES.iter().map(|(name, cpu, ram)| SizeTier::new(name, *cpu, *ram)).collect(),
        default_vcpu: Some(default_vcpu),
        default_ram_gb: Some(default_ram_gb.into()),
        ..DescribeResources::default()
    }
}

/// The handshake: no network, no key needed.
pub fn describe() -> Value {
    let d = Describe {
        api: API,
        name: "blaxel.ai".into(),
        secrets: vec![KEY_VAR.into(), WORKSPACE_VAR.into()],
        setup_url: Some(SETUP_URL.into()),
        create: ["project", "ttl", "size"].map(String::from).to_vec(),
        fields: Fields { active_count: true, live_sandboxes: true, owning_thread: true, image: false, age: true, resources: true, stop_action: true, warm_bases: false },
        capabilities: Some(Capabilities { endpoint: true, resume: true, closed_inbound: None, bind_all_interfaces: true, endpoint_revoke: true, renew: false, ..Capabilities::default() }),
        resources: Some(describe_resources()),
        tier: None,
    };
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// The spec's state for one of Blaxel's statuses.
pub fn spec_state(status: &str) -> &'static str {
    if RUNNING.contains(&status) {
        "running"
    } else if STARTING.contains(&status) {
        "starting"
    } else {
        "stopped"
    }
}

/// The spec's state of a sandbox: one Blaxel has put in standby (deployed,
/// no compute billed, woken by the next request) is `stopped`.
pub fn state_of(sandbox: &Value) -> &'static str {
    let status = status_of(sandbox);
    if RUNNING.contains(&status.as_str()) && in_standby(sandbox) {
        "stopped"
    } else {
        spec_state(&status)
    }
}

fn status_of(sandbox: &Value) -> String {
    sandbox.get("status").and_then(Value::as_str).unwrap_or("").to_ascii_uppercase()
}

fn metadata(sandbox: &Value) -> Option<&Value> {
    sandbox.get("metadata").filter(|m| m.is_object())
}

fn name_of(sandbox: &Value) -> Option<&str> {
    metadata(sandbox)?.get("name")?.as_str()
}

fn label<'a>(sandbox: &'a Value, key: &str) -> Option<&'a str> {
    metadata(sandbox)?.get("labels")?.get(key)?.as_str()
}

/// Whether pill made it: its name and its `pill` label.
fn pills(sandbox: &Value) -> bool {
    name_of(sandbox).is_some_and(|n| n.starts_with(NAME_PREFIX)) && label(sandbox, "pill").is_some()
}

/// A sandbox's name for `thread`, unique by `suffix`: lowercase letters,
/// digits and `-`, at most 49 characters.
pub fn sandbox_name(thread: &str, suffix: &str) -> String {
    let mut slug = String::new();
    for c in thread.chars().map(|c| c.to_ascii_lowercase()) {
        let kept = if c.is_ascii_alphanumeric() { c } else { '-' };
        if kept == '-' && (slug.is_empty() || slug.ends_with('-')) {
            continue;
        }
        slug.push(kept);
        if slug.len() >= 49 - NAME_PREFIX.len() - 1 - suffix.len() {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        format!("{NAME_PREFIX}{suffix}")
    } else {
        format!("{NAME_PREFIX}{slug}-{suffix}")
    }
}

/// A label's value: letters, digits, `-`, `_` and `.`, at most 63.
fn label_value(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).take(63).collect()
}

/// The body `create` sends.
pub fn create_body(name: &str, thread: &str, project: Option<&str>, size: &str, ttl_s: Option<u64>, region: Option<&str>) -> Value {
    let (_, ram) = resources(size).or_else(|| resources(DEFAULT_SIZE)).unwrap_or((2, 4));
    let mut labels = Map::new();
    labels.insert("pill".into(), json!("true"));
    labels.insert("pill-thread".into(), json!(label_value(thread)));
    if let Some(p) = project.map(label_value).filter(|p| !p.is_empty()) {
        labels.insert("pill-project".into(), json!(p));
    }
    let expiry = match ttl_s {
        Some(ttl) => vec![json!({ "type": "ttl-idle", "value": JOB_IDLE_EXPIRY, "action": "delete" }), json!({ "type": "ttl-max-age", "value": format!("{ttl}s"), "action": "delete" })],
        None => vec![json!({ "type": "ttl-idle", "value": THREAD_IDLE_EXPIRY, "action": "delete" })],
    };
    let mut spec = json!({
        "enabled": true,
        "runtime": { "image": IMAGE, "memory": ram * 1024, "diskPercent": 80 },
        "lifecycle": { "expirationPolicies": expiry },
    });
    if let Some(region) = region {
        spec["region"] = json!(region);
    }
    json!({ "metadata": { "name": name, "labels": labels }, "spec": spec })
}

/// One sandbox as `list` shows it: the declared fields alone.
pub fn list_item(sandbox: &Value, now: i64) -> Option<Value> {
    let id = name_of(sandbox)?;
    sandbox_id(id).ok()?;
    let mut item = Map::new();
    item.insert("id".into(), json!(id));
    for (key, shown) in [("pill-thread", "thread"), ("pill-project", "project")] {
        if let Some(v) = label(sandbox, key).filter(|v| !v.is_empty()) {
            item.insert(shown.into(), json!(v));
        }
    }
    if let Some(created) = metadata(sandbox).and_then(|m| m.get("createdAt")).and_then(epoch_s) {
        item.insert("up_s".into(), json!((now - created).max(0)));
    }
    if let Some(mib) = sandbox.get("spec").and_then(|s| s.get("runtime")).and_then(|r| r.get("memory")).and_then(Value::as_u64).filter(|m| *m > 0) {
        item.insert("vcpu".into(), json!((mib / 2048).max(1)));
        let gb = mib as f64 / 1024.0;
        item.insert("mem_gb".into(), if gb.fract() == 0.0 { json!(gb as u64) } else { json!(gb) });
    }
    Some(Value::Object(item))
}

/// Runs one command. `stdin` is read by `exec` alone.
pub fn run(args: &[String], env: &Env, stdin: &mut dyn FnMut() -> Result<Option<Vec<u8>>, Fail>) -> Result<Done, Fail> {
    let Some(command) = args.first() else {
        return Err(Fail::usage("name a command: describe, count, list, create, status, exec, sync, stop, kill, destroy, endpoint, endpoint-revoke or resume"));
    };
    let rest = &args[1..];
    match command.as_str() {
        "describe" => Ok(Done::Json(describe())),
        "warm" => Err(Fail::unsupported("blaxel.ai keeps no warm bases for pill")),
        "endpoint" | "endpoint-revoke" => {
            let (before, id, more) = after_dashes(rest, command)?;
            let opts: Vec<String> = before.iter().chain(more).cloned().collect();
            let (valued, public) = flag(&opts, "--public")?;
            let given = options(&valued, &["--port"])?;
            let port = port(option(&given, "--port").ok_or_else(|| Fail::usage(format!("`{command}` needs `--port <p>`")))?)?;
            if RESERVED_PORTS.contains(&port) {
                return Err(Fail::invalid_input(format!("port {port} is Blaxel's own (80, 443 and 8080 are): serve on another port")));
            }
            if command == "endpoint-revoke" {
                return endpoint_revoke(&env.client()?, env, id, port, public).map(Done::Json);
            }
            endpoint(&env.client()?, env, id, port, public).map(Done::Json)
        }
        "resume" => {
            let (before, id, more) = after_dashes(rest, "resume")?;
            options(before, &[])?;
            no_more(more, "resume")?;
            resume(&env.client()?, env, id).map(Done::Json)
        }
        "count" => {
            options(rest, &[])?;
            count(&env.client()?, env).map(Done::Json)
        }
        "list" => {
            let given = options(rest, &["--cursor"])?;
            list(&env.client()?, option(&given, "--cursor")).map(Done::Json)
        }
        "create" => {
            let given = options(rest, &["--image", "--thread", "--project", "--ttl", "--size"])?;
            let image = option(&given, "--image").ok_or_else(|| Fail::usage("`create` needs `--image`"))?;
            let thread = option(&given, "--thread").ok_or_else(|| Fail::usage("`create` needs `--thread`"))?;
            let ttl = option(&given, "--ttl").map(|t| pill_sandbox_sdk::args::ttl_s(t, TTL_LEAST_S, TTL_MOST_S)).transpose()?;
            let size = match option(&given, "--size") {
                Some(s) => size(s)?,
                None => SIZE_NAMES.iter().copied().find(|s| *s == image).unwrap_or(DEFAULT_SIZE),
            };
            create(&env.client()?, env, thread, option(&given, "--project"), size, ttl).map(Done::Json)
        }
        "status" => {
            let (before, id, more) = after_dashes(rest, "status")?;
            options(before, &[])?;
            no_more(more, "status")?;
            status(&env.client()?, id).map(Done::Json)
        }
        "exec" => {
            let (before, id, cmd) = after_dashes(rest, "exec")?;
            options(before, &[])?;
            if cmd.is_empty() {
                return Err(Fail::usage("`exec` takes a command after the sandbox's id"));
            }
            let client = env.client()?;
            let input = stdin()?;
            exec(&client, env, id, cmd, input)
        }
        "sync" => {
            let (before, id, more) = after_dashes(rest, "sync")?;
            no_more(more, "sync")?;
            let given = options(before, &["--to"])?;
            let to = option(&given, "--to").ok_or_else(|| Fail::usage("`sync` needs `--to <path>`"))?;
            sync(&env.client()?, env, id, Path::new(to)).map(Done::Json)
        }
        "stop" | "kill" => {
            let (before, id, more) = after_dashes(rest, command)?;
            options(before, &[])?;
            no_more(more, command)?;
            stop(&env.client()?, env, id, command == "kill").map(Done::Json)
        }
        "destroy" => {
            let (before, id, more) = after_dashes(rest, "destroy")?;
            options(before, &[])?;
            no_more(more, "destroy")?;
            destroy(&env.client()?, env, id).map(Done::Json)
        }
        other => Err(Fail::unknown_command(other)),
    }
}

fn sandbox_path(id: &str) -> String {
    format!("/sandboxes/{}", segment(id))
}

fn gone(err: &ApiError) -> bool {
    matches!(err.status(), Some(404 | 410))
}

fn get(c: &Client, id: &str, within: Duration) -> Result<Value, ApiError> {
    c.call(Method::GET, &sandbox_path(id), None, within)
}

/// One page of pill's sandboxes, and the cursor of the next. Blaxel's
/// paginated listing (`{data, meta}`), or a bare list from an older one.
fn page(c: &Client, cursor: Option<&str>, within: Duration) -> Result<(Vec<Value>, Option<String>), Fail> {
    let mut path = "/sandboxes?limit=200".to_owned();
    if let Some(cursor) = cursor {
        path.push_str("&cursor=");
        path.push_str(&api::query(cursor));
    }
    let got = c.call(Method::GET, &path, None, within).map_err(api::fail)?;
    let (items, meta) = match &got {
        Value::Array(items) => (items, None),
        v => match v.get("data") {
            Some(Value::Array(items)) => (items, v.get("meta")),
            _ => return Err(Fail::bad_answer("blaxel.ai's list of sandboxes is not a list")),
        },
    };
    let more = meta.and_then(|m| m.get("hasMore")).and_then(Value::as_bool).unwrap_or(false);
    let next = meta.and_then(|m| m.get("nextCursor")).and_then(Value::as_str).filter(|c| more && !c.is_empty()).map(str::to_owned);
    Ok((items.iter().filter(|s| pills(s)).cloned().collect(), next))
}

pub fn count(c: &Client, env: &Env) -> Result<Value, Fail> {
    let deadline = env.deadline("count");
    let (mut n, mut cursor) = (0u64, None::<String>);
    for _ in 0..500 {
        let (items, next) = page(c, cursor.as_deref(), deadline.request()?)?;
        n += items.iter().filter(|s| matches!(state_of(s), "running" | "starting")).count() as u64;
        match next {
            Some(next) if Some(&next) != cursor.as_ref() => cursor = Some(next),
            _ => return Ok(json!({ "active": n })),
        }
    }
    Err(Fail::timeout("blaxel.ai's list of sandboxes did not end within 500 pages"))
}

/// Every sandbox pill made that is not deleted: archived and failed ones
/// too, so none is left unseen.
pub fn list(c: &Client, cursor: Option<&str>) -> Result<Value, Fail> {
    let (items, next) = page(c, cursor, REQUEST)?;
    let now = now_s();
    let sandboxes: Vec<Value> = items.iter().filter(|s| !GONE.contains(&status_of(s).as_str())).filter_map(|s| list_item(s, now)).collect();
    Ok(json!({ "sandboxes": sandboxes, "next": next }))
}

/// A sandbox Blaxel is deleting or has deleted: `not_found`, as one it
/// no longer has at all (its record stays readable a while after).
fn deleted(id: &str, state: &str) -> Fail {
    Fail::new(1, codes::NOT_FOUND, format!("blaxel.ai's sandbox {id} is deleted (it is {state})"))
}

pub fn status(c: &Client, id: &str) -> Result<Value, Fail> {
    let got = get(c, id, REQUEST).map_err(api::fail)?;
    let state = status_of(&got);
    if GONE.contains(&state.as_str()) {
        return Err(deleted(id, &state));
    }
    Ok(json!({ "id": id, "state": state_of(&got) }))
}

/// Why a sandbox failed, from its recorded errors.
fn why_failed(sandbox: &Value, secrets: &[String]) -> String {
    sandbox
        .get("errors")
        .and_then(Value::as_array)
        .and_then(|e| e.last())
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .map(|m| format!(": {}", cut(m, 300, secrets)))
        .unwrap_or_default()
}

/// A create refused because the workspace's quota is used up (Blaxel's
/// `QUOTA_EXCEEDED`, whatever its status): `capacity_exhausted`, so the hub
/// tries elsewhere.
pub fn create_fail(err: ApiError) -> Fail {
    if err.code() == api::QUOTA_EXCEEDED {
        return Fail::new(1, codes::CAPACITY_EXHAUSTED, api::fail(err).message);
    }
    api::fail(err)
}

/// `create`: a sandbox for `thread`, waited for until it is deployed. Still
/// on its way when the time is up: `starting`. One that failed is deleted,
/// and one that could not be deleted is `starting` too, for pill to destroy.
pub fn create(c: &Client, env: &Env, thread: &str, project: Option<&str>, size: &str, ttl_s: Option<u64>) -> Result<Value, Fail> {
    let deadline = Deadline::within(env.create_wait, "create").with_request(Duration::from_secs(60));
    let said = |id: &str, state: &str| json!({ "id": id, "state": state, "image": size });
    let mut name = sandbox_name(thread, &pill_sandbox_sdk::util::idempotency_key("")[..8]);
    let (mut renamed, mut asked_again) = (0, false);
    let made = loop {
        let body = create_body(&name, thread, project, size, ttl_s, c.region());
        match c.call(Method::POST, "/sandboxes", Some(&body), deadline.request()?) {
            Ok(made) => break made,
            // Our own name taken after a lost answer: that ask made it.
            Err(err) if err.status() == Some(409) && asked_again => break get(c, &name, deadline.request()?).map_err(create_fail)?,
            Err(err) if err.status() == Some(409) && renamed < 2 => {
                renamed += 1;
                name = sandbox_name(thread, &pill_sandbox_sdk::util::idempotency_key("")[..8]);
            }
            Err(err) if err.is_transient() && !asked_again => match get(c, &name, deadline.request()?) {
                Ok(found) => break found,
                Err(look) if gone(&look) => {
                    asked_again = true;
                    std::thread::sleep(env.poll.min(deadline.left()));
                }
                Err(_) => return Err(create_fail(err)),
            },
            Err(err) => return Err(create_fail(err)),
        }
    };
    let id = name_of(&made).unwrap_or(&name).to_owned();
    sandbox_id(&id).map_err(|_| Fail::bad_answer("blaxel.ai gave a name pill cannot pass on"))?;
    // It failed: deleted (one already gone is), else kept as `starting`.
    let failed = |fail: Fail| {
        let deleted = match c.call(Method::DELETE, &sandbox_path(&id), None, deadline.cleanup()) {
            Err(err) if !gone(&err) => Err(api::fail(err)),
            _ => Ok(()),
        };
        let held = env.held();
        failed_create(said(&id, "starting"), fail, deleted, &held.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let mut now = made;
    loop {
        let state = status_of(&now);
        if RUNNING.contains(&state.as_str()) {
            return Ok(said(&id, "running"));
        }
        if FAILED.contains(&state.as_str()) || GONE.contains(&state.as_str()) {
            return failed(Fail::new(1, codes::CREATE_FAILED, format!("blaxel.ai's sandbox {id} did not start (it is {state}){}", why_failed(&now, &env.held()))));
        }
        if deadline.left() < env.poll + Duration::from_millis(500) {
            return Ok(said(&id, "starting"));
        }
        std::thread::sleep(env.poll);
        let Ok(within) = deadline.request() else {
            return Ok(said(&id, "starting"));
        };
        match get(c, &id, within) {
            Ok(got) => now = got,
            // A moment's trouble, or asked too often: look again.
            Err(err) if err.is_transient() || gone(&err) || err.status().is_some_and(|s| s >= 500 || s == 429) => {}
            Err(err) => return failed(api::fail(err)),
        }
    }
}

/// How a command ended: its output exactly as it wrote it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit: i32,
    pub timed_out: bool,
}

/// A process's record as how it ended, once it has.
pub fn ended(process: &Value) -> Option<Ran> {
    let status = process.get("status").and_then(Value::as_str).unwrap_or("");
    if status == "running" || status.is_empty() {
        return None;
    }
    let text = |key: &str| process.get(key).and_then(Value::as_str).unwrap_or("").as_bytes().to_vec();
    let exit = match (status, process.get("exitCode").and_then(Value::as_i64)) {
        (_, Some(code)) if status != "killed" || code != 0 => exit_code(code),
        ("completed", None) => 0,
        ("killed", _) => 137,
        _ => 1,
    };
    Some(Ran { stdout: text("stdout"), stderr: text("stderr"), exit, timed_out: false })
}

/// Runs `cmd` (a shell line) in the work folder on the sandbox's Data
/// Plane, feeding it `stdin` when given, and waits up to [`COMMAND_S`].
/// A command still running then is stopped: exit [`TIMED_OUT_EXIT`].
/// A stdin write or close a command that already ended may answer (its
/// pipe gone, or the process not there any more): its exit is waited for.
fn stdin_raced(err: &ApiError) -> bool {
    matches!(err.status(), Some(404 | 409)) || err.is_transient()
}

/// The shell line Blaxel runs for `line`: its stdout and stderr sent to
/// `dir/out` and `dir/err` (a folder only its owner reads), so they are
/// read back exactly ([`read_output`]). Should the folder not be made, the
/// line still runs, its output left to the process's record. Its stdin,
/// working folder and exit are the line's own; a child it leaves running
/// in the background (`setsid ... &`) keeps writing to its own redirects.
pub fn captured_line(dir: &str, line: &str) -> String {
    format!("mkdir -m 700 '{dir}' && exec >'{dir}/out' 2>'{dir}/err'\n{line}")
}

/// Tries at reading one output file through a moment's trouble.
const OUTPUT_READS: u32 = 3;

/// The most of each of `exec`'s streams passed on: pill takes at most
/// 4 MiB of stdout a call, as Sprites and InstaBox cut theirs.
pub const EXEC_OUTPUT_MOST: usize = 4 * 1024 * 1024;
/// The most of `sync`'s packed work read (past it, `sync` fails whole).
const SYNC_OUTPUT_MOST: usize = 96 * 1024 * 1024;

/// A command's stdout and stderr, read raw from the files
/// [`captured_line`] sent them to, each at most `most` bytes (the rest
/// never read); where a file is not there, the record's text (the folder
/// was never made). Whether either was cut.
fn read_output(dp: &api::DataPlane, dir: &str, record: Ran, most: usize) -> Result<(Ran, bool), Fail> {
    let read = |file: &str, recorded: Vec<u8>| -> Result<(Vec<u8>, bool), Fail> {
        let path = format!("{dir}/{file}");
        let mut tries = 0;
        loop {
            tries += 1;
            match dp.read_file_most(&path, most, REQUEST) {
                Ok(Some(got)) => return Ok(got),
                Ok(None) => {
                    let cut = recorded.len() > most;
                    return Ok((recorded.into_iter().take(most).collect(), cut));
                }
                Err(err) if err.is_transient() && tries < OUTPUT_READS => std::thread::sleep(Duration::from_millis(500)),
                Err(err) => return Err(api::fail(err)),
            }
        }
    };
    let (stdout, out_cut) = read("out", record.stdout)?;
    let (stderr, err_cut) = read("err", record.stderr)?;
    Ok((Ran { stdout, stderr, ..record }, out_cut || err_cut))
}

/// Runs `line`, its output read back at most `most` bytes a stream, and
/// whether it was cut there.
fn command(c: &Client, command_s: u64, id: &str, line: &str, stdin: Option<&[u8]>, most: usize) -> Result<(Ran, bool), Fail> {
    let sandbox = get(c, id, REQUEST).map_err(api::fail)?;
    let state = status_of(&sandbox);
    if GONE.contains(&state.as_str()) {
        return Err(deleted(id, &state));
    }
    let url = metadata(&sandbox).and_then(|m| m.get("url")).and_then(Value::as_str).ok_or_else(|| Fail::bad_answer(format!("blaxel.ai gave sandbox {id} no Data Plane address")))?;
    let dp = c.data_plane(url)?;
    let key = pill_sandbox_sdk::util::idempotency_key("")[..16].to_owned();
    let (name, dir) = (format!("pill-exec-{key}"), format!("{OUTPUT_DIR_PREFIX}{key}"));
    let body = json!({ "name": name, "command": captured_line(&dir, line), "workingDir": WORK_DIR, "waitForCompletion": false, "timeout": command_s + 5, "stdin": stdin.is_some() });
    let ran = run_process(&dp, command_s, &name, &body, stdin);
    // Read whatever it wrote (all of it, or as far as it got), then its
    // folder goes: on success, failure or timeout alike.
    let read = ran.and_then(|ran| read_output(&dp, &dir, ran, most));
    let _ = dp.remove_dir(&dir, Duration::from_secs(5));
    read
}

/// Starts the process `body` names `name`, feeds it `stdin`, and waits
/// for its end, up to `command_s`: then it is stopped, exit
/// [`TIMED_OUT_EXIT`]. Its record's text is a fallback alone.
fn run_process(dp: &api::DataPlane, command_s: u64, name: &str, body: &Value, stdin: Option<&[u8]>) -> Result<Ran, Fail> {
    let started = Instant::now();
    let mut last = dp.call(Method::POST, "/process", Some(body), REQUEST).map_err(api::fail)?;
    if let Some(bytes) = stdin {
        // A command that ends before reading it all closes its pipe: its
        // exit and output are what counts, so it is waited for all the same.
        match dp.write_stdin(name, bytes, Duration::from_secs(60)) {
            Ok(_) => match dp.call(Method::DELETE, &format!("/process/{}/stdin", segment(name)), None, REQUEST) {
                Ok(_) => {}
                Err(err) if stdin_raced(&err) => {}
                Err(err) => return Err(api::fail(err)),
            },
            Err(err) if stdin_raced(&err) => {}
            Err(err) => return Err(api::fail(err)),
        }
    }
    loop {
        if let Some(ran) = ended(&last) {
            return Ok(ran);
        }
        let left = Duration::from_secs(command_s).saturating_sub(started.elapsed());
        if left < Duration::from_millis(200) {
            let _ = dp.call(Method::DELETE, &format!("/process/{}", segment(name)), None, Duration::from_secs(5));
            let text = |key: &str| last.get(key).and_then(Value::as_str).unwrap_or("").as_bytes().to_vec();
            return Ok(Ran { stdout: text("stdout"), stderr: text("stderr"), exit: TIMED_OUT_EXIT, timed_out: true });
        }
        let hold = left.as_secs().clamp(1, WAIT_MOST_S);
        let asked = Instant::now();
        match dp.call(Method::GET, &format!("/process/{}/wait?timeout={hold}", segment(name)), None, Duration::from_secs(hold + 10)) {
            Ok(now) => {
                // A wait that did not hold (still running, answered at once)
                // is not asked again at once.
                if ended(&now).is_none() && asked.elapsed() < Duration::from_millis(500) {
                    std::thread::sleep(Duration::from_millis(250).min(left));
                }
                last = now;
            }
            // The command started: a moment's trouble is waited out.
            Err(err) if err.is_transient() => std::thread::sleep(Duration::from_millis(500)),
            Err(err) => return Err(api::fail(err)),
        }
    }
}

/// `stderr` with `notes` after it, cut first so the two together are at
/// most the 4 MiB the hub takes of a stream: the notes are never the bytes
/// it drops.
pub fn noted(mut stderr: Vec<u8>, notes: &[u8]) -> Vec<u8> {
    stderr.truncate((EXEC_OUTPUT_MOST).saturating_sub(notes.len()));
    stderr.extend_from_slice(notes);
    stderr
}

pub fn exec(c: &Client, env: &Env, id: &str, cmd: &[String], stdin: Option<Vec<u8>>) -> Result<Done, Fail> {
    let (ran, cut) = command(c, env.command_s, id, &shell_line(cmd), stdin.as_deref().filter(|s| !s.is_empty()), EXEC_OUTPUT_MOST)?;
    let mut notes = Vec::new();
    if cut {
        notes.extend_from_slice(b"\npill-sandbox-blaxel: the command's output was cut at 4 MiB\n");
    }
    if ran.timed_out {
        notes.extend_from_slice(format!("\npill-sandbox-blaxel: the command ran past {} s and was stopped\n", env.command_s).as_bytes());
    }
    Ok(Done::Passed { stdout: ran.stdout, stderr: noted(ran.stderr, &notes), exit: ran.exit })
}

/// The shell line that prints the sandbox's work as a base64 gzipped tar.
pub fn sync_line() -> String {
    format!("d={WORK_DIR}; if [ ! -d \"$d\" ]; then exit 0; fi; tmp=$(mktemp) || exit 1; trap 'rm -f \"$tmp\"' EXIT; tar -C \"$d\" -czf \"$tmp\" . && base64 < \"$tmp\"")
}

pub fn sync(c: &Client, env: &Env, id: &str, to: &Path) -> Result<Value, Fail> {
    let failed = |why: String| Fail::new(1, codes::SYNC_FAILED, why);
    let (ran, past_most) = command(c, env.command_s, id, &format!("sh -c {}", shell_line(&[sync_line()])), None, SYNC_OUTPUT_MOST).map_err(|f| failed(f.message))?;
    if past_most {
        return Err(failed(format!("the sandbox's packed work is past {} MiB", SYNC_OUTPUT_MOST >> 20)));
    }
    if ran.timed_out {
        return Err(failed("packing the sandbox's work took too long".into()));
    }
    if ran.exit != 0 {
        let said = cut(&String::from_utf8_lossy(&ran.stderr), 400, &env.held());
        return Err(failed(format!("packing the sandbox's work exited {}: {}", ran.exit, said.trim())));
    }
    let packed: Vec<u8> = ran.stdout.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect();
    let gz = base64::engine::general_purpose::STANDARD.decode(&packed).map_err(|err| failed(format!("the sandbox's work did not arrive whole: {err}")))?;
    std::fs::create_dir_all(to).map_err(|err| failed(format!("could not make {}: {err}", to.display())))?;
    let root = to.canonicalize().map_err(|err| failed(format!("{}: {err}", to.display())))?;
    let unpacked = untar::unpack_gz(&gz, &root).map_err(|err| failed(err.to_string()))?;
    Ok(json!({ "bytes": unpacked.bytes, "files": unpacked.files, "skipped": unpacked.skipped }))
}

/// `stop` and `kill` alike archive the sandbox: its disk is kept, its
/// memory and processes are not, and no compute is billed (pill synced its
/// work first). One archived already, or being so, is stopped; `kill`
/// takes a sandbox already gone as stopped.
///
/// A workspace that cannot archive (Blaxel's free tier answers 403
/// `FEATURE_NOT_ENABLED`) has standby alone: Blaxel puts a sandbox idle for
/// about 15 seconds there by itself, its memory, processes and files kept
/// and no compute billed. `stop` then waits for it, within the call's time
/// (reading the Control Plane alone, which does not keep it awake), and is
/// `sandbox_stopping` if it outlasts the call.
pub fn stop(c: &Client, env: &Env, id: &str, kill: bool) -> Result<Value, Fail> {
    let deadline = Deadline::within(env.stop_wait, if kill { "kill" } else { "stop" });
    let stopped = json!({ "id": id, "state": "stopped" });
    match c.call(Method::POST, &format!("{}/archive", sandbox_path(id)), None, deadline.request()?) {
        Ok(_) => Ok(stopped),
        Err(err) if kill && gone(&err) => Ok(stopped),
        Err(err) if archive_not_enabled(&err) => wait_standby(c, env, id, kill, &deadline),
        Err(err) if err.status() == Some(409) || err.is_transient() => match get(c, id, deadline.request()?) {
            // Archived already, or in standby (no compute billed): stopped.
            Ok(now) if ARCHIVED.contains(&status_of(&now).as_str()) || in_standby(&now) => Ok(stopped),
            Ok(now) if GONE.contains(&status_of(&now).as_str()) => {
                if kill {
                    Ok(stopped)
                } else {
                    Err(deleted(id, &status_of(&now)))
                }
            }
            Err(look) if kill && gone(&look) => Ok(stopped),
            _ => Err(api::fail(err)),
        },
        Err(err) => Err(api::fail(err)),
    }
}

/// Whether Blaxel refused an archive because the workspace may not archive
/// (`403`, `error_code: FEATURE_NOT_ENABLED`, `feature: sandbox-archive`).
pub fn archive_not_enabled(err: &ApiError) -> bool {
    if err.status() != Some(403) {
        return false;
    }
    let said = |key: &str| err.body().and_then(|b| b.get(key)).and_then(Value::as_str).unwrap_or("").to_owned();
    said("error_code") == "FEATURE_NOT_ENABLED" || said("feature") == "sandbox-archive" || err.to_string().to_ascii_lowercase().contains("archive feature is not enabled")
}

/// `stop` where the workspace cannot archive: the sandbox's standby waited
/// for. Archived, failed or in standby is stopped; deleted is `not_found`
/// (`kill`: stopped).
fn wait_standby(c: &Client, env: &Env, id: &str, kill: bool, deadline: &Deadline) -> Result<Value, Fail> {
    let stopped = json!({ "id": id, "state": "stopped" });
    loop {
        match get(c, id, deadline.request()?) {
            Ok(now) => {
                let state = status_of(&now);
                if GONE.contains(&state.as_str()) {
                    return if kill { Ok(stopped) } else { Err(deleted(id, &state)) };
                }
                if state_of(&now) == "stopped" {
                    return Ok(stopped);
                }
            }
            Err(err) if kill && gone(&err) => return Ok(stopped),
            Err(err) if err.is_transient() => {}
            Err(err) => return Err(api::fail(err)),
        }
        if deadline.left() < env.poll + Duration::from_millis(500) {
            return Err(Fail::new(
                1,
                codes::SANDBOX_STOPPING,
                format!("blaxel.ai's sandbox {id} was not in standby yet when the call's time was up: this workspace cannot archive, so Blaxel stops a sandbox once it has been idle about 15 seconds"),
            ));
        }
        std::thread::sleep(env.poll);
    }
}

/// Whether Blaxel has put a deployed sandbox in standby (`state`).
fn in_standby(sandbox: &Value) -> bool {
    sandbox.get("state").and_then(Value::as_str).is_some_and(|s| s.eq_ignore_ascii_case("STANDBY"))
}

/// `destroy`: `DELETE /sandboxes/{name}`, then looked at until Blaxel no
/// longer has it (404). Blaxel's DELETE moves it to `DELETING` and, a few
/// seconds on, `TERMINATED`: a record still read (200), though in no list,
/// and kept until it is deleted again. So a sandbox found `TERMINATED` (or
/// `DELETED`, or not being deleted at all) is deleted again. One already
/// gone is destroyed. Should the call's time run out while Blaxel is still
/// deleting it, it is destroyed all the same (`status` says `not_found`).
pub fn destroy(c: &Client, env: &Env, id: &str) -> Result<Value, Fail> {
    let deadline = env.deadline("destroy");
    let destroyed = json!({ "id": id, "state": "destroyed" });
    loop {
        match c.call(Method::DELETE, &sandbox_path(id), None, deadline.request()?) {
            Ok(_) => break,
            Err(err) if gone(&err) => return Ok(destroyed),
            Err(err) if err.is_transient() && deadline.left() > Duration::from_secs(2) => std::thread::sleep(Duration::from_millis(500)),
            Err(err) => return Err(api::fail(err)),
        }
    }
    // What it was last seen as: being deleted, until a read says otherwise.
    let mut last = String::from("DELETING");
    loop {
        if deadline.left() < env.poll + Duration::from_millis(500) {
            if GONE.contains(&last.as_str()) {
                return Ok(destroyed);
            }
            return Err(Fail::timeout(format!("blaxel.ai still had sandbox {id} ({last}) when `destroy` ran out of time")));
        }
        std::thread::sleep(env.poll);
        match get(c, id, deadline.request()?) {
            Err(err) if gone(&err) => return Ok(destroyed),
            Err(err) if err.is_transient() => {}
            Err(err) => return Err(api::fail(err)),
            Ok(now) => {
                last = status_of(&now);
                // Asked again at once; its refusal is looked past, as the
                // first was taken: the next read tells.
                if last != "DELETING" {
                    match c.call(Method::DELETE, &sandbox_path(id), None, deadline.request()?) {
                        Err(err) if gone(&err) => return Ok(destroyed),
                        _ => {}
                    }
                }
            }
        }
    }
}

/// `resume`: a deployed sandbox (running, or in standby, which any request
/// wakes in under a second) is woken with a look at its Data Plane and
/// answers `running`, once Blaxel no longer says it is in standby (a
/// moment after it woke). An archived one is unarchived (`POST .../unarchive`)
/// and waited for; one still being archived is waited out first, and is
/// `sandbox_stopping` if that outlasts the call. Still waking when the
/// call's time is up: `starting`. Deleted by its expiry: `snapshot_expired`
/// (pill makes a fresh one); failed: `resume_failed`.
pub fn resume(c: &Client, env: &Env, id: &str) -> Result<Value, Fail> {
    let deadline = Deadline::within(env.resume_wait, "resume");
    // Blaxel took the unarchive (or it was found waking); an archive was
    // seen still going.
    let (mut unarchived, mut archiving) = (false, false);
    // When it was first seen waking: a read of `ARCHIVED` soon after an
    // unarchive may be one from before it.
    let mut waking_since: Option<Instant> = None;
    // When its Data Plane was last asked, to wake it from standby.
    let mut woken_at: Option<Instant> = None;
    let mut first = true;
    loop {
        if !first {
            if deadline.left() < env.poll + Duration::from_millis(500) {
                if unarchived || woken_at.is_some() {
                    return Ok(json!({ "id": id, "state": "starting" }));
                }
                if archiving {
                    return Err(Fail::new(1, codes::SANDBOX_STOPPING, format!("blaxel.ai's sandbox {id} was still being archived when `resume` ran out of time")));
                }
                return Err(Fail::timeout(format!("`resume` did not finish within {} ms", env.resume_wait.as_millis())));
            }
            std::thread::sleep(env.poll);
        }
        first = false;
        let within = deadline.request()?;
        let now = match get(c, id, within) {
            Ok(now) => now,
            Err(err) if err.is_transient() => continue,
            Err(err) => return Err(api::fail(err)),
        };
        let state = status_of(&now);
        match state.as_str() {
            s if RUNNING.contains(&s) => {
                // Any request wakes it from standby: its Data Plane's health,
                // asked again while Blaxel still says standby.
                if woken_at.is_none_or(|t| t.elapsed() >= WAKE_AGAIN) {
                    if let Some(url) = metadata(&now).and_then(|m| m.get("url")).and_then(Value::as_str) {
                        if let Ok(dp) = c.data_plane(url) {
                            let _ = dp.call(Method::GET, "/health", None, deadline.request().unwrap_or(Duration::from_millis(200)));
                        }
                    }
                    woken_at = Some(Instant::now());
                }
                if !in_standby(&now) {
                    return Ok(json!({ "id": id, "state": "running" }));
                }
            }
            s if STARTING.contains(&s) => {
                unarchived = true;
                waking_since.get_or_insert_with(Instant::now);
            }
            "ARCHIVED" | "DEACTIVATED" if !unarchived => {
                match c.call(Method::POST, &format!("{}/unarchive", sandbox_path(id)), None, deadline.request()?) {
                    // What it answers is waking (or a read from before it).
                    Ok(_) => {}
                    Err(err) if err.status() == Some(409) || err.is_transient() => {}
                    Err(err) if gone(&err) => return Err(api::fail(err)),
                    Err(err) => return Err(Fail::new(1, codes::RESUME_FAILED, format!("blaxel.ai did not unarchive {id}: {}", api::fail(err).message))),
                }
                unarchived = true;
                waking_since.get_or_insert_with(Instant::now);
            }
            // Read soon after the unarchive: a stale read, looked at again.
            "ARCHIVED" | "DEACTIVATED" if waking_since.is_some_and(|t| t.elapsed() < UNARCHIVE_GRACE) => {}
            // Fell back to archived once it was waking.
            "ARCHIVED" | "DEACTIVATED" => return Err(Fail::new(1, codes::RESUME_FAILED, format!("blaxel.ai's sandbox {id} went back to {state} while it was waking"))),
            s if ARCHIVED.contains(&s) => archiving = true,
            s if GONE.contains(&s) => return Err(Fail::new(1, codes::SNAPSHOT_EXPIRED, format!("blaxel.ai deleted sandbox {id} (it is {state}): make a fresh one"))),
            _ => return Err(Fail::new(1, codes::RESUME_FAILED, format!("blaxel.ai's sandbox {id} did not start again (it is {state}){}", why_failed(&now, &env.held())))),
        }
    }
}

/// How every preview token pill makes is named.
pub const TOKEN_PREFIX: &str = "pill-";
/// The most older tokens one `endpoint` removes.
const TOKENS_FORGOTTEN_MOST: usize = 20;
/// The most one cleanup request may take, and the call's time it always
/// leaves over.
const CLEANUP_REQUEST: Duration = Duration::from_secs(3);
const CLEANUP_MARGIN: Duration = Duration::from_secs(2);

/// The time one cleanup request may take: at most [`CLEANUP_REQUEST`],
/// and none unless [`CLEANUP_MARGIN`] is left after it.
fn cleanup_within(deadline: &Deadline) -> Option<Duration> {
    let spare = deadline.left().checked_sub(CLEANUP_MARGIN)?;
    (spare >= Duration::from_millis(500)).then(|| spare.min(CLEANUP_REQUEST))
}

/// Best effort, once the endpoint's answer is made: pill's older tokens of
/// the same preview are deleted, so they do not pile up over reconnects.
/// Never fails the endpoint; each request takes at most 3 s, and 2 s of
/// the call's time is always left.
fn forget_older_tokens(c: &Client, tokens: &str, kept: &str, token: &str, deadline: &Deadline) {
    let Some(within) = cleanup_within(deadline) else { return };
    let Ok(listed) = c.call_hiding(Method::GET, tokens, &[token], within) else { return };
    for name in pill_tokens(&listed).into_iter().filter(|n| *n != kept).take(TOKENS_FORGOTTEN_MOST) {
        let Some(within) = cleanup_within(deadline) else { return };
        let _ = c.call_hiding(Method::DELETE, &format!("{tokens}/{}", segment(name)), &[token], within);
    }
}

/// A preview's tokens as Blaxel lists them.
fn token_items(listed: &Value) -> &[Value] {
    match listed {
        Value::Array(items) => items.as_slice(),
        v => v.get("data").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]),
    }
}

/// Every token's value in a preview's list of them: secrets.
fn token_values(listed: &Value) -> Vec<&str> {
    token_items(listed).iter().filter_map(|t| t.get("spec").and_then(|s| s.get("token")).and_then(Value::as_str)).filter(|t| !t.is_empty()).collect()
}

/// The names of pill's own tokens in a preview's list of them.
fn pill_tokens(listed: &Value) -> Vec<&str> {
    token_items(listed).iter().filter_map(|t| t.get("metadata").and_then(|m| m.get("name")).and_then(Value::as_str)).filter(|n| n.starts_with(TOKEN_PREFIX)).collect()
}

/// The preview an endpoint's port is reached through, private or public.
pub fn preview_name(port: u16, public: bool) -> String {
    if public {
        format!("pill-p{port}-public")
    } else {
        format!("pill-p{port}")
    }
}

/// An RFC 3339 time in UTC for `secs` since 1970.
pub fn rfc3339(secs: i64) -> String {
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// A preview's port, privacy and URL, as Blaxel says them.
fn preview_of(preview: &Value) -> (Option<u64>, Option<bool>, &str) {
    let spec = preview.get("spec");
    (spec.and_then(|s| s.get("port")).and_then(Value::as_u64), spec.and_then(|s| s.get("public")).and_then(Value::as_bool), spec.and_then(|s| s.get("url")).and_then(Value::as_str).unwrap_or(""))
}

/// Whether a preview is on its way out: being deleted, or ended and still
/// on record. One of its name is made again only once it is gone.
fn preview_going(preview: &Value) -> bool {
    GONE.contains(&status_of(preview).as_str())
}

/// Whether there is time for one more look, a poll from now.
fn room(env: &Env, deadline: &Deadline) -> bool {
    deadline.left() > env.poll + Duration::from_millis(500)
}

/// The preview `name` made, or the one there already. One on its way out
/// (just revoked) is waited out, then made afresh; one ended and still on
/// record is deleted again, as a sandbox is ([`destroy`]). Out of time with
/// neither: `timeout`, to be asked again.
fn made_preview(c: &Client, env: &Env, previews: &str, preview_path: &str, body: &Value, deadline: &Deadline) -> Result<Value, Fail> {
    loop {
        match c.call(Method::POST, previews, Some(body), deadline.request()?) {
            Ok(made) => return Ok(made),
            Err(err) if err.status() == Some(409) => {}
            Err(err) => return Err(api::fail(err)),
        }
        match c.call(Method::GET, preview_path, None, deadline.request()?) {
            Ok(there) if !preview_going(&there) => return Ok(there),
            // Its refusal is looked past: the next look tells.
            Ok(there) if status_of(&there) != "DELETING" => drop(c.call(Method::DELETE, preview_path, None, deadline.request()?)),
            Ok(_) => {}
            Err(err) if gone(&err) => {}
            Err(err) => return Err(api::fail(err)),
        }
        if !room(env, deadline) {
            return Err(Fail::new(1, codes::TIMEOUT, "blaxel.ai was still deleting this port's last preview when the call's time was up: ask again"));
        }
        std::thread::sleep(env.poll);
    }
}

/// `endpoint-revoke` (v1.4): no link `endpoint` gave to the port works any
/// more. pill's tokens of the preview are deleted, then the preview itself,
/// which Blaxel answers `404 Preview not found` for from then on, whatever
/// token a request carries (one pill did not make too: the preview is
/// pill's). Said revoked only once Blaxel no longer has the preview, never
/// while it is still being deleted: out of time first, it is `timeout`, to
/// be asked again, as is anything that could not be deleted. With nothing
/// there to delete, the sandbox itself is looked for: one Blaxel has had no
/// link open on the port, and one it has not is `not_found`, never a revoke
/// that worked (its id may be another workspace's, its links still open).
/// No failure shows a token's value. The next `endpoint` makes a new preview.
pub fn endpoint_revoke(c: &Client, env: &Env, id: &str, port: u16, public: bool) -> Result<Value, Fail> {
    let deadline = env.deadline("endpoint-revoke");
    let preview_path = format!("{}/previews/{}", sandbox_path(id), segment(&preview_name(port, public)));
    let tokens = format!("{preview_path}/tokens");
    let listed = match c.call(Method::GET, &tokens, None, deadline.request()?) {
        Ok(listed) => listed,
        Err(err) if gone(&err) => Value::Null,
        Err(err) => return Err(api::fail(err)),
    };
    // Every token's value, hidden in any error of every call from here on.
    let hidden = token_values(&listed);
    let ended = (|| -> Result<bool, Fail> {
        // Whether it was there to delete.
        let delete = |path: &str| match c.call_hiding(Method::DELETE, path, &hidden, deadline.request()?) {
            Ok(_) => Ok(true),
            Err(err) if gone(&err) => Ok(false),
            Err(err) => Err(api::fail(err)),
        };
        let mut was_open = false;
        for name in pill_tokens(&listed) {
            was_open |= delete(&format!("{tokens}/{}", segment(name)))?;
        }
        was_open |= delete(&preview_path)?;
        loop {
            match c.call_hiding(Method::GET, &preview_path, &hidden, deadline.request()?) {
                Err(err) if gone(&err) => return Ok(was_open),
                Err(err) if err.is_transient() => {}
                Err(err) => return Err(api::fail(err)),
                // Being deleted: waited for.
                Ok(there) if status_of(&there) == "DELETING" => {}
                // Ended and on record, or there as before: deleted again.
                Ok(_) => was_open |= delete(&preview_path)?,
            }
            if !room(env, &deadline) {
                return Err(Fail::new(1, codes::TIMEOUT, format!("blaxel.ai still had the preview of port {port} of {id} when the call's time was up: ask again")));
            }
            std::thread::sleep(env.poll);
        }
    })();
    let was_open = ended.map_err(|mut fail| {
        fail.scrub(&hidden);
        fail
    })?;
    if !was_open {
        match get(c, id, deadline.request()?) {
            Ok(sandbox) if GONE.contains(&status_of(&sandbox).as_str()) => return Err(deleted(id, &status_of(&sandbox))),
            Ok(_) => {}
            Err(err) if gone(&err) => return Err(Fail::new(1, codes::NOT_FOUND, format!("blaxel.ai has no sandbox {id} in this workspace"))),
            Err(err) => return Err(api::fail(err)),
        }
    }
    let answer = EndpointRevokeAnswer { port, public, revoked: true, was_open };
    serde_json::to_value(answer).map_err(|err| Fail::new(1, codes::INTERNAL, err.to_string()))
}

/// `endpoint`: port `port` of the sandbox on a Blaxel preview URL. Private
/// unless `--public`: a private preview, and a preview token the hub sends
/// as `X-Blaxel-Preview-Token`. Made once per port and reused after; a
/// fresh token each call. The preview is read again once the token is
/// made, and its URL given only while Blaxel says it is private: else
/// `not_private`, with no URL. No failure shows the token. A link with a
/// token says when that token runs out ([`PREVIEW_TOKEN_DAYS`]).
///
/// What Blaxel's preview reaches, as seen live: a server listening on all
/// addresses (`0.0.0.0`) alone, never one on `127.0.0.1` (502
/// `UPSTREAM_ERROR`, and a WebSocket upgrade never answered); WebSockets
/// pass. Its gateway answers `GET /healthz` itself (`{"status":"ok"}`, with
/// or without the token): a server's own health is under another path.
pub fn endpoint(c: &Client, env: &Env, id: &str, port: u16, public: bool) -> Result<Value, Fail> {
    let deadline = env.deadline("endpoint");
    let name = preview_name(port, public);
    let previews = format!("{}/previews", sandbox_path(id));
    let preview_path = format!("{previews}/{}", segment(&name));
    let body = json!({ "metadata": { "name": name }, "spec": { "port": port, "public": public } });
    let made = made_preview(c, env, &previews, &preview_path, &body, &deadline)?;
    let (made_port, made_public, _) = preview_of(&made);
    if made_port.is_some_and(|p| p != u64::from(port)) {
        return Err(Fail::bad_answer(format!("blaxel.ai's preview {name} of {id} is for port {}, not {port}", made_port.unwrap_or(0))));
    }
    if !public && made_public != Some(false) {
        return Err(Fail::new(1, codes::NOT_PRIVATE, format!("blaxel.ai's preview of port {port} of {id} is not private; make it private again before using it")));
    }
    let tokens = format!("{preview_path}/tokens");
    let expires = now_s() + PREVIEW_TOKEN_DAYS * 86_400;
    let mint = || -> Result<(String, String), Fail> {
        let token_name = format!("{TOKEN_PREFIX}{}", &pill_sandbox_sdk::util::idempotency_key("")[..12]);
        let token_body = json!({ "metadata": { "name": token_name }, "spec": { "expiresAt": rfc3339(expires) } });
        let got = c.call(Method::POST, &tokens, Some(&token_body), deadline.request()?).map_err(api::fail)?;
        let token = got.get("spec").and_then(|s| s.get("token")).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty() && !t.contains(['\r', '\n', '\0']));
        let token = token.ok_or_else(|| Fail::bad_answer("blaxel.ai made the preview token and gave none back"))?.to_owned();
        Ok((token_name, token))
    };
    let mut minted: Option<(String, String)> = if public { None } else { Some(mint()?) };
    let result = (|| {
        // Read with the token hidden in any error before it is cut.
        let hidden: Vec<&str> = minted.iter().map(|(_, t)| t.as_str()).collect();
        let now = c.call_hiding(Method::GET, &preview_path, &hidden, deadline.request()?).map_err(api::fail)?;
        let (_, now_public, url) = preview_of(&now);
        if !url.starts_with("https://") || url.contains(char::is_whitespace) || url.contains('@') {
            return Err(Fail::bad_answer(format!("blaxel.ai made the preview of port {port} of {id} and gave no https:// URL for it")));
        }
        let private = now_public == Some(false);
        if !private && !public {
            return Err(Fail::new(1, codes::NOT_PRIVATE, format!("blaxel.ai's preview of port {port} of {id} is not private; make it private again before using it")));
        }
        // Asked public and still private: it needs a token all the same.
        if private && minted.is_none() {
            minted = Some(mint()?);
        }
        let (headers, timed) = match (minted.as_ref().map(|(_, t)| t), private) {
            (Some(token), true) => ([("X-Blaxel-Preview-Token".to_owned(), token.clone())].into(), true),
            _ => (Default::default(), false),
        };
        let answer = EndpointAnswer { url: url.to_owned(), port: Some(port), public: !private, headers, expires_at: timed.then_some(expires * 1000), lifetime: timed.then(|| "ttl".to_owned()) };
        serde_json::to_value(answer).map_err(|err| Fail::new(1, codes::INTERNAL, err.to_string()))
    })();
    let answer = result.map_err(|mut fail| {
        if let Some((_, token)) = &minted {
            fail.scrub(&[token.as_str()]);
        }
        fail
    })?;
    // The answer is made: pill's older tokens of the preview go now, in
    // the time the call has left, never holding the answer back.
    if let Some((name, token)) = &minted {
        forget_older_tokens(c, &tokens, name, token, &deadline);
    }
    Ok(answer)
}

pub fn read_stdin() -> Result<Option<Vec<u8>>, Fail> {
    pill_sandbox_sdk::args::read_stdin(STDIN_MOST)
}

/// Runs a command and prints its end, the key hidden everywhere.
pub fn main_with(args: &[String], env: &Env) -> i32 {
    let secrets = env.secrets();
    let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let result = run(args, env, &mut read_stdin);
    pill_sandbox_sdk::finish(result, &held, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_after_stderr_fit_within_4_mib() {
        let most = EXEC_OUTPUT_MOST;
        let note = b"\ncut at 4 MiB\n";
        // A full stream: cut so the note fits, and the note is whole at its end.
        let out = noted(vec![b'e'; most], note);
        assert_eq!(out.len(), most);
        assert!(out.ends_with(note));
        assert!(out[..most - note.len()].iter().all(|b| *b == b'e'));
        // Under the ceiling: untouched, the note after it.
        assert_eq!(noted(b"err".to_vec(), note), [&b"err"[..], &note[..]].concat());
        // No notes: as it was.
        assert_eq!(noted(b"err".to_vec(), b""), b"err".to_vec());
    }

    #[test]
    fn names_are_blaxel_s_own_and_unique() {
        let name = sandbox_name("thr_01MA0G0RWEMESV3AVAWG25970D", "a1b2c3d4");
        assert_eq!(name, "pill-thr-01ma0g0rwemesv3avawg25970d-a1b2c3d4");
        assert!(name.len() <= 49);
        let long = sandbox_name(&"Z".repeat(200), "deadbeef");
        assert!(long.len() <= 49 && long.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'), "{long}");
        assert_eq!(sandbox_name("__", "x1"), "pill-x1");
    }

    #[test]
    fn create_asks_memory_for_the_size_and_expiry() {
        let body = create_body("pill-t-1", "thr_1", Some("prj 1"), "large", Some(3600), Some("eu-lon-1"));
        assert_eq!(body["metadata"]["labels"], json!({ "pill": "true", "pill-thread": "thr_1", "pill-project": "prj1" }));
        assert_eq!(body["spec"]["runtime"], json!({ "image": IMAGE, "memory": 8192, "diskPercent": 80 }));
        assert_eq!(body["spec"]["region"], "eu-lon-1");
        // A job (`--ttl`): a day idle, and its own time at most.
        assert_eq!(body["spec"]["lifecycle"]["expirationPolicies"], json!([{ "type": "ttl-idle", "value": "24h", "action": "delete" }, { "type": "ttl-max-age", "value": "3600s", "action": "delete" }]));
        let plain = create_body("n", "t", None, "default", None, None);
        assert_eq!(plain["spec"]["runtime"]["memory"], 4096);
        assert!(plain["spec"].get("region").is_none() && plain["metadata"]["labels"].get("pill-project").is_none());
        // A thread's sandbox (no `--ttl`): 14 days idle, no most age.
        assert_eq!(plain["spec"]["lifecycle"]["expirationPolicies"], json!([{ "type": "ttl-idle", "value": "14d", "action": "delete" }]));
    }

    #[test]
    fn describe_says_what_blaxel_has() {
        let d = describe();
        assert_eq!(d["name"], "blaxel.ai");
        assert_eq!(d["secrets"], json!(["BL_API_KEY", "BL_WORKSPACE"]));
        assert_eq!(d["create"], json!(["project", "ttl", "size"]));
        assert_eq!(d["fields"]["stop_action"], true);
        assert_eq!(d["fields"]["warm_bases"], false);
        assert_eq!(d["capabilities"], json!({ "endpoint": true, "resume": true, "bind_all_interfaces": true, "endpoint_revoke": true }));
        assert_eq!((d["resources"]["default_vcpu"].as_u64(), d["resources"]["default_ram_gb"].as_u64()), (Some(2), Some(4)));
        // One vCPU per 2 GiB, as Blaxel gives them.
        for s in d["resources"]["sizes"].as_array().unwrap() {
            assert_eq!(s["vcpu"].as_u64().unwrap(), (s["ram_gb"].as_u64().unwrap() / 2).max(1), "{s}");
        }
        assert!(d["resources"].get("gpus").is_none());
    }

    #[test]
    fn states_and_list_items() {
        assert_eq!((spec_state("DEPLOYED"), spec_state("DEPLOYING"), spec_state("UNARCHIVING"), spec_state("ARCHIVED"), spec_state("FAILED")), ("running", "starting", "starting", "stopped", "stopped"));
        let sbx = json!({ "metadata": { "name": "pill-t-1", "labels": { "pill": "true", "pill-thread": "thr_1" }, "createdAt": "2026-01-01T00:00:00Z" }, "spec": { "runtime": { "memory": 4096 } }, "status": "DEPLOYED" });
        let item = list_item(&sbx, 1_767_225_660).unwrap();
        assert_eq!(item, json!({ "id": "pill-t-1", "thread": "thr_1", "up_s": 60, "vcpu": 2, "mem_gb": 4 }));
        assert!(pills(&sbx));
        assert!(!pills(&json!({ "metadata": { "name": "pill-x" } })));
        assert!(!pills(&json!({ "metadata": { "name": "mine", "labels": { "pill": "true" } } })));
    }

    #[test]
    fn standby_is_stopped_and_deleted_is_gone() {
        assert_eq!(state_of(&json!({ "status": "DEPLOYED", "state": "STANDBY" })), "stopped");
        assert_eq!(state_of(&json!({ "status": "DEPLOYED", "state": "RUNNING" })), "running");
        assert_eq!(state_of(&json!({ "status": "DEPLOYED" })), "running");
        // Standby is a deployed sandbox's alone.
        assert_eq!(state_of(&json!({ "status": "DEPLOYING", "state": "STANDBY" })), "starting");
        for gone in ["DELETING", "TERMINATED", "DELETED"] {
            assert!(GONE.contains(&gone), "{gone}");
        }
        let f = deleted("pill-x", "TERMINATED");
        assert_eq!((f.exit, f.code.as_str()), (1, "not_found"));
    }

    #[test]
    fn an_archive_the_workspace_may_not_make_is_told_from_other_refusals() {
        let refused = |status: u16, body: Value, message: &str| ApiError::Status { provider: &api::BLAXEL, status, code: "x".into(), message: message.into(), body };
        assert!(archive_not_enabled(&refused(403, json!({ "error_code": "FEATURE_NOT_ENABLED", "feature": "sandbox-archive" }), "")));
        assert!(archive_not_enabled(&refused(403, json!({ "feature": "sandbox-archive" }), "")));
        assert!(archive_not_enabled(&refused(403, Value::Null, "Sandbox archive feature is not enabled for this workspace")));
        // A bad key, or another status, is not.
        assert!(!archive_not_enabled(&refused(403, json!({ "error": "Forbidden" }), "forbidden")));
        assert!(!archive_not_enabled(&refused(409, json!({ "error_code": "FEATURE_NOT_ENABLED" }), "")));
    }

    #[test]
    fn a_command_s_output_goes_to_its_own_files() {
        let line = captured_line("/tmp/.pill-exec-0123456789abcdef", "sh -c 'echo hi; exit 3'");
        assert_eq!(line, "mkdir -m 700 '/tmp/.pill-exec-0123456789abcdef' && exec >'/tmp/.pill-exec-0123456789abcdef/out' 2>'/tmp/.pill-exec-0123456789abcdef/err'\nsh -c 'echo hi; exit 3'");
        assert_eq!(api::filesystem_path("/tmp/.pill-exec-ab/out"), "/filesystem//tmp/.pill-exec-ab/out");
        assert_eq!(api::filesystem_path("/a b/c"), "/filesystem//a%20b/c");
    }

    #[test]
    fn a_process_record_says_how_it_ended() {
        assert_eq!(ended(&json!({ "status": "running" })), None);
        assert_eq!(ended(&json!({ "status": "completed", "exitCode": 0, "stdout": "o", "stderr": "e" })), Some(Ran { stdout: "o".into(), stderr: "e".into(), exit: 0, timed_out: false }));
        assert_eq!(ended(&json!({ "status": "failed", "exitCode": 2 })).unwrap().exit, 2);
        assert_eq!(ended(&json!({ "status": "killed", "exitCode": 0 })).unwrap().exit, 137);
        assert_eq!(ended(&json!({ "status": "failed" })).unwrap().exit, 1);
    }

    #[test]
    fn a_quota_used_up_is_capacity_exhausted_and_secrets_go_before_a_cut() {
        for status in [400, 403, 429, 503] {
            let err = ApiError::Status { provider: &api::BLAXEL, status, code: api::QUOTA_EXCEEDED.into(), message: "full".into(), body: Value::Null };
            assert_eq!(create_fail(err).code, "capacity_exhausted", "{status}");
        }
        let err = ApiError::Status { provider: &api::BLAXEL, status: 403, code: "nope".into(), message: String::new(), body: Value::Null };
        assert_eq!(create_fail(err).code, "unauthorized");
        let sbx = json!({ "errors": [{ "message": format!("{}bl_secret_77", "x".repeat(295)) }] });
        let said = why_failed(&sbx, &["bl_secret_77".to_owned()]);
        assert!(!said.contains("bl_se"), "{said}");
    }

    #[test]
    fn cleanup_never_takes_the_call_s_last_seconds() {
        assert_eq!(cleanup_within(&Deadline::within(Duration::from_secs(25), "t")), Some(CLEANUP_REQUEST));
        let near = cleanup_within(&Deadline::within(Duration::from_millis(3_500), "t")).unwrap();
        assert!(near <= Duration::from_millis(1_500) && near >= Duration::from_millis(500), "{near:?}");
        assert_eq!(cleanup_within(&Deadline::within(Duration::from_millis(2_200), "t")), None);
        assert_eq!(cleanup_within(&Deadline::within(Duration::ZERO, "t")), None);
    }

    #[test]
    fn times_and_previews() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_795_600_800), "2026-11-25T10:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(epoch_s(&json!(rfc3339(1_800_000_123))), Some(1_800_000_123));
        assert_eq!((preview_name(9487, false), preview_name(3000, true)), ("pill-p9487".to_owned(), "pill-p3000-public".to_owned()));
    }
}
