//! boat.dev as a pill sandbox provider.
//!
//! `pill-sandbox-boat` speaks the Pill Sandbox Plugin API, v1 with the
//! v1.1 additions (`endpoint`, `resume`, warm bases, `create --from` and
//! `--inbound`), v1.2's resource catalog (`describe.resources`,
//! `create --size`) and v1.7's `daemon`, `upload-tar` ([`upload`]) and
//! `create --endpoint-port`
//! (`docs/pill-sandbox-plugin-spec.md`): one command per call (or many at
//! once, asked of its [`daemon`]), one JSON object on stdout, and `{"error": {"code", "message"}}`
//! with a non-zero exit for anything that did not work. Its key comes from
//! `BOAT_API_KEY` (or `PILL_SANDBOX_CREDENTIAL`) and is never printed: every
//! error is scrubbed of it before it is shown.
//!
//! What every provider shares (errors, arguments, secret scrubbing, time
//! budgets, unpacking, the HTTP client) is `pill-sandbox-sdk`'s; the names
//! this crate always had are re-exported from it.

pub mod api;
pub mod upload;
pub use pill_sandbox_sdk::untar;

use api::{segment, Api, ApiError, Method};
use base64::Engine;
use pill_sandbox_sdk::args::{after_dashes, flag, no_more, option, options, port_of};
use pill_sandbox_sdk::deadline::{answer_within, within_time, CREATE_WAIT, REQUEST, RESUME_WAIT, SAVE_WAIT};
use pill_sandbox_sdk::protocol::{Capabilities, Describe, DescribeResources, EndpointAnswer, ErrorAnswer, Fields, SizeTier, API};
use pill_sandbox_sdk::util::{clean_name, now_s, positive};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::{Duration, Instant};

pub use pill_sandbox_sdk::{
    call_timeout, epoch_s, exit_code, has_url_token, port, redact, redact_url_tokens, sandbox_id, shell_line, within_call, Asked, Deadline, Done, Fail, Ticket,
};

/// The name the key is declared under.
pub const KEY_VAR: &str = "BOAT_API_KEY";
/// The name pill always gives the key.
pub const CREDENTIAL_VAR: &str = pill_sandbox_sdk::CREDENTIAL_VAR;
/// Where the account and its key are made.
pub const SETUP_URL: &str = "https://boat.dev/dashboard";
/// The folder a sandbox's work is synced back from.
pub const WORK_DIR: &str = "/home/user/work";

/// A thread's sandbox (made with no `--ttl`) is kept 24 h, as E2B's and
/// Modal's are, and each `resume` moves that 24 h on: the hub sleeps an idle
/// one itself, so this only bounds one it has lost. A heavy job always
/// passes its own `--ttl` (its time and a margin), held between the least
/// and the most here: Pill's own bounds for a job, well within boat.dev's
/// (30 days, or none).
const THREAD_TTL_S: u64 = 86_400;
/// The longest auto-stop boat.dev's free trial takes (2 h): what a thread's
/// sandbox asks instead when the trial refuses [`THREAD_TTL_S`].
const TRIAL_MOST_S: u64 = 7200;
/// boat.dev's refusal of an auto-stop past the trial's, or of none.
const TRIAL_REFUSAL: &str = "trial_auto_stop_required";
/// The label that marks a thread's sandbox (made with no `--ttl`): such a
/// sandbox has its time moved [`THREAD_TTL_S`] on by every `resume`; a kept
/// job's only by the time pill asks (`PILL_SANDBOX_TTL_S`).
const THREAD_LABEL: (&str, &str) = ("pill.lifetime", "thread");
/// The label that says which heavy job a sandbox was made for (`--job`):
/// `list` says it back, so a hub that restarted while the sandbox was being
/// made finds it and destroys it.
const JOB_LABEL: &str = "pill.job";
const TTL_LEAST_S: u64 = 600;
const TTL_MOST_S: u64 = 8 * 3600;
/// The most of stdin `exec` passes on.
const STDIN_MOST: usize = 5 * 1024 * 1024;
/// How long a command in a sandbox may run (pill gives `exec` 120 s).
const COMMAND_S: u64 = 115;
/// All `stop`, `kill`, `destroy`, `count`, `endpoint` and `warm delete`
/// may take: pill gives a read or a stop 30 s, and ends the call then.
const OVERALL_MS: u64 = 25_000;
/// How long `create` waits for a sandbox to start, `resume` for one to run
/// again, and `warm save` for its snapshot to be ready, when pill gives the
/// call its time (`PILL_SANDBOX_TIMEOUT_S`, which cuts each to end before
/// it). Without it, `resume` and `warm save` keep to [`OVERALL_MS`], the
/// time a hub gives a read; `create` keeps its own, as pill gives it more.
const CREATE_WAIT_MS: u64 = CREATE_WAIT.as_millis() as u64;
const RESUME_WAIT_MS: u64 = RESUME_WAIT.as_millis() as u64;
const SAVE_WAIT_MS: u64 = SAVE_WAIT.as_millis() as u64;
/// How long `create` lets one new sandbox start before it deletes it and
/// asks a fresh one: boat.dev starts one in seconds, so one still starting
/// after this is stuck. `0` never gives one up early.
const BOOT_WAIT_MS: u64 = 60_000;
/// boat.dev's `inbound` network modes (`NetworkPolicyRequest.inbound`).
pub const INBOUND_MODES: &[&str] = &["open", "boat-only"];
/// boat.dev's machine sizes, smallest first: each one's name, CPUs and GiB
/// of RAM. `default` is what a sandbox asked no size gets.
pub const SIZES: &[(&str, u32, u32); 4] = &[("small", 2, 4), ("default", 4, 8), ("large", 8, 16), ("xlarge", 16, 32)];
/// The names `create --size` takes: [`SIZES`]' own, never a list beside it.
const SIZE_NAMES: [&str; 4] = [SIZES[0].0, SIZES[1].0, SIZES[2].0, SIZES[3].0];
/// The size a sandbox gets when it asks for none.
pub const DEFAULT_SIZE: &str = "default";
/// Ports boat.dev keeps for itself (`6080` its VNC, `8190` its browser
/// stream): `GET /sandboxes/{id}/ports` never lists them, even when a
/// user's app holds one, so a relay there cannot be looked up.
const UNLISTED_PORTS: &[u16] = &[6080, 8190];
/// What a refusal on one of [`UNLISTED_PORTS`] is given back with.
const UNLISTED_HINT: &str = " (Pill: boat.dev never lists ports 6080 and 8190, so a relay there cannot be ruled out; use another port)";
/// Names boat.dev keeps for itself under `/saved-snapshots`.
const RESERVED_BASES: &[&str] = &["latest", "tree", "pull", "rm", "save", "current", "self", "new"];
/// The exit code of a command stopped for running too long (as `timeout`).
pub const TIMED_OUT_EXIT: i32 = 124;

/// boat.dev's states a sandbox is active in. `updating` is boat.dev's
/// platform work on a live sandbox (a host or image update): it runs again
/// once that is done, so it is starting, never stopped.
const ACTIVE: &[&str] = &["init", "provisioning", "provisioned", "cloning", "starting", "resuming", "updating", "ready", "running", "idle"];
const STARTING: &[&str] = &["init", "provisioning", "provisioned", "cloning", "starting", "resuming", "updating"];
const RUNNING: &[&str] = &["ready", "running", "idle"];
const FAILED: &[&str] = &["failed", "error", "cancelled", "deleted"];
/// boat.dev's states of a stop still going (it saves the disk): a resume
/// sent meanwhile ends the stop and takes the same machine back.
const STOPPING: &[&str] = &["archiving", "stopping"];
/// boat.dev's state while it updates a sandbox: waited out, never woken.
const UPDATING: &str = "updating";
/// States a `409 sandbox_not_ready` may name that no wait gets past.
const NOT_READY_FOR_GOOD: &[&str] = &["archived", "stopped", "error", "failed", "cancelled", "deleted"];

/// Where the plugin runs: its environment, read once per command.
pub struct Env {
    /// The daemon's client, asking for one request ([`daemon`]); none for a
    /// command run by itself, which makes its own.
    client: Option<Api>,
    pub token: Option<String>,
    pub base: String,
    /// The wait between asks, and the longest between looks at a sandbox
    /// starting ([`Ramp`]); then how long `create` waits in all.
    pub poll: Duration,
    pub create_wait: Duration,
    /// How long each of `create`'s sandboxes may take to start, while there
    /// is time for a fresh one ([`BOOT_WAIT_MS`]).
    pub boot_wait: Duration,
    /// How long `exec` waits for a sandbox still being made.
    pub exec_wait: Duration,
    /// How long a part of an archive may take to be put, all the tries of it
    /// that fail together ([`upload::PART_WAIT_MS`]).
    pub part_wait: Duration,
    /// All `exec` may take, when pill gives the call its time
    /// (`PILL_SANDBOX_TIMEOUT_S`, less what it keeps to answer in): its
    /// command's own time and its HTTP request's end before it, so boat.dev
    /// says it timed out before pill stops waiting. None when pill gives
    /// none: [`COMMAND_S`], as ever.
    pub exec_budget: Option<Duration>,
    /// All `stop`, `kill`, `destroy`, `count`, `endpoint` and `warm delete`
    /// may take, within the call's time when pill gives one.
    pub overall: Duration,
    /// All `resume` may take, and `warm save`.
    pub resume_wait: Duration,
    pub save_wait: Duration,
    /// The keep-alive time pill gives `resume` (`PILL_SANDBOX_TTL_S`), held
    /// between the least and the most a `--ttl` takes; none when not given
    /// or not a positive number of seconds.
    pub keep_alive_s: Option<u64>,
}

impl Env {
    /// The environment a command is run with.
    pub fn from_process() -> Env {
        use pill_sandbox_sdk::util::var;
        let call_s = call_timeout(var(pill_sandbox_sdk::TIMEOUT_VAR).as_deref());
        Env::given(call_s.map(Duration::from_secs), var(pill_sandbox_sdk::TTL_VAR).as_deref())
    }

    /// The environment of a call pill gives `call` in all, and `ttl_s` as
    /// `resume`'s keep-alive time ([`keep_alive_s`]).
    fn given(call: Option<Duration>, ttl_s: Option<&str>) -> Env {
        use pill_sandbox_sdk::util::{millis, var};
        let wait = |name: &str, given: u64, not_given: u64| {
            let asked: Option<u64> = var(name).and_then(|v| v.parse().ok());
            within_time(Duration::from_millis(asked.unwrap_or(if call.is_some() { given } else { not_given })), call)
        };
        Env {
            client: None,
            token: pill_sandbox_sdk::util::first_var(&[KEY_VAR, CREDENTIAL_VAR]),
            base: var("BOAT_API_URL").unwrap_or_else(|| api::DEFAULT_URL.to_owned()),
            poll: millis("PILL_SANDBOX_BOAT_POLL_MS", 2_000),
            create_wait: wait("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", CREATE_WAIT_MS, CREATE_WAIT_MS),
            boot_wait: millis("PILL_SANDBOX_BOAT_BOOT_WAIT_MS", BOOT_WAIT_MS),
            exec_wait: within_time(millis("PILL_SANDBOX_BOAT_EXEC_WAIT_MS", 30_000), call),
            part_wait: millis("PILL_SANDBOX_BOAT_PART_WAIT_MS", upload::PART_WAIT_MS),
            exec_budget: answer_within(call),
            overall: within_time(millis("PILL_SANDBOX_BOAT_DEADLINE_MS", OVERALL_MS), call),
            resume_wait: wait("PILL_SANDBOX_BOAT_RESUME_WAIT_MS", RESUME_WAIT_MS, OVERALL_MS),
            save_wait: wait("PILL_SANDBOX_BOAT_SAVE_WAIT_MS", SAVE_WAIT_MS, OVERALL_MS),
            keep_alive_s: keep_alive_s(ttl_s),
        }
    }

    fn api(&self) -> Result<Api, Fail> {
        if let Some(api) = &self.client {
            return Ok(api.clone());
        }
        let token = self.token.as_deref().ok_or_else(|| Fail::new(1, "no_credential", format!("no boat.dev key: set {KEY_VAR} (or {CREDENTIAL_VAR})")))?;
        api::client(&self.base, token).map_err(|why| Fail::new(1, "internal", why))
    }

    /// The end of a call that may take [`Env::overall`] in all.
    fn deadline(&self, what: &'static str) -> Deadline {
        Deadline::within(self.overall, what)
    }
}

/// `resume`'s keep-alive time (`PILL_SANDBOX_TTL_S`): a positive number of
/// seconds, held between [`TTL_LEAST_S`] and [`TTL_MOST_S`]. Anything else
/// is no time asked, never a failure.
pub fn keep_alive_s(raw: Option<&str>) -> Option<u64> {
    raw.and_then(|t| t.trim().parse::<u64>().ok()).filter(|t| *t > 0).map(|t| t.clamp(TTL_LEAST_S, TTL_MOST_S))
}

/// The auto-stop `resume` moves a running sandbox's to, from now: a
/// thread's always [`THREAD_TTL_S`] (never less, whatever is asked), any
/// other the keep-alive time pill asked, else none (left as it was).
pub fn resume_ttl_s(thread_s: bool, asked: Option<u64>) -> Option<u64> {
    if thread_s {
        Some(THREAD_TTL_S)
    } else {
        asked
    }
}

/// A warm base's name as boat.dev takes one (`^[a-z0-9][a-z0-9-]{0,62}$`,
/// none of its reserved words).
pub fn base_name(name: &str) -> Result<&str, Fail> {
    let b = name.as_bytes();
    let ok = !b.is_empty() && b.len() <= 63 && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit()) && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-');
    if !ok {
        return Err(Fail::invalid_input("a warm base's name is 1 to 63 lowercase letters, digits or dashes, starting with a letter or digit"));
    }
    if RESERVED_BASES.contains(&name) {
        return Err(Fail::invalid_input(format!("`{name}` is a name boat.dev keeps for itself")));
    }
    Ok(name)
}

/// What `create --from` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromRef {
    /// A warm base's name, or a share code another account made
    /// (`bsh_...`): boat.dev's `from` takes either as it is.
    Name(String),
    /// A warm base's `id` (boat.dev's `snapshotId`, a UUID): looked up to
    /// its name first, since `from` takes names alone.
    Id(String),
}

fn uuid_shaped(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36 && b.iter().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { *c == b'-' } else { c.is_ascii_hexdigit() })
}

/// `create --from`'s value, checked before anything is asked.
pub fn from_ref(from: &str) -> Result<FromRef, Fail> {
    if uuid_shaped(from) {
        return Ok(FromRef::Id(from.to_ascii_lowercase()));
    }
    if from.starts_with("bsh_") && from.len() <= 200 && from.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-') {
        return Ok(FromRef::Name(from.to_owned()));
    }
    // A sandbox's own id: run in, never booted from.
    if from.starts_with("bx_") {
        return Err(Fail::invalid_input("`--from` is a warm base's name or id, or a boat.dev share code (`bsh_...`), not a sandbox id (`bx_...`)"));
    }
    base_name(from).map(|n| FromRef::Name(n.to_owned())).map_err(|_| Fail::invalid_input("`--from` is a warm base's name or id, or a boat.dev share code (`bsh_...`)"))
}

/// `create --inbound`'s value: one of boat.dev's modes.
pub fn inbound_mode(mode: &str) -> Result<&'static str, Fail> {
    pill_sandbox_sdk::one_of("--inbound", mode, INBOUND_MODES)
}

/// `create --size`'s value: one of boat.dev's sizes ([`SIZES`]).
pub fn size(raw: &str) -> Result<&'static str, Fail> {
    pill_sandbox_sdk::one_of("--size", raw, &SIZE_NAMES)
}

/// The CPUs and GB of RAM a boat.dev size has.
pub fn resources(size: &str) -> Option<(u64, u64)> {
    SIZES.iter().find(|(name, _, _)| *name == size).map(|(_, cpu, ram)| (u64::from(*cpu), u64::from(*ram)))
}

/// boat.dev's sizes as `describe.resources` says them (v1.2): every size,
/// and what a sandbox asked none gets. CPU-only: no `gpus`.
pub fn describe_resources() -> DescribeResources {
    let (default_vcpu, default_ram_gb) = SIZES.iter().find(|(name, _, _)| *name == DEFAULT_SIZE).map(|(_, cpu, ram)| (*cpu, *ram)).unwrap_or((4, 8));
    DescribeResources {
        sizes: SIZES.iter().map(|(name, cpu, ram)| SizeTier::new(name, *cpu, *ram)).collect(),
        default_vcpu: Some(default_vcpu),
        default_ram_gb: Some(default_ram_gb.into()),
        ..DescribeResources::default()
    }
}

/// The spec's state for one of boat.dev's.
pub fn spec_state(state: &str) -> &'static str {
    if STARTING.contains(&state) {
        "starting"
    } else if RUNNING.contains(&state) {
        "running"
    } else {
        "stopped"
    }
}

/// The sandbox in an answer, wrapped (`{"sandbox": {...}}`) or not.
fn sandbox_of(v: &Value) -> &Value {
    match v.get("sandbox") {
        Some(inner) if inner.is_object() => inner,
        _ => v,
    }
}

fn state_of(sandbox: &Value) -> String {
    sandbox.get("state").or_else(|| sandbox.get("status")).and_then(Value::as_str).unwrap_or("").to_owned()
}

/// One sandbox as `list` shows it: the declared fields alone.
pub fn list_item(sandbox: &Value, now: i64) -> Option<Value> {
    let id = sandbox.get("id")?.as_str()?;
    let mut item = Map::new();
    item.insert("id".into(), json!(id));
    let labels = sandbox.get("labels");
    for (label, key) in [("pill.thread", "thread"), ("pill.project", "project")] {
        if let Some(v) = labels.and_then(|l| l.get(label)).and_then(Value::as_str).filter(|v| !v.is_empty()) {
            item.insert(key.into(), json!(v));
        }
    }
    // A job's: labelled with it, or (made before jobs were labelled) made
    // for a thread and not that thread's own sandbox. One pill makes for
    // itself (a warm base's staging, a smoke test) names no `thr_` thread.
    if !is_thread_s(sandbox) {
        if let Some(job) = labels.and_then(|l| l.get(JOB_LABEL)).and_then(Value::as_str).filter(|v| !v.is_empty()) {
            item.insert("job".into(), json!(job));
            item.insert("kind".into(), json!("job"));
        } else if item.get("thread").and_then(Value::as_str).is_some_and(|t| t.starts_with("thr_")) {
            item.insert("kind".into(), json!("job"));
        }
    }
    if let Some(created) = sandbox.get("createdAt").and_then(epoch_s) {
        item.insert("up_s".into(), json!((now - created).max(0)));
    }
    if let Some(name) = sandbox.get("name").and_then(Value::as_str).map(clean_name).filter(|n| !n.is_empty()) {
        item.insert("name".into(), json!(name));
    }
    // A size is what the sandbox was given, not what it uses now: `vcpu`
    // and `mem_gb`, never live `cpu` (a percentage) or `ram_gb` (used).
    // boat.dev's own `vcpu` and `memoryGB` first, else what its size gives.
    let size = sandbox.get("type").or_else(|| sandbox.get("size")).and_then(Value::as_str).unwrap_or("");
    let sized = resources(size);
    if let Some(cpu) = positive(sandbox.get("vcpu")).or_else(|| sized.map(|(cpu, _)| json!(cpu))) {
        item.insert("vcpu".into(), cpu);
    }
    if let Some(ram) = positive(sandbox.get("memoryGB")).or_else(|| sized.map(|(_, ram)| json!(ram))) {
        item.insert("mem_gb".into(), ram);
    }
    Some(Value::Object(item))
}

/// The options `create` takes besides `image` and `thread`: v1.2's `size` and
/// v1.7's `endpoint_port` among them, left out by a hub that knows neither.
fn create_options() -> Vec<String> {
    ["project", "ttl", "from", "inbound", "isolated", "size", "job", "ephemeral", "endpoint_port"].map(String::from).to_vec()
}

/// The handshake: no network, no key needed.
pub fn describe() -> Value {
    let d = Describe {
        api: API,
        name: "boat.dev".into(),
        secrets: vec![KEY_VAR.into()],
        setup_url: Some(SETUP_URL.into()),
        create: create_options(),
        fields: Fields { active_count: true, live_sandboxes: true, owning_thread: true, image: false, age: true, resources: true, stop_action: true, warm_bases: true },
        // v1.1: outside `fields`, which a v1 hub checks against the fields
        // it knows, refusing the rest.
        capabilities: Some(Capabilities { endpoint: true, resume: true, closed_inbound: None, bind_all_interfaces: false, endpoint_revoke: false, renew: true, daemon: true, upload_tar: true, ..Capabilities::default() }),
        // v1.2: outside `fields` too, ignored by a hub that does not read it.
        resources: Some(describe_resources()),
        tier: None,
    };
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// Runs one command. `stdin` is read by `exec` alone.
pub fn run(args: &[String], env: &Env, stdin: &mut dyn FnMut() -> Result<Option<Vec<u8>>, Fail>) -> Result<Done, Fail> {
    let Some(command) = args.first() else {
        return Err(Fail::usage("name a command: describe, count, list, create, status, exec, upload-tar, sync, stop, kill, destroy, endpoint, resume, warm or daemon"));
    };
    let rest = &args[1..];
    match command.as_str() {
        "describe" => Ok(Done::Json(describe())),
        "warm" => warm(rest, env),
        "endpoint" => {
            // Its options may come before `--` or after the id.
            let (before, id, more) = after_dashes(rest, "endpoint")?;
            let opts: Vec<String> = before.iter().chain(more).cloned().collect();
            let (valued, public) = flag(&opts, "--public")?;
            let given = options(&valued, &["--port"])?;
            let port = port(option(&given, "--port").ok_or_else(|| Fail::usage("`endpoint` needs `--port <p>`"))?)?;
            endpoint(&env.api()?, &env.deadline("endpoint"), id, port, public).map(Done::Json)
        }
        "resume" => {
            let (before, id, more) = after_dashes(rest, "resume")?;
            options(before, &[])?;
            no_more(more, "resume")?;
            resume(&env.api()?, env, id).map(Done::Json)
        }
        "count" => {
            options(rest, &[])?;
            count(&env.api()?, env).map(Done::Json)
        }
        "list" => {
            let given = options(rest, &["--cursor"])?;
            list(&env.api()?, option(&given, "--cursor")).map(Done::Json)
        }
        "create" => {
            let (valued, isolated) = flag(rest, "--isolated")?;
            let (valued, ephemeral) = flag(&valued, "--ephemeral")?;
            let given = options(&valued, &["--image", "--thread", "--project", "--ttl", "--from", "--inbound", "--size", "--job", "--endpoint-port"])?;
            let image = option(&given, "--image").ok_or_else(|| Fail::usage("`create` needs `--image`"))?;
            let thread = option(&given, "--thread").ok_or_else(|| Fail::usage("`create` needs `--thread`"))?;
            let ttl = option(&given, "--ttl").map(|s| pill_sandbox_sdk::args::ttl_s(s, TTL_LEAST_S, TTL_MOST_S)).transpose()?;
            // v1.2: the size asked, which wins over a size `--image` names.
            let size = option(&given, "--size").map(size).transpose()?;
            let from = option(&given, "--from").map(from_ref).transpose()?;
            let inbound = option(&given, "--inbound").map(inbound_mode).transpose()?;
            // v1.7: the port whose address is asked for with the sandbox.
            let endpoint_port = option(&given, "--endpoint-port").map(|p| port_of("--endpoint-port", p)).transpose()?;
            let api = env.api()?;
            let from = from.map(|f| resolve_from(&api, f)).transpose()?;
            let opts = CreateOpts { project: option(&given, "--project"), ttl_s: ttl, from: from.as_deref(), inbound, isolated, ephemeral, size, job: option(&given, "--job").filter(|j| !j.is_empty()), endpoint_port };
            create(&api, env, image, thread, &opts).map(Done::Json)
        }
        "status" => {
            let (before, id, more) = after_dashes(rest, "status")?;
            options(before, &[])?;
            no_more(more, "status")?;
            status(&env.api()?, id).map(Done::Json)
        }
        "exec" => {
            let (before, id, cmd) = after_dashes(rest, "exec")?;
            options(before, &[])?;
            if cmd.is_empty() {
                return Err(Fail::usage("`exec` takes a command after the sandbox's id"));
            }
            let api = env.api()?;
            let input = stdin()?;
            exec(&api, env, id, cmd, input)
        }
        "sync" => {
            let (before, id, more) = after_dashes(rest, "sync")?;
            no_more(more, "sync")?;
            let given = options(before, &["--to"])?;
            let to = option(&given, "--to").ok_or_else(|| Fail::usage("`sync` needs `--to <path>`"))?;
            sync(&env.api()?, id, Path::new(to)).map(Done::Json)
        }
        "stop" | "kill" => {
            let (before, id, more) = after_dashes(rest, command)?;
            options(before, &[])?;
            no_more(more, command)?;
            stop(&env.api()?, env, id, command == "kill").map(Done::Json)
        }
        "destroy" => {
            let (before, id, more) = after_dashes(rest, "destroy")?;
            options(before, &[])?;
            no_more(more, "destroy")?;
            destroy(&env.api()?, env, id).map(Done::Json)
        }
        "upload-tar" => {
            // Its options may come before `--` or after the id.
            let (before, id, more) = after_dashes(rest, "upload-tar")?;
            let opts: Vec<String> = before.iter().chain(more).cloned().collect();
            let given = options(&opts, &["--dest", "--compression", "--file", "--sha256"])?;
            let asked = upload::Asked::read(option(&given, "--dest"), option(&given, "--compression"), option(&given, "--sha256"))?;
            upload::upload_tar(&env.api()?, env, id, &asked, option(&given, "--file").map(Path::new)).map(Done::Json)
        }
        // v1.4's, which it does not declare.
        "endpoint-revoke" => Err(Fail::unsupported(format!("boat.dev has no `{command}` for pill (it is not declared)"))),
        "daemon" => Err(Fail::usage("`daemon` is run alone, with nothing after it")),
        other => Err(Fail::unknown_command(other)),
    }
}

/// `daemon` (v1.7): every command, many at once, on one client whose
/// connections to boat.dev are kept from one to the next. Its key is looked at
/// first ([`Api::for_daemon`]).
fn daemon(env: &Env) -> i32 {
    let said = pill_sandbox_sdk::Daemon { plugin: "pill-sandbox-boat", secrets: env.token.iter().cloned().collect(), takes: create_options() };
    pill_sandbox_sdk::daemon::run(said, || {
        let api = env.api()?.for_daemon("/sandboxes?limit=1&state=running")?;
        Ok(move |ticket: &Ticket, asked: &Asked| {
            let ttl_s = asked.ttl_s.map(|t| t.to_string());
            let env = Env { client: Some(api.with_ticket(ticket.clone())), ..Env::given(ticket.time_left(), ttl_s.as_deref()) };
            run(&asked.args, &env, &mut || stdin_of(asked))
        })
    })
}

/// What a daemon's `exec` is given on stdin: at most [`STDIN_MOST`] bytes.
fn stdin_of(asked: &Asked) -> Result<Option<Vec<u8>>, Fail> {
    let Some(b64) = &asked.stdin_b64 else { return Ok(None) };
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| Fail::usage("`stdin_b64` is not base64"))?;
    if bytes.len() > STDIN_MOST {
        return Err(Fail::new(1, pill_sandbox_sdk::codes::BAD_STDIN, format!("stdin is past {} MiB", STDIN_MOST / (1024 * 1024))));
    }
    Ok(Some(bytes))
}

/// Every sandbox on the account, page by page. Pages left past the
/// deadline are an error, never a short count.
fn pages(api: &Api, deadline: &Deadline, mut each: impl FnMut(&Value)) -> Result<(), Fail> {
    let mut cursor: Option<String> = None;
    for _ in 0..500 {
        let (items, next) = page(api, cursor.as_deref(), deadline.request()?)?;
        items.iter().for_each(&mut each);
        match next {
            Some(next) if Some(&next) != cursor.as_ref() => cursor = Some(next),
            _ => return Ok(()),
        }
    }
    Err(Fail::new(1, "timeout", "boat.dev's list of sandboxes did not end within 500 pages"))
}

/// One page of sandboxes, and the cursor of the next.
fn page(api: &Api, cursor: Option<&str>, within: Duration) -> Result<(Vec<Value>, Option<String>), Fail> {
    // Only active ones are asked for; `active` still checks each, for an
    // API that does not know `state=`.
    let mut path = format!("/sandboxes?limit=200&state={}", ACTIVE.join(","));
    if let Some(cursor) = cursor {
        path.push_str("&cursor=");
        path.push_str(&api::query(cursor));
    }
    let got = api.call(Method::GET, &path, None, &[], within)?;
    let items = match got.get("sandboxes").or_else(|| got.get("data")).or(Some(&got)) {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(Fail::new(1, "bad_answer", "boat.dev's list of sandboxes is not a list")),
    };
    let info = got.get("pageInfo");
    let more = info.and_then(|i| i.get("hasMore")).and_then(Value::as_bool).unwrap_or(true);
    let next = info.and_then(|i| i.get("nextCursor")).or_else(|| got.get("next")).and_then(Value::as_str).filter(|c| more && !c.is_empty()).map(str::to_owned);
    Ok((items, next))
}

fn active(sandbox: &Value) -> bool {
    ACTIVE.contains(&state_of(sandbox).as_str())
}

pub fn count(api: &Api, env: &Env) -> Result<Value, Fail> {
    let mut n = 0u64;
    pages(api, &env.deadline("count"), |s| n += u64::from(active(s)))?;
    Ok(json!({ "active": n }))
}

pub fn list(api: &Api, cursor: Option<&str>) -> Result<Value, Fail> {
    let (items, next) = page(api, cursor, REQUEST)?;
    let now = now_s();
    let sandboxes: Vec<Value> = items.iter().filter(|s| active(s)).filter_map(|s| list_item(s, now)).collect();
    Ok(json!({ "sandboxes": sandboxes, "next": next }))
}

fn get(api: &Api, id: &str, within: Duration) -> Result<Value, ApiError> {
    api.call(Method::GET, &format!("/sandboxes/{}", segment(id)), None, &[], within).map(|v| sandbox_of(&v).clone())
}

/// A key `create` sends once, and again if it asks again: boat.dev makes
/// one sandbox for it however often it arrives.
fn idempotency_key() -> String {
    pill_sandbox_sdk::util::idempotency_key("pill-")
}

/// What `create` is given besides its base and thread.
#[derive(Debug, Clone, Copy, Default)]
pub struct CreateOpts<'a> {
    pub project: Option<&'a str>,
    /// The `--ttl` given (a job's). `None` is a thread's sandbox:
    /// [`THREAD_TTL_S`], and labelled [`THREAD_LABEL`].
    pub ttl_s: Option<u64>,
    /// boat.dev's `from`: a warm base's name or a share code.
    pub from: Option<&'a str>,
    /// boat.dev's `network.inbound`: one of [`INBOUND_MODES`].
    pub inbound: Option<&'a str>,
    /// boat.dev's `noEnv`: none of the account's environment, secrets or
    /// credentials, and (with `from`) the base's credential files removed.
    pub isolated: bool,
    /// A job's sandbox never stopped to be resumed, forked or saved: one
    /// destroyed when its job ends, or one kept with `sandbox.snapshots:
    /// false`. boat.dev's `snapshots: false`: its background snapshots pause
    /// every running container for a moment, which breaks a job's `docker
    /// exec`; without them a stop erases the sandbox.
    pub ephemeral: bool,
    /// v1.2 `--size`: one of [`SIZES`], checked by [`size`]. Given, it is
    /// the size asked, whatever `--image` names, `default` too: from a warm
    /// base it is sent, where `--image default` alone leaves the base's own.
    pub size: Option<&'a str>,
    /// The heavy job the sandbox is for (`--job`): labelled [`JOB_LABEL`],
    /// and never a thread's own.
    pub job: Option<&'a str>,
    /// v1.7 `--endpoint-port`: a port whose private address is opened once
    /// the sandbox runs, and answered with it.
    pub endpoint_port: Option<u16>,
}

/// The size `create` is asked for: `--size`, else an `--image` that names
/// one of [`SIZES`]. pill's `--image default` is the base every sandbox
/// names when it names none, so it asks for no size.
fn asked_size<'a>(image: &'a str, opts: &CreateOpts<'a>) -> Option<&'a str> {
    opts.size.or(Some(image).filter(|i| *i != DEFAULT_SIZE)).filter(|size| resources(size).is_some())
}

/// The body `create` sends boat.dev.
pub fn create_body(image: &str, thread: &str, opts: &CreateOpts) -> Value {
    let mut labels = Map::new();
    labels.insert("pill.thread".into(), json!(thread));
    if let Some(project) = opts.project.filter(|p| !p.is_empty()) {
        labels.insert("pill.project".into(), json!(project));
    }
    if let Some(job) = opts.job {
        labels.insert(JOB_LABEL.into(), json!(job));
    } else if opts.ttl_s.is_none() {
        labels.insert(THREAD_LABEL.0.into(), json!(THREAD_LABEL.1));
    }
    let name: String = format!("pill-{thread}").chars().filter(|c| !c.is_control()).take(120).collect();
    let mut body = json!({ "ttlSeconds": opts.ttl_s.unwrap_or(THREAD_TTL_S), "name": name, "labels": labels });
    match (asked_size(image, opts), opts.from) {
        (Some(size), _) => body["type"] = json!(size),
        (None, None) => body["type"] = json!(DEFAULT_SIZE),
        // From a warm base with no size asked: the size it was saved from.
        (None, Some(_)) => {}
    }
    if let Some(from) = opts.from {
        body["from"] = json!(from);
    }
    if let Some(inbound) = opts.inbound {
        body["network"] = json!({ "inbound": inbound });
    }
    if opts.isolated {
        // `keepFiles` left out: boat.dev removes the credential files too.
        body["noEnv"] = json!(true);
    }
    if opts.ephemeral {
        body["snapshots"] = json!(false);
    }
    body
}

/// How many sandboxes `create` makes at most: one, and a fresh one up to
/// twice more when boat.dev's sandbox fails to start, stays starting past
/// [`Env::boot_wait`] or fails to make its work folder (one microVM's boot
/// gone wrong, not the account or the ask), and only once the failed one is
/// deleted: a failed sandbox boat.dev will not delete (one that never
/// started, or one running without its work folder) ends the tries, so its
/// trouble leaves one behind until its auto-stop, never three.
const CREATE_ATTEMPTS: u32 = 3;
/// The longest one `POST /sandboxes` may take.
const POST_MOST: Duration = Duration::from_secs(60);
/// The least a later `POST /sandboxes` is given, however little is left.
const POST_LEAST: Duration = Duration::from_secs(5);
/// The least a call after `POST /sandboxes` (a look, a delete, a stop) is
/// given, however little of `create`'s wait is left: within the 3 s the
/// hub keeps past it to take the answer.
const AFTER_POST_LEAST: Duration = Duration::from_secs(1);
/// The least of `create`'s wait left to make a started sandbox's work
/// folder: with less, it is said running unchecked, and `exec` makes the
/// folder before each command.
const WORK_DIR_LEAST: Duration = Duration::from_secs(5);
/// boat.dev's answer to a key it is still making a sandbox for: asked
/// again shortly under the same key.
const MINTING: &str = "idempotency_in_progress";
/// How many lost answers (network, `502`-`504`) one `POST /sandboxes` is
/// asked again after under its `Idempotency-Key`, a `409` still minting
/// between them or not: E2B's bound. Every re-ask shares the key, so none
/// makes a second sandbox; the bound keeps a flapping gateway from taking
/// the whole wait.
const POST_REASKS: u32 = 2;

/// Time is left within `create`'s wait for `pause` and then a
/// `POST /sandboxes` of [`POST_LEAST`]: none begun later could answer
/// before pill stops waiting.
fn time_to_post(env: &Env, started: Instant, pause: Duration) -> bool {
    started.elapsed().saturating_add(pause).saturating_add(POST_LEAST) < env.create_wait
}

/// The pause before a lost answer is asked again, `used` re-asks already
/// spent: a poll, then twice that.
fn reask_pause(poll: Duration, used: u32) -> Duration {
    poll.saturating_mul(1 << used)
}

/// The first pause before a look at a sandbox that is starting.
const FIRST_LOOK: Duration = Duration::from_millis(250);

/// The pauses between looks at a sandbox that is starting: [`FIRST_LOOK`],
/// then twice the last, up to a poll ([`Env::poll`]). One that starts in a
/// moment is seen at once, for at most three looks more than a poll apart
/// would take. Only looks (`GET`) that answer are paced so: what is asked again
/// (a `POST`, a look that failed) waits a whole poll.
struct Ramp {
    poll: Duration,
    next: Duration,
}

impl Ramp {
    fn new(poll: Duration) -> Ramp {
        Ramp { poll, next: FIRST_LOOK }
    }

    fn pause(&mut self) -> Duration {
        let now = self.next.min(self.poll);
        self.next = now.saturating_mul(2);
        now
    }

    /// A look failed: a whole poll from here on.
    fn back_off(&mut self) {
        self.next = self.poll;
    }
}

/// What a call after `POST /sandboxes` may take, `most` at most: what is
/// left of `create`'s wait, [`AFTER_POST_LEAST`] at least.
fn after_post(most: Duration, left: Duration) -> Duration {
    most.min(left).max(AFTER_POST_LEAST)
}

/// boat.dev is still making the sandbox for this `Idempotency-Key` (the
/// first ask's answer was lost while it did): the same key asked again
/// shortly gets that sandbox, never a second.
fn still_minting(err: &ApiError) -> bool {
    err.status() == Some(409) && err.code() == MINTING
}

/// The codes a hub reads as "nothing was made" (the spec's `--job`): never
/// given once a sandbox may have been.
const REFUSALS: [&str; 8] = ["invalid_input", "unsupported", "size_refused", "unauthorized", "forbidden", "api_key_action_forbidden", "quota_exceeded", "rate_limited"];

/// boat.dev's codes for a `503` that says only that it is busy: its own, and
/// the one given an answer that has none.
const BUSY_503: [&str; 2] = ["service_unavailable", "http_503"];

/// A `503` that says only that boat.dev is busy ([`BUSY_503`]) as
/// `overloaded`, which the hub asks again later; its message as boat.dev
/// gave it. Any other error (a `503` naming its capacity too) as it is.
fn map_busy_503(err: ApiError) -> Fail {
    if err.status() == Some(503) && BUSY_503.iter().any(|c| c.eq_ignore_ascii_case(err.code().trim())) {
        return Fail::new(1, "overloaded", err.to_string());
    }
    Fail::from(err)
}

/// boat.dev's codes for a size it will not give: one the account's plan does
/// not have (a `403`), and one whose disk is too small for what the warm base
/// holds.
const SIZE_REFUSALS: [&str; 2] = ["machine_class_plan_required", "type_too_small"];

/// A size refused ([`SIZE_REFUSALS`]), where one was asked for (`sized`), as
/// `size_refused`: the hub tries the next provider and counts nothing against
/// this one. Any other error as [`map_busy_503`] says it.
fn map_create_refusal(err: ApiError, sized: bool) -> Fail {
    if sized && SIZE_REFUSALS.iter().any(|c| c.eq_ignore_ascii_case(err.code().trim())) {
        return Fail::new(1, pill_sandbox_sdk::codes::SIZE_REFUSED, err.to_string());
    }
    map_busy_503(err)
}

/// Why `POST /sandboxes` gave no sandbox, and whether one may have been
/// made all the same: an answer was lost, or boat.dev said it was making it.
struct NotMade {
    err: ApiError,
    unsure: bool,
}

impl NotMade {
    /// The last answer as [`map_create_refusal`] says it (`sized`: a size was
    /// asked for), but for one in a code that says nothing was
    /// made ([`REFUSALS`]) once a sandbox may have been: it is about the last
    /// ask alone, so `create_failed`, and the hub looks for the sandbox. Any
    /// other code already has the hub look, and is kept for what else it says
    /// (`capacity_exhausted`: a job may wait for room).
    fn fail(self, sized: bool) -> Fail {
        let NotMade { err, unsure } = self;
        let said = map_create_refusal(err, sized);
        if !unsure || !REFUSALS.iter().any(|c| c.eq_ignore_ascii_case(said.code.trim())) {
            return said;
        }
        Fail::new(1, "create_failed", format!("{}; an earlier answer was lost, so a sandbox may have been made", said.message))
    }
}

/// `POST /sandboxes` under one `Idempotency-Key`: a lost answer is asked
/// again [`POST_REASKS`] times at most, each after a longer pause
/// ([`reask_pause`]), and `409 idempotency_in_progress`
/// (boat.dev still making the sandbox for that key) a poll apart, while
/// `create`'s wait leaves time ([`time_to_post`]); the same key makes no
/// second sandbox, so a lost answer after a `409` is asked again too
/// rather than leaving the sandbox boat.dev made for the key behind. Only `create`'s
/// first ask takes [`POST_MOST`] outright: every other ends within what is
/// left of the wait ([`POST_LEAST`] at least). Each call is a new key, so a
/// later attempt makes a new sandbox rather than being answered the one it
/// deleted.
///
/// `api` is one no cancel ends ([`Api::detached`]): once a sandbox may have
/// been made, only an answer says which.
fn post_sandbox(api: &Api, env: &Env, body: &Value, mut first: bool, started: Instant) -> Result<Value, NotMade> {
    let key = idempotency_key();
    let headers = [("Idempotency-Key", key.as_str())];
    let mut reasks_used = 0;
    let mut unsure = false;
    loop {
        let within = if first { POST_MOST } else { POST_MOST.min(env.create_wait.saturating_sub(started.elapsed())).max(POST_LEAST) };
        first = false;
        let err = match api.call(Method::POST, "/sandboxes", Some(body), &headers, within) {
            Ok(made) => return Ok(made),
            Err(err) => err,
        };
        unsure |= err.is_transient() || still_minting(&err);
        let pause = if still_minting(&err) {
            env.poll
        } else if err.is_transient() && reasks_used < POST_REASKS {
            let pause = reask_pause(env.poll, reasks_used);
            reasks_used += 1;
            pause
        } else {
            return Err(NotMade { err, unsure });
        };
        if !time_to_post(env, started, pause) {
            return Err(NotMade { err, unsure });
        }
        std::thread::sleep(pause.min(env.create_wait.saturating_sub(started.elapsed())));
    }
}

/// `create`'s failure message, with how many sandboxes it took past the first.
fn create_failed(message: String, attempt: u32) -> Fail {
    let message = if attempt > 1 { format!("{message} (after {attempt} attempts)") } else { message };
    Fail::new(1, "create_failed", message)
}

/// `create`: a sandbox for `thread`, waited for until it runs, its work folder
/// made and, asked for, the private address of [`CreateOpts::endpoint_port`]
/// opened.
///
/// Once it has an id it is answered with it: an address that cannot be opened
/// is `endpoint_error` beside it, never a failure. One that failed and could
/// not be deleted, or whose request was cancelled from then on (a daemon's),
/// is `starting`, for pill to destroy: [`list`] shows none that failed, so
/// pill would find it nowhere else. Cancelled before boat.dev is asked, nothing is made; while it is asked, its answer is
/// waited for.
pub fn create(api: &Api, env: &Env, image: &str, thread: &str, opts: &CreateOpts) -> Result<Value, Fail> {
    let ticket = api.ticket();
    // What makes a sandbox, or deletes one, is asked to its end.
    let sure = &api.detached();
    let mut body = create_body(image, thread, opts);
    let sized = asked_size(image, opts).is_some();
    // The size it actually started at (spec's optional `image`), so a job
    // can say when it is not the one asked for (`pill-rust` on boat.dev is
    // a default sandbox). Started from a warm base (`--from`), it started
    // from that base rather than a size, so `image` is left out.
    let size = body.get("type").and_then(Value::as_str).filter(|_| opts.from.is_none()).map(str::to_owned);
    let said = |mut out: Value| {
        if let Some(size) = &size {
            out["image"] = json!(size);
        }
        out
    };
    // One wait for every attempt: a retry never runs past it.
    let started = Instant::now();
    let left = || env.create_wait.saturating_sub(started.elapsed());
    // A failed sandbox deleted (stopped first if it runs) within what is
    // left of the wait: `destroy`'s own, a moment's trouble asked again once.
    let clean_up = |id: &str| destroy_by(sure, env, id, Deadline::within(after_post(env.overall, left()), "destroy")).map(|_| ticket.unmade()).map_err(|fail| fail.message);
    // Another sandbox is worth asking for: attempts are left, and time for
    // its `POST` after the pause, and somebody still waits for one.
    let again = |attempt: u32| attempt < CREATE_ATTEMPTS && time_to_post(env, started, env.poll) && !ticket.is_cancelled();
    let starting = |id: &str| Ok(said(json!({ "id": id, "state": "starting" })));
    // It failed (`why`) and could not be deleted: no fresh one is asked beside
    // it, and both are said on stderr.
    let kept = |id: &str, why: &str, undeleted: &str| {
        api.warn(&format!("sandbox {id} failed and could not be deleted, and is said to be starting: {}; its delete: {}", api.brief(why, 120), api.brief(undeleted, 120)));
        starting(id)
    };
    // It runs: answered with the address asked for, or why there is none.
    let running = |id: &str| {
        let mut out = json!({ "id": id, "state": "running" });
        if let Some(port) = opts.endpoint_port {
            match endpoint(api, &Deadline::within(env.overall.min(left()), "endpoint"), id, port, false) {
                Ok(at) => out["endpoint"] = at,
                Err(_) if ticket.is_cancelled() => return starting(id),
                Err(fail) => out["endpoint_error"] = json!(ErrorAnswer::from(fail)),
            }
        }
        Ok(said(out))
    };
    let mut attempt = 0;
    loop {
        attempt += 1;
        // Nothing is made yet, or what was is deleted.
        api.go_on()?;
        let made = match post_sandbox(sure, env, &body, attempt == 1, started) {
            // The free trial keeps a sandbox 2 h at most: a thread's asks
            // that (the hub sleeps it sooner when idle), under a new key, as
            // the refused ask's body differs. A job's `--ttl` is never cut
            // short: the refusal is passed on, so the hub tries the next
            // provider.
            Err(NotMade { err, unsure }) if opts.ttl_s.is_none() && err.code() == TRIAL_REFUSAL && !ticket.is_cancelled() => {
                body["ttlSeconds"] = json!(TRIAL_MOST_S);
                post_sandbox(sure, env, &body, false, started).map_err(|again| NotMade { unsure: unsure || again.unsure, ..again }.fail(sized))?
            }
            // Refused (the key, the account, the ask, boat.dev's capacity):
            // passed on at once, never asked again. A sandbox an earlier
            // attempt made is deleted by now, so it still says nothing is
            // there, unless this one's own answer was lost first.
            got => got.map_err(|not| not.fail(sized))?,
        };
        let made = sandbox_of(&made);
        let id = made.get("id").and_then(Value::as_str).ok_or_else(|| Fail::new(1, "bad_answer", "boat.dev made a sandbox and gave no id"))?.to_owned();
        sandbox_id(&id).map_err(|_| Fail::new(1, "bad_answer", "boat.dev gave an id pill cannot pass on"))?;
        ticket.made(&id);
        // This one's own start, timed from boat.dev's answer, and whether
        // the latest look at it was answered.
        let attempt_started = Instant::now();
        let mut last_get_ok = false;
        let mut ramp = Ramp::new(env.poll);
        // Waited for, so an `exec` right after works.
        let mut state = state_of(made);
        // Why this sandbox failed, and whether it is gone (deleted, or never
        // there to delete) or why its delete failed.
        let mut broke: Option<(String, Result<(), String>)> = None;
        while !RUNNING.contains(&state.as_str()) {
            if FAILED.contains(&state.as_str()) || state == "stopped" || state == "archived" {
                broke = Some((format!("boat.dev's sandbox {id} did not start (it is {state})"), clean_up(&id)));
                break;
            }
            // Given up when stuck starting, but only while a fresh one can
            // be asked, and only a cold one boat.dev just said is starting:
            // never one filling its disk from a warm base, one boat.dev is
            // updating, or one the latest look did not reach (it may run by
            // now).
            let may_give_up = opts.from.is_none() && last_get_ok && state != UPDATING && !env.boot_wait.is_zero() && again(attempt);
            if may_give_up && attempt_started.elapsed() >= env.boot_wait {
                let message = format!("boat.dev's sandbox {id} stayed {state} for {} s", attempt_started.elapsed().as_secs());
                // Not deleted, it is still there and may yet start: said
                // starting, no fresh one asked beside it, so pill keeps it
                // on its books and deletes it if it never runs. A failure
                // would leave it to its auto-stop with nothing knowing of it.
                if let Err(undeleted) = clean_up(&id) {
                    return kept(&id, &message, &undeleted);
                }
                broke = Some((message, Ok(())));
                break;
            }
            if started.elapsed() >= env.create_wait {
                break;
            }
            let mut pause = ramp.pause().min(left());
            if may_give_up {
                pause = pause.min(env.boot_wait.saturating_sub(attempt_started.elapsed()));
            }
            api.pause(pause);
            match get(api, &id, after_post(REQUEST, left())) {
                Ok(now) => {
                    last_get_ok = true;
                    state = state_of(&now);
                }
                // A moment's trouble while it starts, or looks asked too
                // often: ask again. Passed on, a `429` here would read as the
                // `POST` refused, with the sandbox it made left running.
                Err(err) if err.is_network() || err.status().is_some_and(|s| s >= 500 || s == 404 || s == 429) => {
                    last_get_ok = false;
                    ramp.back_off();
                }
                Err(err) if err.is_cancelled() => return starting(&id),
                // Refused for good (the key taken back, say): it is there
                // all the same, so never passed on as a refusal to make it.
                // Deleted if it can be, else kept.
                Err(err) => {
                    let message = format!("boat.dev's sandbox {id} was made and could not be looked at: {err}");
                    return match clean_up(&id) {
                        Ok(()) => Err(create_failed(message, attempt)),
                        Err(undeleted) => kept(&id, &message, &undeleted),
                    };
                }
            }
        }
        let (message, cleaned) = match broke {
            Some(broke) => broke,
            // Still starting after the whole wait (rare: boat.dev starts in
            // seconds). Its work folder is not made yet; `exec` makes it
            // before each command, so the sandbox works once boat.dev has
            // started it.
            None if !RUNNING.contains(&state.as_str()) => return starting(&id),
            // Running with too little of the wait left to make its work
            // folder in: said running unchecked, as `exec` makes the folder
            // before each command.
            None if left() < WORK_DIR_LEAST => return running(&id),
            None => {
                // `exec` runs in the work folder, and `sync` copies it back.
                // Made within what is left of the wait.
                let made_dir = command(api, &id, &format!("mkdir -p {WORK_DIR}"), None, 15, env.exec_wait.min(Duration::from_secs(10)), env.poll, Some(left()));
                let failed = match made_dir {
                    Ok(Ran::Done(done)) if done.get("exitCode").and_then(Value::as_i64) == Some(0) => None,
                    // Cut short by the wait alone (never refused, never
                    // failed): a healthy sandbox, said running unchecked as
                    // with too little of the wait left to begin it, never
                    // deleted. `exec` makes the folder before each command.
                    Ok(Ran::OutOfTime(_) | Ran::TimedOut { cut: true, .. }) => return running(&id),
                    Ok(Ran::Done(done)) => Some(format!("it exited {}", done.get("exitCode").map(Value::to_string).unwrap_or_else(|| "without a code".into()))),
                    Ok(Ran::TimedOut { .. }) => Some("it took too long".to_owned()),
                    Err(_) if ticket.is_cancelled() => return starting(&id),
                    Err(fail) => Some(fail.message),
                };
                let Some(why) = failed else {
                    return running(&id);
                };
                // Deleted (stopped first) before a fresh one is asked.
                (format!("boat.dev's sandbox {id} could not make {WORK_DIR}: {why}"), clean_up(&id))
            }
        };
        if let Err(undeleted) = cleaned {
            return kept(&id, &message, &undeleted);
        }
        if !again(attempt) {
            return Err(create_failed(message, attempt));
        }
        // That one sandbox failed: a fresh one, after a moment.
        api.pause(env.poll.min(left()));
    }
}

pub fn status(api: &Api, id: &str) -> Result<Value, Fail> {
    let got = get(api, id, REQUEST)?;
    let state = state_of(&got);
    // A deleted sandbox is gone, never `stopped`: a thread bound to it then
    // gets a fresh one instead of resuming what cannot be resumed.
    if gone_state(&state) {
        return Err(Fail::new(1, pill_sandbox_sdk::codes::NOT_FOUND, format!("boat.dev's sandbox {id} is {state}")));
    }
    Ok(json!({ "id": id, "state": spec_state(&state) }))
}

/// boat.dev's states of a sandbox it has deleted.
pub fn gone_state(state: &str) -> bool {
    state == "deleted"
}

/// How a command in the sandbox ended.
enum Ran {
    /// It ended: boat.dev's answer.
    Done(Value),
    /// It ran past its time and was stopped: what it had printed by then,
    /// the seconds it was given, and whether `call_budget` cut those short
    /// of the command's own.
    TimedOut { done: Value, given: u64, cut: bool },
    /// Not let finish for want of `call_budget` alone: a wait for a sandbox
    /// still being made that would run past it, too little of it left to
    /// ask, or a request let go at its end. What stopped it.
    OutOfTime(Fail),
}

/// Runs `line` in the sandbox and waits for it up to `budget_s`, asking
/// again for `retry_for` while the sandbox is still being made. A command is
/// never asked again once it may have run (a 503 may have run it).
///
/// With `call_budget` (all the call may take, [`Env::exec_budget`]), each
/// ask ends within what is left of it ([`command_times`]), and a wait to
/// ask again is never begun past it: one stopped so, or one too little of
/// it is left to ask in, or a request let go at its end, is
/// [`Ran::OutOfTime`], told apart from a refusal or a failure.
#[allow(clippy::too_many_arguments)]
fn command(api: &Api, id: &str, line: &str, stdin: Option<&str>, budget_s: u64, retry_for: Duration, poll: Duration, call_budget: Option<Duration>) -> Result<Ran, Fail> {
    let started = Instant::now();
    // All of `call_budget` is spent, or will be once `more` is waited.
    let spent = |more: Duration| call_budget.is_some_and(|budget| started.elapsed() + more + COMMAND_LEAST >= budget);
    loop {
        let waited = started.elapsed();
        let Some((timeout, within)) = command_times(budget_s, waited, call_budget) else {
            return Ok(Ran::OutOfTime(Fail::timeout(format!("the command was not run: too little of the {} s given was left", call_budget.unwrap_or_default().as_secs()))));
        };
        // `call_budget` gave the command less than its own time.
        let cut = timeout < budget_s.saturating_sub(waited.as_secs()).max(1);
        let mut body = json!({ "command": line, "timeoutSeconds": timeout });
        if let Some(stdin) = stdin {
            body["stdin"] = json!(stdin);
        }
        match api.call(Method::POST, &format!("/sandboxes/{}/commands", segment(id)), Some(&body), &[], within) {
            Ok(done) if done.get("timedOut").and_then(Value::as_bool) == Some(true) => return Ok(Ran::TimedOut { done, given: timeout, cut }),
            Ok(done) => return Ok(Ran::Done(done)),
            // boat.dev's own timeout: 408, with what the command printed.
            Err(err) if err.status() == Some(408) && err.code() == "command_timeout" => return Ok(Ran::TimedOut { done: err.body().cloned().unwrap_or(Value::Null), given: timeout, cut }),
            // Still being made, woken or updated: asked again, unless the
            // wait would run past `call_budget`. A refusal no wait gets
            // past is said at once.
            Err(err) if matches!(err.status(), Some(409 | 423 | 425)) && !refused_for_good(&err) && started.elapsed() < retry_for => {
                if spent(poll) {
                    return Ok(Ran::OutOfTime(err.into()));
                }
                api.pause(poll);
            }
            // Let go at the end of `call_budget`, not answered.
            Err(err) if err.is_network() && spent(Duration::ZERO) => return Ok(Ran::OutOfTime(err.into())),
            Err(err) => return Err(err.into()),
        }
    }
}

/// The least of a call's time a command is still asked in.
const COMMAND_LEAST: Duration = Duration::from_secs(1);

/// A command's own time (`timeoutSeconds`) and its HTTP request's, asked
/// `waited` into a command given `budget_s`. With `call_budget` (all the
/// call may take), both end within what is left of it, the command's a
/// margin before the request's (a third of what is left, 1 to 8 s), so
/// boat.dev answers that it timed out (`408 command_timeout`, or
/// `timedOut`) before the request is let go, and well before pill stops
/// waiting. None when less than [`COMMAND_LEAST`] is left. Without it,
/// `budget_s` less what was waited (5 s at least), and 15 s more for the
/// request.
pub fn command_times(budget_s: u64, waited: Duration, call_budget: Option<Duration>) -> Option<(u64, Duration)> {
    let own = budget_s.saturating_sub(waited.as_secs());
    let Some(budget) = call_budget else {
        let timeout = own.max(5);
        return Some((timeout, Duration::from_secs(timeout + 15)));
    };
    let left = budget.saturating_sub(waited);
    if left < COMMAND_LEAST {
        return None;
    }
    let left_s = left.as_secs();
    let margin = (left_s / 3).clamp(1, 8);
    let timeout = left_s.saturating_sub(margin).max(1).min(own.max(1));
    Some((timeout, Duration::from_secs(timeout + 15).min(left)))
}

/// The message of boat.dev's refusal, as it said it.
fn message_of(err: &ApiError) -> &str {
    match err {
        ApiError::Status { message, .. } => message,
        ApiError::Network { .. } | ApiError::Refused { .. } | ApiError::Cancelled { .. } => "",
    }
}

/// A `409` to a command that no wait gets past: a sandbox to be stopped
/// first, one not ready because it is stopped, archived or failed, or one
/// whose machine is not running because it stopped (`machine_not_running`:
/// "Sandbox bx_1 is stopped. Run `boat resume bx_1`, then retry."). Any
/// other conflict (still made, woken, updated) is asked again.
pub fn refused_for_good(err: &ApiError) -> bool {
    if err.status() != Some(409) {
        return false;
    }
    let message = message_of(err).to_ascii_lowercase();
    let for_good_state = NOT_READY_FOR_GOOD.iter().any(|state| message.contains(&format!("(state: {state})")));
    match err.code() {
        "sandbox_running_stop_first" => true,
        "sandbox_not_ready" => message.contains("is in error:") || for_good_state,
        // Stopped (or failed) under the command: no wait wakes it, only a
        // `resume`. One still booting says neither, and is asked again.
        "machine_not_running" => message.contains("boat resume") || message.contains("is in error:") || for_good_state || says_is_for_good(&message),
        _ => false,
    }
}

/// The message says `is <state>` for a state no wait leaves, as whole
/// words: "is stopped" is, "is transient" or "is stopping" is not.
fn says_is_for_good(message: &str) -> bool {
    let words: Vec<&str> = message.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.windows(2).any(|w| w[0] == "is" && NOT_READY_FOR_GOOD.contains(&w[1]))
}

/// boat.dev's refusal to stop a sandbox it is updating (`400 stop_failed`):
/// asked again once the update is done.
pub fn stop_refused_while_updating(err: &ApiError) -> bool {
    err.status() == Some(400) && err.code() == "stop_failed" && message_of(err).to_ascii_lowercase().contains(UPDATING)
}

/// Waits one poll before asking again, if `deadline` leaves time for it.
fn pause_within(api: &Api, env: &Env, deadline: &Deadline) -> bool {
    if deadline.left() < env.poll + Duration::from_millis(200) {
        return false;
    }
    api.pause(env.poll);
    true
}

fn truncated(done: &Value) -> bool {
    done.get("stdoutTruncated").and_then(Value::as_bool) == Some(true)
}

/// The line `exec` sends: the command in the work folder, made first if
/// it is not there yet (a sandbox `create` left `starting` has none), so it
/// never depends on boat.dev's `cwd` finding the folder.
///
/// boat.dev gives every command the sandbox's own token (`ASCII_TOKEN`),
/// with `noEnv` too: let go of first, so nothing the command starts has it,
/// or prints it with its environment.
pub fn exec_line(cmd: &[String]) -> String {
    format!("unset ASCII_TOKEN; mkdir -p {WORK_DIR} && cd {WORK_DIR} && {}", shell_line(cmd))
}

pub fn exec(api: &Api, env: &Env, id: &str, cmd: &[String], stdin: Option<Vec<u8>>) -> Result<Done, Fail> {
    let stdin = match stdin.filter(|s| !s.is_empty()) {
        Some(bytes) => Some(String::from_utf8(bytes).map_err(|_| Fail::new(1, "bad_stdin", "stdin is not UTF-8 text: boat.dev's commands take text"))?),
        None => None,
    };
    let ran = command(api, id, &exec_line(cmd), stdin.as_deref(), COMMAND_S, env.exec_wait, env.poll, env.exec_budget)?;
    let (done, timed_out) = match ran {
        Ran::Done(done) => (done, None),
        Ran::TimedOut { done, given, .. } => (done, Some(given)),
        Ran::OutOfTime(fail) => return Err(fail),
    };
    let text = |key: &str| done.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    let mut stderr = text("stderr");
    if truncated(&done) {
        stderr.push_str("\npill-sandbox-boat: the command's output was cut at boat.dev's limit\n");
    }
    let exit = if let Some(given) = timed_out {
        stderr.push_str(&format!("\npill-sandbox-boat: the command ran past {given} s and was stopped\n"));
        TIMED_OUT_EXIT
    } else {
        match (done.get("exitCode").and_then(Value::as_i64), done.get("signal").and_then(Value::as_i64)) {
            (Some(code), _) => exit_code(code),
            (None, Some(signal)) if signal > 0 => exit_code(-signal),
            _ => 1,
        }
    };
    Ok(Done::Passed { stdout: text("stdout").into_bytes(), stderr: stderr.into_bytes(), exit })
}

/// The shell line that prints the sandbox's work as a base64 gzipped tar:
/// nothing when there is no work folder, and a failing exit if packing it
/// fails (never a short archive).
pub fn sync_line() -> String {
    format!("d={WORK_DIR}; if [ ! -d \"$d\" ]; then exit 0; fi; tmp=$(mktemp) || exit 1; trap 'rm -f \"$tmp\"' EXIT; tar -C \"$d\" -czf \"$tmp\" . && base64 < \"$tmp\"")
}

pub fn sync(api: &Api, id: &str, to: &Path) -> Result<Value, Fail> {
    let done = match command(api, id, &sync_line(), None, COMMAND_S, Duration::from_secs(10), Duration::from_secs(2), None)? {
        Ran::Done(done) => done,
        Ran::TimedOut { .. } => return Err(Fail::new(1, "sync_failed", "packing the sandbox's work took too long")),
        // Never without a `call_budget`; said as it is all the same.
        Ran::OutOfTime(fail) => return Err(fail),
    };
    if let Some(code) = done.get("exitCode").and_then(Value::as_i64).filter(|c| *c != 0) {
        let said: String = done.get("stderr").and_then(Value::as_str).unwrap_or("").chars().take(400).collect();
        return Err(Fail::new(1, "sync_failed", format!("packing the sandbox's work exited {code}: {}", said.trim())));
    }
    if truncated(&done) {
        return Err(Fail::new(1, "sync_failed", "the sandbox's work exceeded boat.dev's command output limit"));
    }
    let packed: String = done.get("stdout").and_then(Value::as_str).unwrap_or("").chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let gz = base64::engine::general_purpose::STANDARD.decode(packed.as_bytes()).map_err(|err| Fail::new(1, "sync_failed", format!("the sandbox's work did not arrive whole: {err}")))?;
    std::fs::create_dir_all(to).map_err(|err| Fail::new(1, "sync_failed", format!("could not make {}: {err}", to.display())))?;
    let root = to.canonicalize().map_err(|err| Fail::new(1, "sync_failed", format!("{}: {err}", to.display())))?;
    let unpacked = untar::unpack_gz(&gz, &root).map_err(|err| Fail::new(1, "sync_failed", err.to_string()))?;
    Ok(json!({ "bytes": unpacked.bytes, "files": unpacked.files, "skipped": unpacked.skipped }))
}

fn stop_call(api: &Api, id: &str, within: Duration) -> Result<(), ApiError> {
    api.call(Method::POST, &format!("/sandboxes/{}/stop", segment(id)), Some(&json!({})), &[], within).map(|_| ())
}

fn gone(err: &ApiError) -> bool {
    matches!(err.status(), Some(404 | 410))
}

/// How many times in a row a stop refused `409` is asked again while a look
/// after it reads the sandbox active and not `updating`: boat.dev's update
/// may have ended between the two. The bound has a lasting `409` given back
/// promptly.
const ACTIVE_STOP_CONFLICT_RETRIES: u32 = 2;

/// Whether to ask a stop again after one more such `409` (`conflicts` in a
/// row before it): at once the first time, then a poll later, if `deadline`
/// leaves time for it.
fn ask_active_stop_again(api: &Api, conflicts: &mut u32, env: &Env, deadline: &Deadline) -> bool {
    *conflicts += 1;
    *conflicts <= ACTIVE_STOP_CONFLICT_RETRIES && (*conflicts == 1 || pause_within(api, env, deadline))
}

/// `stop` and `kill` alike call boat.dev's `/stop`: it stops the sandbox
/// and keeps its disk, so `stop`'s "work synced back" holds without a copy
/// (pill syncs before it asks, and the disk is still there after), save an
/// ephemeral job's ([`CreateOpts::ephemeral`]), which a stop erases. `kill`
/// differs only in taking a sandbox already gone (404 or 410) as stopped;
/// `stop` reports it not found.
/// A sandbox boat.dev is updating refuses its stop until the update is
/// done (`400 stop_failed`, or a `409` while it reads `updating`): asked
/// again within the call's time, never said stopped while it is active. A
/// `409` it reads active and not `updating` after is asked again
/// [`ACTIVE_STOP_CONFLICT_RETRIES`] times: the update may just have ended.
pub fn stop(api: &Api, env: &Env, id: &str, kill: bool) -> Result<Value, Fail> {
    let deadline = env.deadline(if kill { "kill" } else { "stop" });
    // The last refusal asked again: given back, never a bare `timeout`,
    // when the call's time runs out before the next ask. A stop asked and
    // not answered in its time is `network`.
    let mut refused: Option<ApiError> = None;
    let mut active_conflicts = 0;
    loop {
        let within = match deadline.request() {
            Ok(within) => within,
            Err(timeout) => return Err(refused.map(Fail::from).unwrap_or(timeout)),
        };
        match stop_call(api, id, within) {
            Ok(()) => break,
            // Already stopped, or gone: stopped is what was asked.
            Err(err) if kill && gone(&err) => break,
            Err(err) if stop_refused_while_updating(&err) => {
                active_conflicts = 0;
                if !pause_within(api, env, &deadline) {
                    return Err(err.into());
                }
                refused = Some(err);
            }
            Err(err) if err.status() == Some(409) => {
                let Ok(within) = deadline.request() else {
                    return Err(err.into());
                };
                let again = match get(api, id, within) {
                    Err(look) if kill && gone(&look) => break,
                    // Not known to have stopped: never said so.
                    Err(_) => false,
                    Ok(s) if !active(&s) => break,
                    Ok(s) if state_of(&s) == UPDATING => {
                        active_conflicts = 0;
                        pause_within(api, env, &deadline)
                    }
                    Ok(_) => ask_active_stop_again(api, &mut active_conflicts, env, &deadline),
                };
                if !again {
                    return Err(err.into());
                }
                refused = Some(err);
            }
            Err(err) => return Err(err.into()),
        }
    }
    Ok(json!({ "id": id, "state": "stopped" }))
}

pub fn destroy(api: &Api, env: &Env, id: &str) -> Result<Value, Fail> {
    destroy_by(api, env, id, env.deadline("destroy"))
}

/// `destroy` within `deadline`: `create` gives its failed sandboxes what is
/// left of its wait. boat.dev's delete is idempotent: a moment's trouble
/// (network, `502`-`504`) is asked again once, after a poll's pause.
fn destroy_by(api: &Api, env: &Env, id: &str, deadline: Deadline) -> Result<Value, Fail> {
    let path = format!("/sandboxes/{}", segment(id));
    let destroyed = || json!({ "id": id, "state": "destroyed" });
    // Only once a stop is accepted, or a look reads it no longer active.
    let mut stopped = false;
    let mut lost_once = false;
    // The newest refusal (of a delete, or of its stop): given back, never a
    // bare `timeout` or an older refusal, when the call's time runs out
    // before the next ask (spent by a pause, or by a stop slow to answer). A
    // stop asked and not answered in its time is `network`.
    let mut refused: Option<ApiError> = None;
    let within = |refused: &mut Option<ApiError>| deadline.request().map_err(|timeout| refused.take().map(Fail::from).unwrap_or(timeout));
    loop {
        let err = match api.call(Method::DELETE, &path, None, &[("X-Ascii-Confirm-Delete", id)], within(&mut refused)?) {
            Ok(_) => break,
            Err(err) if gone(&err) => break,
            Err(err) => err,
        };
        refused = Some(err.clone());
        if err.is_transient() && !lost_once {
            lost_once = true;
            api.pause(env.poll.min(deadline.left()));
            continue;
        }
        // It must stop first: stop it, then delete it once it has. One
        // boat.dev is updating refuses the stop until it is done: the stop
        // is asked again then.
        let must_stop = (err.status() == Some(409) || stop_refused_while_updating(&err)) && deadline.left() > Duration::from_secs(1);
        if !must_stop {
            return Err(err.into());
        }
        if stopped {
            api.pause(Duration::from_millis(500).min(deadline.left()));
            continue;
        }
        // Asked again here, with no delete between, while its `409` is
        // followed by a look that reads it active and not `updating`.
        let mut active_conflicts = 0;
        loop {
            match stop_call(api, id, within(&mut refused)?) {
                Ok(()) => stopped = true,
                Err(e) if gone(&e) => return Ok(destroyed()),
                // Refused while boat.dev updates it: the stop is asked again
                // once the update is done, as `stop` asks it, never taken for
                // stopped meanwhile.
                Err(e) if e.status() == Some(409) => {
                    // Out of time: the refusal given back, as `stop` gives it,
                    // never a bare `timeout`.
                    let Ok(look) = deadline.request() else {
                        return Err(e.into());
                    };
                    match get(api, id, look) {
                        Err(look) if gone(&look) => return Ok(destroyed()),
                        // Not known to have stopped: never taken for it.
                        Err(_) => return Err(e.into()),
                        Ok(s) if !active(&s) => stopped = true,
                        Ok(s) if state_of(&s) == UPDATING => {
                            refused = Some(e);
                            api.pause(env.poll.min(deadline.left()));
                        }
                        Ok(_) => {
                            if !ask_active_stop_again(api, &mut active_conflicts, env, &deadline) {
                                return Err(e.into());
                            }
                            refused = Some(e);
                            continue;
                        }
                    }
                }
                Err(e) if stop_refused_while_updating(&e) => {
                    refused = Some(e);
                    api.pause(env.poll.min(deadline.left()));
                }
                Err(e) => return Err(e.into()),
            }
            break;
        }
    }
    Ok(destroyed())
}

/// A warm base's `id` turned into the name boat.dev's `from` takes. An id
/// no base has is taken as a name: a base may be named so.
fn resolve_from(api: &Api, from: FromRef) -> Result<String, Fail> {
    match from {
        FromRef::Name(name) => Ok(name),
        FromRef::Id(id) => {
            let named = saved(api, REQUEST)?.iter().find(|s| snapshot_id(s).is_some_and(|x| x.eq_ignore_ascii_case(&id))).and_then(|s| s.get("name")).and_then(Value::as_str).map(str::to_owned);
            Ok(named.unwrap_or(id))
        }
    }
}

/// `endpoint`: a sandbox's port on an HTTPS URL, through boat.dev's
/// `POST /sandboxes/{id}/host`, within one call's time ([`Env::overall`]).
/// Private unless `public`: the URL then carries its key (`?_token=`), so
/// it is printed on stdout alone and every error is scrubbed of it.
///
/// `localhost: true` is asked first, so a service on `127.0.0.1` only (a
/// thread's `pill-node sandbox-server`) is reached in one request. boat.dev
/// relays such a port from the sandbox's own address, and refuses
/// `409 localhost_relay_failed` (`listen EADDRINUSE`) when that address
/// and port are taken already: by a service bound to `0.0.0.0`, or by the
/// relay itself, hosted before. Only then the port is looked up
/// (`GET /sandboxes/{id}/ports`): hosted with `localhost` already, its URL
/// is handed on as it is (never re-hosted, which would tear the relay
/// down); not hosted so, it is hosted again with `localhost: false`, for a
/// service on `0.0.0.0`. Unsure whether a relay is up, nothing is
/// re-hosted and the first refusal is given back, scrubbed: on a port
/// boat.dev never lists ([`UNLISTED_PORTS`]), with no look at all and a
/// hint to use another port; on a look that fails, or answers no `ports`
/// list; and once the call's time is spent, before the look or before the
/// second ask.
///
/// A route boat.dev holds stale for the port (`500 host_failed`, `Route
/// registration error: 409`) refuses every ask until it is taken down: it
/// is, once a call, and the port asked again ([`host_port`]). Any other
/// refusal is given back as it is.
pub fn endpoint(api: &Api, deadline: &Deadline, id: &str, port: u16, public: bool) -> Result<Value, Fail> {
    let mut repaired = false;
    let got = match host_port(api, deadline, deadline.request()?, id, port, true, public, &mut repaired) {
        Ok(got) => got,
        Err(HostRefused { fail: first, relay_in_use: true, .. }) => {
            if UNLISTED_PORTS.contains(&port) {
                // Never listed, so a relay there cannot be ruled out.
                return Err(Fail { message: format!("{}{UNLISTED_HINT}", first.message), ..first });
            }
            match hosted_on_localhost(api, deadline, id, port).map_err(|_| first.clone())? {
                // The relay is up: its URL, if it is one, and never a
                // re-host without `localhost`, which a `127.0.0.1` service
                // behind it would not answer.
                Some(entry) => return endpoint_answer(&entry, id, port, public, Some(first)),
                None => {
                    let within = deadline.request().map_err(|_| first)?;
                    host_port(api, deadline, within, id, port, false, public, &mut repaired).map_err(|refused| refused.fail)?
                }
            }
        }
        Err(refused) => return Err(refused.fail),
    };
    endpoint_answer(&got, id, port, public, None)
}

/// A refused `POST /sandboxes/{id}/host`: scrubbed, and what it says.
struct HostRefused {
    fail: Fail,
    relay_in_use: bool,
    route_conflict: bool,
}

impl From<ApiError> for HostRefused {
    fn from(err: ApiError) -> HostRefused {
        HostRefused { relay_in_use: relay_in_use(&err), route_conflict: route_conflict(&err), fail: scrub(err.into()) }
    }
}

/// `POST /sandboxes/{id}/host`, its first ask within `within`. Refused for
/// a stale route ([`route_conflict`]), the port is unhosted (`DELETE
/// /sandboxes/{id}/ports/{port}`; `404`, not hosted, is as good) and asked
/// once more, only if nothing was `repaired` in this call yet. The refusal
/// stands when the unhost fails, when the call's time is spent before the
/// unhost or the second ask, and on a port boat.dev keeps for itself
/// ([`UNLISTED_PORTS`]), never unhosted.
#[allow(clippy::too_many_arguments)]
fn host_port(api: &Api, deadline: &Deadline, within: Duration, id: &str, port: u16, localhost: bool, public: bool, repaired: &mut bool) -> Result<Value, HostRefused> {
    let path = format!("/sandboxes/{}/host", segment(id));
    let body = json!({ "port": port, "localhost": localhost, "public": public });
    let ask = |within: Duration| api.call(Method::POST, &path, Some(&body), &[], within).map_err(HostRefused::from);
    let first = match ask(within) {
        Err(refused) if refused.route_conflict && !*repaired && !UNLISTED_PORTS.contains(&port) => refused,
        other => return other,
    };
    *repaired = true;
    let Ok(within) = deadline.request() else { return Err(first) };
    match api.call(Method::DELETE, &format!("/sandboxes/{}/ports/{port}", segment(id)), None, &[], within) {
        Ok(_) => {}
        Err(err) if err.status() == Some(404) => {}
        Err(_) => return Err(first),
    }
    let Ok(within) = deadline.request() else { return Err(first) };
    ask(within)
}

/// A message scrubbed of the URL keys it may hold.
fn scrub(fail: Fail) -> Fail {
    Fail { message: redact_url_tokens(&fail.message), ..fail }
}

/// boat.dev could not relay a port to localhost because the sandbox's
/// address and port are taken (`409 localhost_relay_failed`, `EADDRINUSE`).
/// Without `EADDRINUSE` (an agent too old to relay at all), it is not.
fn relay_in_use(err: &ApiError) -> bool {
    let ApiError::Status { status: 409, code, message, .. } = err else { return false };
    let message = message.to_ascii_lowercase();
    code == "localhost_relay_failed" && (message.contains("eaddrinuse") || message.contains("address already in use"))
}

/// boat.dev's proxy holds a route for the port already, one it does not
/// answer on (`500 host_failed`, `Route registration error: 409`): left by
/// asks that raced, say. Asking again never clears it. Another failure of
/// its host (an expired certificate) is not one.
fn route_conflict(err: &ApiError) -> bool {
    let ApiError::Status { status: 500, code, message, .. } = err else { return false };
    let message = message.to_ascii_lowercase();
    code == "host_failed" && message.contains("route registration") && message.contains("409")
}

/// The port's entry in `GET /sandboxes/{id}/ports` when it is hosted with
/// `localhost`; `None` when it is not listed so, or boat.dev lists no
/// ports here (`404`, `405`, `410`, `501`). Any other failure is an error,
/// and so is an answer with no `ports` list: unsure whether a relay is up,
/// nothing is re-hosted.
fn hosted_on_localhost(api: &Api, deadline: &Deadline, id: &str, port: u16) -> Result<Option<Value>, Fail> {
    let got = match api.call(Method::GET, &format!("/sandboxes/{}/ports", segment(id)), None, &[], deadline.request()?) {
        Ok(got) => got,
        Err(err) if matches!(err.status(), Some(404 | 405 | 410 | 501)) => return Ok(None),
        Err(err) => return Err(scrub(err.into())),
    };
    let Some(ports) = got.get("ports").and_then(Value::as_array) else {
        return Err(Fail::new(1, "bad_answer", "boat.dev listed the sandbox's ports with no `ports` list"));
    };
    Ok(ports.iter().find(|p| p.get("port").and_then(Value::as_u64) == Some(u64::from(port)) && p.get("localhost").and_then(Value::as_bool) == Some(true)).cloned())
}

/// `endpoint`'s answer from what boat.dev said of the hosted port (`POST
/// /host`'s answer, or its `GET /ports` entry): an `https://` URL, private
/// only when boat.dev says so and the URL carries its key, and never a URL
/// that is not private for a port asked private. `relay` is the refusal a
/// listed relay stands for: a listed port with no URL, or private when
/// asked public, gives it back.
fn endpoint_answer(got: &Value, id: &str, port: u16, public: bool, relay: Option<Fail>) -> Result<Value, Fail> {
    let url = got.get("url").and_then(Value::as_str).unwrap_or("");
    if !url.starts_with("https://") || url.contains(char::is_whitespace) {
        return Err(relay.unwrap_or_else(|| Fail::new(1, "bad_answer", "boat.dev hosted the port and gave no https:// URL for it")));
    }
    // Private only when boat.dev says so and the URL carries its key: an
    // answer that says neither is not private.
    let (access, protected) = (got.get("access").and_then(Value::as_str), got.get("isProtected").and_then(Value::as_bool));
    let private = has_url_token(url) && (access == Some("private") || protected == Some(true)) && access != Some("public") && protected != Some(false);
    if !private && !public {
        // Never hand on a URL for a port asked private that is not.
        return Err(Fail::new(1, "not_private", format!("boat.dev did not host port {port} of {id} privately; host it private again before using it")));
    }
    if let Some(relay) = relay.filter(|_| private && public) {
        // A relay hosted private, asked public: it cannot be re-hosted
        // public while it holds the port, so the refusal stands.
        return Err(relay);
    }
    let answer = EndpointAnswer { url: url.to_owned(), port: Some(port), public: !private, headers: Default::default(), expires_at: None, lifetime: None };
    serde_json::to_value(answer).map_err(|err| Fail::new(1, "internal", err.to_string()))
}

/// `resume`: wakes a stopped sandbox from its snapshot and waits for it
/// to run. It looks first (`GET /sandboxes/{id}`): running is running,
/// waking is waited for, and a stopped sandbox is asked to resume
/// (`POST /sandboxes/{id}/resume`), one whose stop is still going too:
/// boat.dev ends the stop and gives the same machine back, where the stop
/// itself may take minutes (it saves the disk, and tries a failing save
/// again). A `409` or a `5xx` while that stop goes on is asked past, a
/// look before each ask, until an ask sent once the sandbox is stopped is
/// refused too. After a `sandbox_stopping` a `5xx` is given back at once,
/// and so is another `409` once a look reads the sandbox stopped. A moment's
/// trouble in the look that follows a `409` is asked past, never given back
/// at once.
/// Once boat.dev has said `409 sandbox_stopping`, only its `202` is
/// believed, never a look that reads running. A resume with no answer
/// (`network`) may have been taken: it looks before asking again, or after
/// a `sandbox_stopping` only asks again. From then until boat.dev takes one,
/// another `409` with the sandbox still stopped is asked past too, not given
/// back at once. When the call's time is up, the newest error asked past is
/// given back (that `network`, or a `409` that came after it), even if a
/// look has answered since. One that reads `updating` clears a refusal (it
/// was the update's), except after a resume lost to a network error: that
/// `network`, or the `409` after it, is kept, unless the look is the one
/// right after a `409`, which settles both. A `409` a stop was behind is
/// then coded `sandbox_stopping`, so the hub tries again ([`asked_past`]).
/// A sandbox that falls back
/// to stopped once it was waking is `resume_failed` (never by a look sent sooner
/// than a poll after the `202`, nor by one that still reads the stop the
/// `202` ended); a snapshot boat.dev
/// deleted (stopped 14 days or more) is `snapshot_expired`. A sandbox
/// boat.dev is updating is waited out, not taken for waking: running after
/// is running, stopped after is resumed. Still waking or updating when the
/// call's time is up: `starting`, and pill asks `status` after. Looks at a
/// waking sandbox are paced by [`Ramp`]; every ask is a whole poll apart.
/// Once running, a thread's sandbox ([`THREAD_LABEL`]) has its auto-stop
/// moved [`THREAD_TTL_S`] on, and any other the keep-alive time pill asked
/// (`PILL_SANDBOX_TTL_S`), if it asked one ([`resume_ttl_s`], [`extend_ttl`]):
/// a kept job's sandbox woken, or reused while it runs, is never stopped
/// under the job that wakes it.
/// A cold resume restores boat.dev's snapshot, which leaves out `/tmp`, `/var/tmp`, `/var/cache` and
/// `~/.cache` (bar `ms-playwright`, `deno`): those reset; `/home/user/work` and `~/.local/share` persist.
pub fn resume(api: &Api, env: &Env, id: &str) -> Result<Value, Fail> {
    enum Step {
        Look,
        Ask,
    }
    let deadline = Deadline::within(env.resume_wait, "resume");
    let path = format!("/sandboxes/{}/resume", segment(id));
    // A thread's sandbox, as the last look read its labels.
    let mut thread_s = false;
    let running = |thread_s: bool| {
        if let Some(ttl_s) = resume_ttl_s(thread_s, env.keep_alive_s) {
            extend_ttl(api, id, ttl_s, &deadline);
        }
        Ok(json!({ "id": id, "state": "running" }))
    };
    let failed = |sandbox: &Value| {
        let state = state_of(sandbox);
        let why: String = sandbox.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()).map(|e| format!(": {}", e.chars().take(300).collect::<String>())).unwrap_or_default();
        Err(Fail::new(1, "resume_failed", format!("boat.dev's sandbox {id} did not start again (it is {state}){why}")))
    };
    let mut step = Step::Look;
    // boat.dev took the resume (its `202`), or the sandbox was found waking.
    let mut waking = false;
    // boat.dev said `409 sandbox_stopping`, and has taken no resume since.
    let mut stopping = false;
    // A resume got no answer, and boat.dev has taken none since.
    let mut lost = false;
    // The newest error asked past (`sandbox_stopping`, no answer, or another
    // `409`), given back if it outlasts the call. No look that answers
    // clears it, but one that reads `updating`: right after a `409`, or with
    // no resume `lost`.
    let mut last_err: Option<Fail> = None;
    // The newest look's own trouble, until a look answers.
    let mut look_err: Option<Fail> = None;
    // The last look read `updating`: boat.dev's work on it, waited out.
    let mut updating = false;
    // The last look read a stop still going, or a resume was taken over one.
    let mut over_stop = false;
    // When boat.dev took the resume, until a look reads it waking.
    let mut taken: Option<Instant> = None;
    let mut ramp = Ramp::new(env.poll);
    // The pause before the next step: a whole poll unless said otherwise.
    let mut wait: Option<Duration> = None;
    loop {
        let out_of_time = |last_err: Option<Fail>| {
            if waking || updating {
                return Ok(json!({ "id": id, "state": "starting" }));
            }
            Err(last_err.unwrap_or_else(|| Fail::new(1, "timeout", format!("`resume` did not finish within {} ms", env.resume_wait.as_millis()))))
        };
        if let Some(pause) = wait {
            if deadline.left() < pause + Duration::from_millis(200) {
                return out_of_time(look_err.or(last_err));
            }
            api.pause(pause);
        }
        wait = Some(env.poll);
        let Ok(within) = deadline.request() else {
            return out_of_time(look_err.or(last_err));
        };
        match step {
            Step::Look => {
                // A slow look may read what was so when it was sent.
                let sent = Instant::now();
                let now = match get(api, id, within) {
                    Ok(now) => now,
                    // A moment's trouble: look again.
                    Err(err @ ApiError::Network { .. }) => {
                        look_err = Some(err.into());
                        continue;
                    }
                    Err(err) if err.status().is_some_and(|s| s >= 500) => continue,
                    Err(err) => return Err(err.into()),
                };
                thread_s = is_thread_s(&now);
                let state = state_of(&now);
                let stop_going = STOPPING.contains(&state.as_str());
                // A look that answers settles a look's trouble alone.
                look_err = None;
                updating = state == UPDATING;
                if RUNNING.contains(&state.as_str()) {
                    return running(thread_s);
                }
                // Updated: running again after, or stopped (then resumed).
                if updating {
                    // The update is what refused a resume, so that refusal
                    // is cleared, except after one lost to a network error:
                    // boat.dev may have taken it, so its error is kept.
                    if !lost {
                        last_err = None;
                    }
                    wait = Some(ramp.pause());
                    continue;
                }
                if STARTING.contains(&state.as_str()) {
                    waking = true;
                    (over_stop, taken) = (false, None);
                    wait = Some(ramp.pause());
                    continue;
                }
                // Deleted: gone, never failed, so a thread bound to it gets
                // a fresh sandbox instead of an error it cannot get past.
                if gone_state(&state) {
                    return Err(Fail::new(1, pill_sandbox_sdk::codes::NOT_FOUND, format!("boat.dev's sandbox {id} is {state}")));
                }
                if FAILED.contains(&state.as_str()) {
                    return failed(&now);
                }
                if waking {
                    // The resume just taken may not show yet, nor the end of
                    // the stop it was taken over.
                    if taken.is_some_and(|at| sent.duration_since(at) < env.poll) || (over_stop && stop_going) {
                        wait = Some(ramp.pause());
                        continue;
                    }
                    // Back to stopped.
                    return failed(&now);
                }
                // Stopped, or being stopped: a resume ends a stop.
                over_stop = stop_going;
                step = Step::Ask;
                wait = None;
            }
            Step::Ask => match api.call(Method::POST, &path, Some(&json!({})), &[], within) {
                Ok(got) => {
                    if RUNNING.contains(&state_of(sandbox_of(&got)).as_str()) {
                        return running(thread_s);
                    }
                    waking = true;
                    over_stop |= stopping;
                    taken = Some(Instant::now());
                    (stopping, lost) = (false, false);
                    last_err = None;
                    step = Step::Look;
                    ramp = Ramp::new(env.poll);
                    wait = Some(ramp.pause());
                }
                Err(err) if err.code() == "snapshot_data_expired" => {
                    return Err(Fail::new(1, "snapshot_expired", format!("boat.dev deleted the snapshot of {id} (stopped 14 days or more): it cannot be resumed")))
                }
                Err(err) if gone(&err) => return Err(err.into()),
                // Its stop holds the machine: ask again, believing nothing else.
                Err(err) if err.code() == "sandbox_stopping" => {
                    stopping = true;
                    last_err = Some(err.into());
                }
                // No answer: boat.dev may have taken it, so look before
                // asking again, unless a stop makes a look unbelievable.
                Err(err @ ApiError::Network { .. }) => {
                    lost = true;
                    last_err = Some(err.into());
                    if !stopping {
                        step = Step::Look;
                    }
                }
                // Another refusal: running or waking after all, or the refusal.
                Err(err) if err.status() == Some(409) => {
                    let over = over_stop || stopping;
                    let Ok(within) = deadline.request() else {
                        return out_of_time(Some(asked_past(err, over)));
                    };
                    let now = match get(api, id, within) {
                        Ok(now) => now,
                        // A moment's trouble: look again before anything else.
                        Err(look) if look.is_network() || look.status().is_some_and(|s| s >= 500) => {
                            last_err = Some(asked_past(err, over));
                            if !stopping {
                                step = Step::Look;
                            }
                            continue;
                        }
                        Err(look) => return Err(look.into()),
                    };
                    thread_s = is_thread_s(&now);
                    let state = state_of(&now);
                    if RUNNING.contains(&state.as_str()) {
                        return running(thread_s);
                    }
                    // Being updated: waited out, then looked at again.
                    if state == UPDATING {
                        updating = true;
                        (stopping, lost) = (false, false);
                        last_err = None;
                        step = Step::Look;
                        continue;
                    }
                    if !STARTING.contains(&state.as_str()) {
                        let stop_going = STOPPING.contains(&state.as_str());
                        // Refused by a stop that has ended since: asked again.
                        let stop_ended = over_stop && !stopping;
                        if !(lost || stop_going || stop_ended) || FAILED.contains(&state.as_str()) {
                            return Err(err.into());
                        }
                        // The lost resume may be what refuses this one, not
                        // yet shown, or the stop is, until it ends: look
                        // again, as after no answer.
                        last_err = Some(asked_past(err, over || stop_going));
                        if !stopping {
                            step = Step::Look;
                        }
                        continue;
                    }
                    waking = true;
                    (stopping, lost) = (false, false);
                    last_err = None;
                    step = Step::Look;
                }
                // Trouble while the stop goes on: it is waited out, a look
                // before each ask. Once stopped, or after a
                // `sandbox_stopping`, given back.
                Err(err) if over_stop && !stopping && err.status().is_some_and(|s| s >= 500) => {
                    last_err = Some(map_busy_503(err));
                    step = Step::Look;
                }
                Err(err) => return Err(map_busy_503(err)),
            },
        }
    }
}

/// A `409` on a resume, kept to be given back if the call's time runs out:
/// `sandbox_stopping` when a stop was behind it (`over_stop`), whatever code
/// boat.dev gave it, its message as boat.dev gave it.
fn asked_past(err: ApiError, over_stop: bool) -> Fail {
    let fail = Fail::from(err);
    if over_stop {
        return Fail { code: pill_sandbox_sdk::codes::SANDBOX_STOPPING.to_owned(), ..fail };
    }
    fail
}

/// Whether boat.dev's sandbox is a thread's: labelled [`THREAD_LABEL`].
fn is_thread_s(sandbox: &Value) -> bool {
    sandbox.get("labels").and_then(|l| l.get(THREAD_LABEL.0)).and_then(Value::as_str) == Some(THREAD_LABEL.1)
}

/// Moves a running sandbox's auto-stop `ttl_s` from now, never earlier
/// (`extendOnly`): a thread's a day from each wake, a kept job's the time
/// its next job asks. Refused past the free trial's most
/// ([`TRIAL_REFUSAL`]), it is asked once more at [`TRIAL_MOST_S`]. At most
/// a few seconds of what `resume` has left, and never its failure: any
/// other refusal or no answer leaves the sandbox as it was, which is said
/// on stderr with its id, unless nobody waits for the `resume` any more.
fn extend_ttl(api: &Api, id: &str, ttl_s: u64, deadline: &Deadline) {
    let path = format!("/sandboxes/{}", segment(id));
    // The refusal, if boat.dev refused it; none when it took it, or when
    // `resume` has no time left to ask.
    let refused = |ttl_s: u64| -> Option<ApiError> {
        let within = deadline.request().ok()?.min(Duration::from_secs(10));
        let body = json!({ "ttlSeconds": ttl_s, "extendOnly": true });
        api.call(Method::PATCH, &path, Some(&body), &[], within).err()
    };
    let mut left = refused(ttl_s);
    if ttl_s > TRIAL_MOST_S && left.as_ref().is_some_and(|err| err.code() == TRIAL_REFUSAL) {
        left = refused(TRIAL_MOST_S);
    }
    if let Some(err) = left.filter(|err| !err.is_cancelled()) {
        api.warn(&format!("sandbox {id}'s auto-stop was not moved on: {err}"));
    }
}

/// `warm list`, `warm save` and `warm delete`: boat.dev's saved snapshots.
fn warm(args: &[String], env: &Env) -> Result<Done, Fail> {
    let Some(sub) = args.first() else {
        return Err(Fail::usage("`warm` takes list, save or delete"));
    };
    let rest = &args[1..];
    match sub.as_str() {
        "list" => {
            let given = options(rest, &["--cursor"])?;
            warm_list(&env.api()?, option(&given, "--cursor")).map(Done::Json)
        }
        "save" => {
            let (before, id, more) = after_dashes(rest, "warm save")?;
            no_more(more, "warm save")?;
            let given = options(before, &["--name"])?;
            let name = base_name(option(&given, "--name").ok_or_else(|| Fail::usage("`warm save` needs `--name <base>`"))?)?;
            warm_save(&env.api()?, env, name, id).map(Done::Json)
        }
        "delete" => {
            let given = options(rest, &["--name", "--id"])?;
            match (option(&given, "--name"), option(&given, "--id")) {
                (Some(name), None) => warm_delete(&env.api()?, env, Base::Name(base_name(name)?)),
                (None, Some(id)) if uuid_shaped(id) => warm_delete(&env.api()?, env, Base::Id(id)),
                (None, Some(_)) => Err(Fail::invalid_input("`--id` is a warm base's id, as `warm list` shows it")),
                _ => Err(Fail::usage("`warm delete` takes `--name <base>` or `--id <id>`")),
            }
            .map(Done::Json)
        }
        other => Err(Fail::new(2, "unknown_command", format!("`warm {}` is not a command of this plugin", other.chars().take(80).collect::<String>()))),
    }
}

/// Every saved snapshot on the account: boat.dev's list is one page.
fn saved(api: &Api, within: Duration) -> Result<Vec<Value>, Fail> {
    let got = api.call(Method::GET, "/saved-snapshots", None, &[], within)?;
    match got.get("snapshots") {
        Some(Value::Array(items)) => Ok(items.clone()),
        _ => Err(Fail::new(1, "bad_answer", "boat.dev's list of saved snapshots is not a list")),
    }
}

fn snapshot_id(snapshot: &Value) -> Option<&str> {
    snapshot.get("snapshotId").and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// One saved snapshot as a warm base: `name`, `id`, `gb`, `saved_at`
/// (milliseconds since 1970, as pill's lists take times) and `state`
/// (`ready`, `saving` or `failed`).
pub fn base_item(snapshot: &Value) -> Option<Value> {
    let name = snapshot.get("name")?.as_str().filter(|n| !n.is_empty())?;
    let mut item = Map::new();
    item.insert("name".into(), json!(name));
    if let Some(id) = snapshot_id(snapshot) {
        item.insert("id".into(), json!(id));
    }
    if let Some(bytes) = snapshot.get("sizeBytes").and_then(Value::as_f64).filter(|b| b.is_finite() && *b > 0.0) {
        item.insert("gb".into(), json!((bytes / 1e7).round() / 100.0));
    }
    if let Some(at) = snapshot.get("createdAt").and_then(epoch_s).filter(|at| *at > 0) {
        item.insert("saved_at".into(), json!(at.saturating_mul(1000)));
    }
    // A state boat.dev adds later is not yet deployable: `saving`.
    let state = snapshot.get("status").and_then(Value::as_str).filter(|s| matches!(*s, "ready" | "saving" | "failed")).unwrap_or("saving");
    item.insert("state".into(), json!(state));
    Some(Value::Object(item))
}

/// boat.dev lists every saved snapshot at once: a page asked for by a
/// cursor is past the end.
pub fn warm_list(api: &Api, cursor: Option<&str>) -> Result<Value, Fail> {
    if cursor.is_some() {
        return Ok(json!({ "bases": [], "next": null }));
    }
    let bases: Vec<Value> = saved(api, REQUEST)?.iter().filter_map(base_item).collect();
    Ok(json!({ "bases": bases, "next": null }))
}

/// `warm save`: freezes a sandbox under a name (`POST /saved-snapshots`),
/// then waits for boat.dev's save to be `ready`: it answers `202` and
/// `saving` at once, and a running sandbox's capture takes minutes. A name
/// saved before is replaced once the new save is ready, so while one is
/// replaced the old one's `ready` is not taken for the new one's: it waits
/// to see `saving`, or a new `snapshotId`.
pub fn warm_save(api: &Api, env: &Env, name: &str, id: &str) -> Result<Value, Fail> {
    let deadline = Deadline::within(env.save_wait, "warm save");
    let snapshot_in = |v: &Value| v.get("snapshot").filter(|s| s.is_object()).cloned().unwrap_or(Value::Null);
    let path = format!("/saved-snapshots/{}", segment(name));
    let before: Option<String> = match api.call(Method::GET, &path, None, &[], deadline.request()?) {
        Ok(got) => snapshot_id(&snapshot_in(&got)).map(str::to_owned),
        Err(err) if gone(&err) || err.is_network() || err.status().is_some_and(|s| s >= 500) => None,
        Err(err) => return Err(err.into()),
    };
    let body = json!({ "sandboxId": id, "name": name });
    let mut snapshot = snapshot_in(&api.call(Method::POST, "/saved-snapshots", Some(&body), &[], deadline.request()?)?);
    // The save goes on past this call, however its time runs out from here.
    let still_saving = || Fail::new(1, "timeout", format!("`{name}` was still saving after {} s; `warm list` shows it once ready", env.save_wait.as_secs()));
    // `saving` seen on a look after the save began (not in its own answer).
    let mut saw_saving = false;
    loop {
        let new = before.is_none() || saw_saving || snapshot_id(&snapshot) != before.as_deref();
        match snapshot.get("status").and_then(Value::as_str) {
            Some("ready") if new => break,
            Some("failed") => {
                let why: String = snapshot.get("error").and_then(Value::as_str).unwrap_or("no reason given").chars().take(400).collect();
                return Err(Fail::new(1, "save_failed", format!("boat.dev could not save {id} as `{name}`: {why}")));
            }
            _ => {}
        }
        if !pause_within(api, env, &deadline) {
            return Err(still_saving());
        }
        // The pause may outlast its time on a busy machine.
        let within = deadline.request().map_err(|_| still_saving())?;
        match api.call(Method::GET, &path, None, &[], within) {
            Ok(now) => {
                snapshot = snapshot_in(&now);
                saw_saving |= snapshot.get("status").and_then(Value::as_str) == Some("saving");
            }
            Err(ApiError::Network { .. }) => {}
            Err(err) if err.status().is_some_and(|s| s >= 500) => {}
            Err(err) => return Err(err.into()),
        }
    }
    let mut item = base_item(&snapshot).unwrap_or_else(|| json!({}));
    item["name"] = json!(name);
    if let Some(map) = item.as_object_mut() {
        map.remove("state");
    }
    Ok(item)
}

/// A warm base `warm delete` is given.
pub enum Base<'a> {
    Name(&'a str),
    Id(&'a str),
}

/// `warm delete`: removes a saved snapshot by its name, or by its id looked
/// up to its name first. Sandboxes made from it keep running.
pub fn warm_delete(api: &Api, env: &Env, base: Base) -> Result<Value, Fail> {
    let deadline = env.deadline("warm delete");
    let name = match base {
        Base::Name(name) => name.to_owned(),
        Base::Id(id) => saved(api, deadline.request()?)?
            .iter()
            .find(|s| snapshot_id(s).is_some_and(|x| x.eq_ignore_ascii_case(id)))
            .and_then(|s| s.get("name"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| Fail::new(1, "not_found", format!("no warm base has the id {id}")))?,
    };
    api.call(Method::DELETE, &format!("/saved-snapshots/{}", segment(&name)), None, &[], deadline.request()?)?;
    Ok(json!({ "name": name, "deleted": true }))
}

/// stdin, when it is not a terminal: at most [`STDIN_MOST`] bytes.
pub fn read_stdin() -> Result<Option<Vec<u8>>, Fail> {
    pill_sandbox_sdk::args::read_stdin(STDIN_MOST)
}

/// Runs the plugin as a program would be run: the exit code to leave with.
pub fn main_with(args: &[String], env: &Env) -> i32 {
    if args == ["daemon"] {
        return daemon(env);
    }
    let secrets: Vec<&str> = env.token.as_deref().into_iter().collect();
    let result = run(args, env, &mut read_stdin);
    pill_sandbox_sdk::finish(result, &secrets, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_keeps_every_argument_whole() {
        let args: Vec<String> = ["sh", "-c", "echo out; echo 'err' >&2; exit 7", "", "a b"].iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(shell_line(&args), r#"sh -c 'echo out; echo '\''err'\'' >&2; exit 7' '' 'a b'"#);
    }

    #[test]
    fn an_assignment_is_never_a_bare_first_word() {
        let args: Vec<String> = ["FOO=bar", "env", "--x=1"].iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(shell_line(&args), "'FOO=bar' env '--x=1'");
    }

    #[test]
    fn exit_codes_never_turn_a_failure_into_success() {
        assert_eq!(exit_code(0), 0);
        assert_eq!(exit_code(7), 7);
        assert_eq!(exit_code(255), 255);
        assert_eq!(exit_code(256), 1);
        assert_eq!(exit_code(i64::MAX), 1);
        assert_eq!(exit_code(-9), 137);
        assert_eq!(exit_code(-15), 143);
        assert_eq!(exit_code(-1000), 255);
        assert_eq!(exit_code(i64::MIN), 1);
        assert_eq!(exit_code(i64::MIN + 1), 255);
    }

    #[test]
    fn create_failures_say_how_many_attempts_they_took() {
        let first = create_failed("boat.dev's sandbox bx_1 did not start (it is error)".into(), 1);
        assert_eq!((first.code.as_str(), first.message.as_str()), ("create_failed", "boat.dev's sandbox bx_1 did not start (it is error)"));
        let last = create_failed("boat.dev's sandbox bx_3 did not start (it is error)".into(), CREATE_ATTEMPTS);
        assert_eq!(last.message, "boat.dev's sandbox bx_3 did not start (it is error) (after 3 attempts)");
    }

    #[test]
    fn idempotency_keys_differ() {
        let (a, b) = (idempotency_key(), idempotency_key());
        assert_ne!(a, b);
        assert_eq!(a.len(), "pill-".len() + 32);
    }

    #[test]
    fn ids_are_checked() {
        assert!(sandbox_id("sbx_1").is_ok());
        assert!(sandbox_id("-x").is_err());
        assert!(sandbox_id("a\nb").is_err());
        assert!(sandbox_id("a\rb").is_err());
        assert!(sandbox_id("a\0b").is_err());
        assert!(sandbox_id("").is_err());
    }

    #[test]
    fn times_are_read() {
        assert_eq!(epoch_s(&json!("1970-01-01T00:00:00Z")), Some(0));
        assert_eq!(epoch_s(&json!("2026-11-25T10:00:00.123Z")), Some(1_795_600_800));
        assert_eq!(epoch_s(&json!("2026-11-25T14:00:00+04:00")), Some(1_795_600_800));
        assert_eq!(epoch_s(&json!(1_795_600_800_000i64)), Some(1_795_600_800));
        assert_eq!(epoch_s(&json!("yesterday")), None);
    }

    #[test]
    fn states_map_to_the_specs() {
        for s in ["provisioning", "init", "updating"] {
            assert_eq!(spec_state(s), "starting");
        }
        for s in ["ready", "running", "idle"] {
            assert_eq!(spec_state(s), "running");
        }
        for s in ["stopped", "stopping", "failed", "cancelled", "deleted", "archived"] {
            assert_eq!(spec_state(s), "stopped");
        }
        // `status` tells a deleted one `not_found`, never `stopped` (X3).
        assert!(gone_state("deleted"));
        for s in ["stopped", "stopping", "failed", "cancelled", "archived", "ready"] {
            assert!(!gone_state(s), "{s}");
        }
    }

    #[test]
    fn an_updating_sandbox_is_active_and_starting() {
        assert_eq!(spec_state("updating"), "starting");
        assert!(active(&json!({ "state": "updating" })));
        assert!(ACTIVE.contains(&UPDATING) && STARTING.contains(&UPDATING) && !RUNNING.contains(&UPDATING));
        // Every starting state is an active one.
        assert!(STARTING.iter().all(|s| ACTIVE.contains(s)));
    }

    fn refusal(status: u16, code: &str, message: &str) -> ApiError {
        ApiError::Status { provider: &api::BOAT, status, code: code.into(), message: message.into(), body: Value::Null }
    }

    #[test]
    fn a_key_still_minting_is_asked_again_and_calls_after_the_post_end_within_the_wait() {
        assert!(still_minting(&refusal(409, "idempotency_in_progress", "retry shortly with the same key")));
        // Another conflict on the key (its body differs), or the code on
        // another status, is a refusal passed on.
        assert!(!still_minting(&refusal(409, "idempotency_key_reused", "a different body")));
        assert!(!still_minting(&refusal(422, "idempotency_in_progress", "")));
        let s = Duration::from_secs;
        assert_eq!(after_post(REQUEST, s(170)), REQUEST);
        assert_eq!(after_post(REQUEST, s(7)), s(7));
        assert_eq!(after_post(REQUEST, Duration::ZERO), AFTER_POST_LEAST);
        assert_eq!(after_post(s(25), Duration::from_millis(300)), AFTER_POST_LEAST);
    }

    #[test]
    fn only_a_503_that_says_no_more_than_busy_is_overloaded() {
        for code in ["service_unavailable", "http_503", "Service_Unavailable", " HTTP_503 "] {
            let err = refusal(503, code, "Retry in a few minutes.");
            let verbatim = err.to_string();
            let fail = map_busy_503(err);
            assert_eq!((fail.exit, fail.code.as_str(), fail.message), (1, "overloaded", verbatim), "{code}");
        }
        // One that names its capacity, another status, and no answer at all
        // keep what they say.
        for (status, code) in [
            (503, "capacity_exhausted"),
            (503, "no_capacity"),
            (503, "unavailable"),
            (502, "http_502"),
            (504, "http_504"),
            (500, "service_unavailable"),
            (429, "service_unavailable"),
            (401, "unauthorized"),
        ] {
            let err = refusal(status, code, "no");
            let (fail, plain) = (map_busy_503(err.clone()), Fail::from(err));
            assert_eq!((fail.exit, fail.code, fail.message), (plain.exit, plain.code, plain.message), "{status} {code}");
        }
        assert_eq!(map_busy_503(ApiError::Network { provider: &api::BOAT, why: "reset".into() }).code, "network");
    }

    #[test]
    fn a_size_boat_dev_refuses_is_the_next_provider_s_to_try() {
        for (status, code) in [(403, "machine_class_plan_required"), (400, "type_too_small"), (409, "type_too_small"), (403, " Machine_Class_Plan_Required ")] {
            let err = refusal(status, code, "no");
            let fail = map_create_refusal(err.clone(), true);
            assert_eq!((fail.exit, fail.code.as_str(), fail.message), (1, "size_refused", err.to_string()), "{status} {code}");
            // No size asked for: the account's or the base's own fault.
            assert_eq!(map_create_refusal(err.clone(), false).code, Fail::from(err.clone()).code, "{status} {code}");
            // Nothing was made, unless an earlier answer was lost.
            assert_eq!(NotMade { err: err.clone(), unsure: false }.fail(true).code, "size_refused", "{status} {code}");
            assert_eq!(NotMade { err, unsure: true }.fail(true).code, "create_failed", "{status} {code}");
        }
        // Any other refusal of a sized `create` keeps what it says.
        for (status, code, said) in [(403, "plan_required", "unauthorized"), (403, "api_key_action_forbidden", "api_key_action_forbidden"), (429, "rate_limited", "rate_limited"), (422, "capacity_exhausted", "capacity_exhausted"), (503, "service_unavailable", "overloaded")] {
            assert_eq!(map_create_refusal(refusal(status, code, "no"), true).code, said, "{status} {code}");
        }
    }

    #[test]
    fn a_size_is_asked_by_size_or_by_an_image_that_names_one() {
        let sized = |size| CreateOpts { size, ..CreateOpts::default() };
        for (image, size, asked) in [
            ("default", None, None),
            ("ubuntu", None, None),
            ("large", None, Some("large")),
            ("default", Some("default"), Some("default")),
            ("ubuntu", Some("small"), Some("small")),
            ("large", Some("small"), Some("small")),
        ] {
            assert_eq!(asked_size(image, &sized(size)), asked, "{image} {size:?}");
        }
    }

    #[test]
    fn a_lost_post_is_asked_again_after_a_longer_pause_each_time() {
        let s = Duration::from_secs;
        assert_eq!((0..POST_REASKS).map(|used| reask_pause(s(2), used)).collect::<Vec<_>>(), [s(2), s(4)]);
        assert_eq!(reask_pause(Duration::MAX, 1), Duration::MAX);
    }

    #[test]
    fn looks_at_a_starting_sandbox_ramp_up_to_a_poll() {
        let ms = |ramp: &mut Ramp, n: usize| (0..n).map(|_| ramp.pause().as_millis()).collect::<Vec<_>>();
        let mut ramp = Ramp::new(Duration::from_secs(2));
        assert_eq!(ms(&mut ramp, 6), [250, 500, 1000, 2000, 2000, 2000]);
        // Never past a poll, however short or uneven.
        assert_eq!(ms(&mut Ramp::new(Duration::from_millis(10)), 3), [10, 10, 10]);
        assert_eq!(ms(&mut Ramp::new(Duration::from_millis(600)), 4), [250, 500, 600, 600]);
        // A look that failed: a whole poll from then on.
        let mut ramp = Ramp::new(Duration::from_secs(2));
        ramp.pause();
        ramp.back_off();
        assert_eq!(ms(&mut ramp, 2), [2000, 2000]);
    }

    #[test]
    fn a_command_s_conflict_is_waited_out_unless_no_wait_gets_past_it() {
        for (code, message) in [
            ("sandbox_running_stop_first", "stop it first"),
            ("sandbox_not_ready", "Sandbox is not ready (state: archived)"),
            ("sandbox_not_ready", "Sandbox is not ready (state: Stopped)"),
            ("sandbox_not_ready", "Sandbox is not ready (state: error)"),
            ("sandbox_not_ready", "Sandbox is not ready (state: failed)"),
            ("sandbox_not_ready", "Sandbox is not ready (state: cancelled)"),
            ("sandbox_not_ready", "Sandbox is not ready (state: deleted)"),
            ("sandbox_not_ready", "Sandbox sbx_1 is in error: disk lost"),
            // Stopped under the command: only a `resume` gets past it.
            ("machine_not_running", "Sandbox bx_1 is stopped. Run `boat resume bx_1`, then retry."),
            ("machine_not_running", "Sandbox bx_1 IS STOPPED"),
            ("machine_not_running", "run `boat resume bx_1` first"),
            ("machine_not_running", "Sandbox bx_1 is archived"),
            ("machine_not_running", "machine not running (state: failed)"),
            ("machine_not_running", "Sandbox bx_1 is in error: host lost"),
        ] {
            assert!(refused_for_good(&refusal(409, code, message)), "{code}: {message}");
        }
        for (status, code, message) in [
            (409, "sandbox_not_ready", "still provisioning"),
            (409, "sandbox_not_ready", "Sandbox is not ready (state: updating)"),
            (409, "sandbox_not_ready", "Sandbox is not ready (state: resuming)"),
            (409, "sandbox_starting", "starting"),
            (409, "sandbox_restoring", "restoring"),
            (409, "sandbox_resuming", "resuming"),
            (409, "sandbox_securing", "securing"),
            (409, "sandbox_stopping", "stopping"),
            (409, "conflict", "something else"),
            // A machine still booting, or one being stopped, is waited for.
            (409, "machine_not_running", "the machine is starting"),
            (409, "machine_not_running", "Sandbox bx_1 is stopping"),
            (409, "machine_not_running", "machine not running (state: resuming)"),
            (409, "machine_not_running", ""),
            // A state's name inside another word is no state.
            (409, "machine_not_running", "this error is transient"),
            (409, "machine_not_running", "this failed to start yet"),
            (409, "machine_not_running", "this archived cache"),
            (409, "machine_not_running", "Sandbox bx_1 is errored-out soon"),
            // Only a 409 is ever said at once.
            (423, "sandbox_running_stop_first", "locked"),
            (425, "sandbox_not_ready", "(state: archived)"),
        ] {
            assert!(!refused_for_good(&refusal(status, code, message)), "{status} {code}: {message}");
        }
    }

    #[test]
    fn resume_s_keep_alive_time_is_held_within_a_ttl_s_bounds() {
        assert_eq!(keep_alive_s(Some("5400")), Some(5400));
        assert_eq!(keep_alive_s(Some(" 4500 ")), Some(4500));
        assert_eq!(keep_alive_s(Some("60")), Some(TTL_LEAST_S));
        assert_eq!(keep_alive_s(Some("999999")), Some(TTL_MOST_S));
        for bad in [None, Some(""), Some("0"), Some("-5"), Some("soon"), Some("1.5")] {
            assert_eq!(keep_alive_s(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_thread_s_auto_stop_is_never_weakened_and_a_job_s_moves_only_when_asked() {
        assert_eq!(resume_ttl_s(true, None), Some(THREAD_TTL_S));
        assert_eq!(resume_ttl_s(true, Some(4500)), Some(THREAD_TTL_S));
        assert_eq!(resume_ttl_s(false, Some(4500)), Some(4500));
        assert_eq!(resume_ttl_s(false, None), None);
    }

    #[test]
    fn a_stop_refused_while_updating_is_asked_again() {
        assert!(stop_refused_while_updating(&refusal(400, "stop_failed", "Sandbox is updating")));
        assert!(stop_refused_while_updating(&refusal(400, "stop_failed", "cannot stop: UPDATING in progress")));
        assert!(!stop_refused_while_updating(&refusal(400, "stop_failed", "disk lost")));
        assert!(!stop_refused_while_updating(&refusal(409, "stop_failed", "Sandbox is updating")));
        assert!(!stop_refused_while_updating(&refusal(400, "invalid_request", "Sandbox is updating")));
    }

    #[test]
    fn a_list_item_has_the_declared_fields_alone() {
        let s = json!({ "id": "sbx_1", "state": "ready", "type": "large", "createdAt": "1970-01-01T00:01:00Z", "labels": { "pill.thread": "thr_1", "pill.project": "web", "other": "x" }, "sshEndpoint": "secret-ish" });
        assert_eq!(list_item(&s, 120).unwrap(), json!({ "id": "sbx_1", "thread": "thr_1", "project": "web", "kind": "job", "up_s": 60, "vcpu": 8, "mem_gb": 16 }));
    }

    /// A job's sandbox says its job; one from before jobs were labelled,
    /// that it is a job's; a thread's own neither, whatever it is labelled;
    /// one of nobody's nothing.
    #[test]
    fn a_list_item_says_a_job_s_sandbox_from_a_thread_s() {
        let item = |labels: Value| list_item(&json!({ "id": "sbx_1", "labels": labels }), 0).unwrap();
        assert_eq!(item(json!({ "pill.thread": "thr_1", "pill.job": "job_1" })), json!({ "id": "sbx_1", "thread": "thr_1", "job": "job_1", "kind": "job" }));
        assert_eq!(item(json!({ "pill.job": "job_1" })), json!({ "id": "sbx_1", "job": "job_1", "kind": "job" }));
        for unlabelled in [json!({ "pill.thread": "thr_1" }), json!({ "pill.thread": "thr_1", "pill.job": "" }), json!({ "pill.thread": "thr_1", "pill.job": 7 })] {
            assert_eq!(item(unlabelled), json!({ "id": "sbx_1", "thread": "thr_1", "kind": "job" }));
        }
        for thread_s in [json!({ "pill.thread": "thr_1", "pill.lifetime": "thread" }), json!({ "pill.thread": "thr_1", "pill.lifetime": "thread", "pill.job": "job_1" })] {
            assert_eq!(item(thread_s), json!({ "id": "sbx_1", "thread": "thr_1" }));
        }
        assert_eq!(item(json!({})), json!({ "id": "sbx_1" }));
        assert_eq!(item(json!({ "pill.thread": "" })), json!({ "id": "sbx_1" }));
        // Pill's own, of no thread: a warm base's staging, a smoke test.
        for own in ["pill-warm-staging", "pill-conformance", "x-thr_1"] {
            assert_eq!(item(json!({ "pill.thread": own })), json!({ "id": "sbx_1", "thread": own }));
        }
    }

    #[test]
    fn a_list_item_has_its_name_and_capacity() {
        let s = json!({ "id": "sbx_2", "name": "  build\u{7}-box \n", "state": "running", "type": "default" });
        assert_eq!(list_item(&s, 0).unwrap(), json!({ "id": "sbx_2", "name": "build-box", "vcpu": 4, "mem_gb": 8 }));
        for name in [json!(""), json!("   "), json!("\n\t"), json!(7), Value::Null] {
            let s = json!({ "id": "sbx_3", "name": name, "type": "small" });
            let item = list_item(&s, 0).unwrap();
            assert!(item.get("name").is_none(), "{item}");
            assert!(item.get("cpu").is_none() && item.get("ram_gb").is_none(), "capacity is never live use: {item}");
            assert_eq!((item["vcpu"].as_u64(), item["mem_gb"].as_u64()), (Some(2), Some(4)));
        }
        let long = "n".repeat(300);
        assert_eq!(list_item(&json!({ "id": "sbx_4", "name": long }), 0).unwrap()["name"].as_str().unwrap().len(), 120);
    }

    #[test]
    fn names_are_cut_by_characters_and_lose_hidden_ones() {
        let accented = clean_name(&"é".repeat(300));
        assert_eq!(accented.chars().count(), 120);
        assert!(accented.chars().all(|c| c == 'é'));
        // A cut that ends on a space loses it.
        let spaced = format!("{} tail", "a".repeat(119));
        assert_eq!(clean_name(&spaced), "a".repeat(119));
        assert_eq!(clean_name("  \u{202E}evil\u{200B}-box\u{2066}\u{FEFF} "), "evil-box");
        assert_eq!(clean_name("\u{200F}\u{202A}"), "");
    }

    #[test]
    fn boat_dev_s_own_capacity_comes_first() {
        let s = json!({ "id": "sbx_5", "type": "mystery", "vcpu": 6, "memoryGB": 12 });
        assert_eq!(list_item(&s, 0).unwrap(), json!({ "id": "sbx_5", "vcpu": 6, "mem_gb": 12 }));
        let s = json!({ "id": "sbx_6", "type": "large", "vcpu": 3.0, "memoryGB": 7.5 });
        assert_eq!(list_item(&s, 0).unwrap(), json!({ "id": "sbx_6", "vcpu": 3, "mem_gb": 7.5 }));
        // Missing, zero, negative or not a number: the size's, field by field.
        let s = json!({ "id": "sbx_7", "type": "default", "vcpu": 0, "memoryGB": "lots" });
        assert_eq!(list_item(&s, 0).unwrap(), json!({ "id": "sbx_7", "vcpu": 4, "mem_gb": 8 }));
        let s = json!({ "id": "sbx_8", "type": "small", "memoryGB": -2 });
        assert_eq!(list_item(&s, 0).unwrap(), json!({ "id": "sbx_8", "vcpu": 2, "mem_gb": 4 }));
        let s = json!({ "id": "sbx_9", "vcpu": null });
        assert_eq!(list_item(&s, 0).unwrap(), json!({ "id": "sbx_9" }));
    }

    #[test]
    fn describe_declares_v1_1_without_breaking_a_v1_hub() {
        let d = describe();
        assert_eq!(d["api"], 1);
        assert_eq!(d["create"], json!(["project", "ttl", "from", "inbound", "isolated", "size", "job", "ephemeral", "endpoint_port"]));
        assert_eq!(d["fields"]["warm_bases"], true);
        assert_eq!(d["capabilities"], json!({ "endpoint": true, "resume": true, "renew": true, "daemon": true, "upload_tar": true }));
        // A v1 hub refuses a `fields` key it does not know.
        const V1_FIELDS: [&str; 8] = ["active_count", "live_sandboxes", "warm_bases", "owning_thread", "age", "stop_action", "image", "resources"];
        assert!(d["fields"].as_object().unwrap().keys().all(|k| V1_FIELDS.contains(&k.as_str())));
    }

    #[test]
    fn describe_declares_boat_dev_s_sizes_v1_2() {
        let d = describe();
        assert_eq!(
            d["resources"],
            json!({
                "sizes": [
                    { "name": "small", "vcpu": 2, "ram_gb": 4 },
                    { "name": "default", "vcpu": 4, "ram_gb": 8 },
                    { "name": "large", "vcpu": 8, "ram_gb": 16 },
                    { "name": "xlarge", "vcpu": 16, "ram_gb": 32 }
                ],
                "default_vcpu": 4,
                "default_ram_gb": 8
            })
        );
        // CPU-only: no GPUs said, and no ceiling past the largest size.
        assert!(d["resources"].get("gpus").is_none() && d["resources"].get("max_vcpu").is_none());
        // Every size `describe` says is one `create --size` takes, and the reverse.
        for tier in d["resources"]["sizes"].as_array().unwrap() {
            let name = tier["name"].as_str().unwrap();
            assert_eq!(size(name).unwrap(), name);
            assert_eq!(resources(name), Some((tier["vcpu"].as_u64().unwrap(), tier["ram_gb"].as_u64().unwrap())));
        }
        // Typed, it reads back whole.
        let typed: Describe = serde_json::from_value(d.clone()).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(), d);
    }

    #[test]
    fn the_sizes_create_takes_are_the_sizes_it_has() {
        // Both ways: every name `--size` takes has its CPUs and RAM, and
        // every size boat.dev has is a name `--size` takes.
        let names: Vec<&str> = SIZES.iter().map(|(name, _, _)| *name).collect();
        assert_eq!(SIZE_NAMES.to_vec(), names);
        for name in SIZE_NAMES {
            assert!(resources(name).is_some() && size(name).is_ok(), "{name}");
        }
        assert!(SIZE_NAMES.contains(&DEFAULT_SIZE));
    }

    #[test]
    fn sizes_are_boat_dev_s() {
        for bad in ["", "medium", "LARGE", "large ", "2xlarge", "pill-rust", "default\n"] {
            let fail = size(bad).unwrap_err();
            assert_eq!((fail.exit, fail.code.as_str()), (2, "invalid_input"), "{bad:?}");
        }
        assert_eq!(size("xlarge").unwrap(), "xlarge");
    }

    #[test]
    fn size_wins_over_image() {
        let opts = |size, from| CreateOpts { size: Some(size), from, ..CreateOpts::default() };
        // A size asked is the size sent, whatever `--image` names.
        assert_eq!(create_body("pill-rust", "t", &opts("large", None))["type"], "large");
        assert_eq!(create_body("small", "t", &opts("xlarge", None))["type"], "xlarge");
        assert_eq!(create_body("large", "t", &opts("default", None))["type"], "default");
        // From a warm base too, `default` among them: never the base's own
        // size, which is had with no `--size`.
        for image in ["default", "large", "pill-rust"] {
            assert_eq!(create_body(image, "t", &opts("default", Some("pill-base")))["type"], "default", "{image}");
        }
        assert!(create_body("default", "t", &CreateOpts { from: Some("pill-base"), ..CreateOpts::default() }).get("type").is_none());
        assert_eq!(create_body("default", "t", &opts("small", Some("pill-base")))["type"], "small");
        // No `--size`: `--image` as before.
        assert_eq!(create_body("large", "t", &CreateOpts::default())["type"], "large");
    }

    #[test]
    fn ports_are_checked() {
        assert_eq!(port("1").unwrap(), 1);
        assert_eq!(port("41932").unwrap(), 41932);
        assert_eq!(port("65535").unwrap(), 65535);
        for bad in ["0", "65536", "70000", "", "x", "-1", "+80", "80.0", " 80"] {
            assert_eq!(port(bad).unwrap_err().code, "invalid_input", "{bad:?}");
        }
    }

    #[test]
    fn base_names_are_boat_dev_s() {
        let longest = "a".repeat(63);
        for ok in ["pill-base", "a", "0", "pill-node-v12", longest.as_str()] {
            assert!(base_name(ok).is_ok(), "{ok}");
        }
        let too_long = "a".repeat(64);
        for bad in ["", "-a", "A", "a_b", "a.b", "a b", "é", "latest", "new", too_long.as_str(), "a/b"] {
            assert_eq!(base_name(bad).unwrap_err().code, "invalid_input", "{bad:?}");
        }
    }

    #[test]
    fn from_takes_a_name_a_share_code_or_an_id() {
        assert_eq!(from_ref("pill-base").unwrap(), FromRef::Name("pill-base".into()));
        assert_eq!(from_ref("bsh_AbC123").unwrap(), FromRef::Name("bsh_AbC123".into()));
        assert_eq!(from_ref("7417BE09-d419-4ae0-b3fc-7f04a5a71ef1").unwrap(), FromRef::Id("7417be09-d419-4ae0-b3fc-7f04a5a71ef1".into()));
        for bad in ["", "Base", "../x", "bsh_a/b", "x y", "latest"] {
            assert_eq!(from_ref(bad).unwrap_err().code, "invalid_input", "{bad:?}");
        }
    }

    /// A sandbox's id is no warm base, and is refused saying so.
    #[test]
    fn from_ref_says_a_sandbox_id_is_no_warm_base() {
        for id in ["bx_988asqbx", "bx_"] {
            let why = from_ref(id).unwrap_err();
            assert_eq!(why.code, "invalid_input", "{id}");
            assert!(why.message.contains("not a sandbox id (`bx_...`)"), "{id}: {}", why.message);
        }
        let other = from_ref("Base").unwrap_err();
        assert!(!other.message.contains("sandbox id"), "{}", other.message);
    }

    #[test]
    fn inbound_modes_are_boat_dev_s() {
        assert_eq!(inbound_mode("boat-only").unwrap(), "boat-only");
        assert_eq!(inbound_mode("open").unwrap(), "open");
        for bad in ["", "closed", "BOAT-ONLY", "boat_only"] {
            assert_eq!(inbound_mode(bad).unwrap_err().code, "invalid_input");
        }
    }

    #[test]
    fn create_bodies() {
        let plain = create_body("large", "thr_1", &CreateOpts::default());
        assert_eq!(plain, json!({ "type": "large", "ttlSeconds": 86400, "name": "pill-thr_1", "labels": { "pill.thread": "thr_1", "pill.lifetime": "thread" } }));
        // A job's `--ttl` is asked as given, and its sandbox is not a thread's.
        let job = create_body("large", "thr_1", &CreateOpts { ttl_s: Some(4500), ..CreateOpts::default() });
        assert_eq!((&job["ttlSeconds"], &job["labels"]), (&json!(4500), &json!({ "pill.thread": "thr_1" })));
        assert!(is_thread_s(&plain) && !is_thread_s(&job));
        // A job named is labelled, and its sandbox never a thread's, with a
        // `--ttl` or without.
        for ttl_s in [Some(4500), None] {
            let named = create_body("large", "thr_1", &CreateOpts { ttl_s, job: Some("job_1"), ..CreateOpts::default() });
            assert_eq!(named["labels"], json!({ "pill.thread": "thr_1", "pill.job": "job_1" }));
            assert!(!is_thread_s(&named));
        }
        assert_eq!(create_body("ubuntu", "t", &CreateOpts::default())["type"], "default");
        let warm = create_body("ubuntu", "t", &CreateOpts { from: Some("pill-base"), inbound: Some("boat-only"), ..CreateOpts::default() });
        assert!(warm.get("type").is_none(), "from a base, its own size: {warm}");
        assert_eq!((&warm["from"], &warm["network"]), (&json!("pill-base"), &json!({ "inbound": "boat-only" })));
        let sized = create_body("small", "t", &CreateOpts { from: Some("pill-base"), ..CreateOpts::default() });
        assert_eq!(sized["type"], "small");
        assert!(sized.get("network").is_none() && sized.get("noEnv").is_none());
        // pill's default image asks no size: from a base, the base's.
        let inherit = create_body("default", "t", &CreateOpts { from: Some("pill-base"), ..CreateOpts::default() });
        assert!(inherit.get("type").is_none(), "{inherit}");
        // Isolated: no environment of the account; `keepFiles` never sent.
        let isolated = create_body("default", "t", &CreateOpts { from: Some("pill-base"), isolated: true, ..CreateOpts::default() });
        assert_eq!(isolated["noEnv"], true);
        assert!(isolated.get("keepFiles").is_none());
        assert_eq!(create_body("large", "t", &CreateOpts { isolated: true, ..CreateOpts::default() })["noEnv"], true);
        assert!(create_body("large", "t", &CreateOpts::default()).get("noEnv").is_none());
        // Ephemeral: no background snapshots, and nothing else changes.
        // Otherwise `snapshots` is never sent, and boat.dev's default holds.
        for opts in [CreateOpts::default(), CreateOpts { from: Some("pill-base"), isolated: true, ttl_s: Some(4500), job: Some("job_1"), ..CreateOpts::default() }] {
            let kept = create_body("large", "t", &opts);
            assert!(kept.get("snapshots").is_none(), "{kept}");
            let mut ephemeral = create_body("large", "t", &CreateOpts { ephemeral: true, ..opts });
            assert_eq!(ephemeral.as_object_mut().unwrap().remove("snapshots"), Some(json!(false)));
            assert_eq!(ephemeral, kept);
        }
    }

    #[test]
    fn only_a_taken_address_is_a_relay_in_use() {
        let refusal = |status: u16, code: &str, message: &str| ApiError::Status { provider: &api::BOAT, status, code: code.into(), message: message.into(), body: Value::Null };
        assert!(relay_in_use(&refusal(409, "localhost_relay_failed", "port 8088: listen EADDRINUSE: address already in use 192.168.122.33:8088")));
        assert!(relay_in_use(&refusal(409, "localhost_relay_failed", "Address already in use")));
        assert!(!relay_in_use(&refusal(409, "localhost_relay_failed", "Upgrade the sandbox agent")));
        assert!(!relay_in_use(&refusal(400, "localhost_relay_failed", "EADDRINUSE")));
        assert!(!relay_in_use(&refusal(409, "port_conflict", "EADDRINUSE")));
        assert!(!relay_in_use(&ApiError::Network { provider: &api::BOAT, why: "EADDRINUSE".into() }));
    }

    #[test]
    fn only_a_refused_route_registration_is_a_route_conflict() {
        assert!(route_conflict(&refusal(500, "host_failed", "Route registration error: 409")));
        assert!(route_conflict(&refusal(500, "host_failed", "ROUTE REGISTRATION ERROR: 409 Conflict")));
        assert!(!route_conflict(&refusal(500, "host_failed", "certificate has expired")));
        assert!(!route_conflict(&refusal(500, "host_failed", "Route registration error: 500")));
        assert!(!route_conflict(&refusal(409, "host_failed", "Route registration error: 409")));
        assert!(!route_conflict(&refusal(500, "internal", "Route registration error: 409")));
        assert!(!route_conflict(&ApiError::Network { provider: &api::BOAT, why: "Route registration error: 409".into() }));
    }

    #[test]
    fn url_tokens_are_hidden() {
        assert_eq!(redact_url_tokens("see https://a-3000.on.boat.dev?_token=s3cr3t&x=1 now"), "see https://a-3000.on.boat.dev?_token=[redacted]&x=1 now");
        assert_eq!(redact_url_tokens(r#""https://a?_token=abc" and https://b/?q=1&_token=def"#), r#""https://a?_token=[redacted]" and https://b/?q=1&_token=[redacted]"#);
        assert_eq!(redact_url_tokens("no token here, _token= alone"), "no token here, _token= alone");
        // Any case, and percent-encoded (a URL inside another's query).
        assert_eq!(redact_url_tokens("a?_TOKEN=Abc&b"), "a?_TOKEN=[redacted]&b");
        assert_eq!(redact_url_tokens("next=https%3A%2F%2Fa%3F_token%3Ds3cr3t%26x%3D1"), "next=https%3A%2F%2Fa%3F_token%3D[redacted]%26x%3D1");
        assert_eq!(redact_url_tokens("u=%5Ftoken%3Dabc and %5ftoken=def"), "u=%5Ftoken%3D[redacted] and %5ftoken=[redacted]");
        assert_eq!(redact_url_tokens("é _token=x é"), "é _token=[redacted] é");
        assert!(has_url_token("https://a?_token=x") && has_url_token("https://a?_Token%3Dx") && !has_url_token("https://a?token=x"));
    }

    #[test]
    fn a_call_s_time_bounds_its_waits() {
        let wait = Duration::from_secs(120);
        assert_eq!(within_call(wait, None), wait);
        assert_eq!(within_call(wait, Some(60)), Duration::from_secs(57));
        assert_eq!(within_call(wait, Some(600)), wait);
        assert_eq!(within_call(wait, Some(2)), Duration::from_secs(1));
        assert_eq!((call_timeout(Some(" 60 ")), call_timeout(Some("soon")), call_timeout(Some("0")), call_timeout(None)), (Some(60), None, None, None));
    }

    #[test]
    fn a_command_s_times_end_within_the_call_s() {
        // Given no time: 115 s, the request 15 s past it.
        assert_eq!(command_times(COMMAND_S, Duration::ZERO, None), Some((115, Duration::from_secs(130))));
        assert_eq!(command_times(COMMAND_S, Duration::from_secs(112), None), Some((5, Duration::from_secs(20))));
        // Given 60 s (57 s to answer in): the request by then, the command
        // a margin before it, so boat.dev says it timed out first.
        let (timeout, within) = command_times(COMMAND_S, Duration::ZERO, Some(Duration::from_secs(57))).unwrap();
        assert_eq!((timeout, within), (49, Duration::from_secs(57)));
        let (timeout, within) = command_times(COMMAND_S, Duration::from_secs(50), Some(Duration::from_secs(57))).unwrap();
        assert!(Duration::from_secs(timeout) < within && within <= Duration::from_secs(7), "{timeout} {within:?}");
        // Little left: still a second short of the request's end.
        assert_eq!(command_times(COMMAND_S, Duration::ZERO, Some(Duration::from_secs(3))), Some((2, Duration::from_secs(3))));
        // pill's shortest call (5 s, 2 s to answer in), a moment in: still
        // asked, for a second, its request ending by the call's.
        let (timeout, within) = command_times(COMMAND_S, Duration::from_millis(5), Some(Duration::from_secs(2))).unwrap();
        assert_eq!(timeout, 1);
        assert!(within > Duration::from_secs(1) && within <= Duration::from_secs(2), "{within:?}");
        // Too little: not asked.
        assert_eq!(command_times(COMMAND_S, Duration::from_millis(56_500), Some(Duration::from_secs(57))), None);
        // A long call keeps the command's own time.
        assert_eq!(command_times(COMMAND_S, Duration::ZERO, Some(Duration::from_secs(600))), Some((115, Duration::from_secs(130))));
    }

    #[test]
    fn a_saved_snapshot_is_a_warm_base() {
        let s = json!({ "name": "pill-base", "status": "ready", "sourceSandboxId": "bx_1", "snapshotId": "7417be09-d419-4ae0-b3fc-7f04a5a71ef1", "sizeBytes": 4_250_000_000u64, "createdAt": "1970-01-01T00:01:00Z" });
        assert_eq!(base_item(&s).unwrap(), json!({ "name": "pill-base", "id": "7417be09-d419-4ae0-b3fc-7f04a5a71ef1", "gb": 4.25, "saved_at": 60_000, "state": "ready" }));
        let saving = json!({ "name": "b", "status": "saving", "createdAt": "x" });
        assert_eq!(base_item(&saving).unwrap(), json!({ "name": "b", "state": "saving" }));
        assert!(base_item(&json!({ "status": "ready" })).is_none());
        // A time at or before 1970 is no time.
        assert!(base_item(&json!({ "name": "b", "createdAt": "1970-01-01T00:00:00Z" })).unwrap().get("saved_at").is_none());
        assert!(base_item(&json!({ "name": "b", "createdAt": i64::MAX })).unwrap()["saved_at"].is_number());
    }

    /// The sandbox's own token is gone from all a command starts; the rest
    /// of its environment is as it was, and a line with none set runs too.
    #[test]
    fn a_command_is_never_given_the_sandboxs_own_token() {
        let line = exec_line(&["sh".into(), "-c".into(), "echo \"${ASCII_TOKEN-gone} $LC_CTYPE $GIVEN\"; env | grep -c ASCII_TOKEN; exit 3".into()]);
        assert!(line.starts_with("unset ASCII_TOKEN; "), "{line}");
        let work = std::env::temp_dir().join(format!("pill-boat-line-{}", std::process::id()));
        let line = line.replace(WORK_DIR, work.to_str().unwrap());
        for token in [Some("a.made.up-token"), None] {
            let mut sh = std::process::Command::new("sh");
            sh.args(["-euc", &line]).env("LC_CTYPE", "C.UTF-8").env("GIVEN", "as it was").env_remove("ASCII_TOKEN");
            if let Some(token) = token {
                sh.env("ASCII_TOKEN", token);
            }
            let ran = sh.output().unwrap();
            assert_eq!(String::from_utf8_lossy(&ran.stdout), "gone C.UTF-8 as it was\n0\n", "{}", String::from_utf8_lossy(&ran.stderr));
            assert_eq!(ran.status.code(), Some(3), "its own exit code");
        }
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn errors_hide_the_key() {
        assert_eq!(redact("bad key boat_abcdef", Some("boat_abcdef")), "bad key [redacted]");
        assert_eq!(redact("x", None), "x");
    }
}
