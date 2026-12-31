//! Fly.io Sprites (`sprites.dev`, Sprites 2) as a pill sandbox provider.
//!
//! `pill-sandbox-sprites` speaks the Pill Sandbox Plugin API, v1 with the
//! v1.1 `endpoint` and `resume` and v1.2's resource catalog and
//! header-authenticated endpoints (`docs/pill-sandbox-plugin-spec.md`): one
//! command per call, one JSON object on stdout, and
//! `{"error": {"code", "message"}}` with a non-zero exit for anything that
//! did not work. Its token comes from `SPRITES_TOKEN` (or
//! `PILL_SANDBOX_CREDENTIAL`) and is never printed.
//!
//! How pill's commands map onto Sprites 2 (`Sprites-Api-Version:
//! 2026-12-01`):
//!
//! | pill | Sprites 2 |
//! | --- | --- |
//! | `create` | `POST /v1/sprites` (`start: true`, sprite-authenticated URLs, idle suspend) |
//! | `status`, `list`, `count` | `GET /v1/sprites/{name}`, `GET /v1/sprites?prefix=pill-` |
//! | `exec`, `sync` | `POST /v1/sprites/{name}/exec` (NDJSON, output as base64: the exact bytes); stdin through `PUT .../fs/write` into [`STDIN_DIR`] |
//! | `stop` | `POST .../suspend`: memory and processes kept, no compute billed |
//! | `kill` | `POST .../stop` (`force`): processes stopped now |
//! | `resume` | `POST .../start` |
//! | `destroy` | `DELETE /v1/sprites/{name}`, then looks until it is gone (a Sprite already gone is destroyed) |
//! | `endpoint` | a named service per port, sprite-authenticated, and a token narrowed to `service.proxy` in `headers` (never the provider's own: `not_private` where it cannot be narrowed) |
//!
//! A Sprite is named `pill-<12 hex>`, and that name is its id: short, so
//! its services' URLs stay within DNS's 63-character label (see
//! [`service_name`]). Its thread and project are in its labels. Warm bases are not offered: a Sprite's checkpoints belong to that
//! Sprite and go with it, where pill's warm bases outlive the sandbox they
//! were saved from.

pub mod api;
pub mod raw;

use api::{segment, ApiError, Client, Method};
use base64::Engine;
use pill_sandbox_sdk::args::{after_dashes, flag, no_more, option, options};
use pill_sandbox_sdk::deadline::{CREATE_WAIT, REQUEST, RESUME_WAIT};
use pill_sandbox_sdk::protocol::{Capabilities, Describe, DescribeResources, EndpointAnswer, Fields, SizeTier, API};
use pill_sandbox_sdk::util::{now_s, positive};
use pill_sandbox_sdk::{call_timeout, epoch_s, exit_code, failed_create, port, sandbox_id, shell_line, untar, within_call, Deadline, Done, Fail};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::Duration;

/// The name the token is declared under.
pub const KEY_VAR: &str = "SPRITES_TOKEN";
/// The name pill always gives the token.
pub const CREDENTIAL_VAR: &str = pill_sandbox_sdk::CREDENTIAL_VAR;
/// Where an account and its token are made.
pub const SETUP_URL: &str = "https://sprites.dev";
/// The folder `exec` runs in and `sync` copies back: under the home of the
/// base image's `sprite` user.
pub const WORK_DIR: &str = "/home/sprite/work";
/// Where `exec`'s stdin waits for its command: a folder the `sprite` user
/// makes (`0700`) in its own home. `fs/write` writes as root whatever it is
/// asked, so the file is root's; `sprite` reads it (`0644`, in a folder no
/// one else may enter) and, owning the folder, removes it. Never `/tmp`:
/// sticky, so root's file there could neither be kept private nor removed.
pub const STDIN_DIR: &str = "/home/sprite/.pill-stdin";
/// Every Sprite pill makes is named with it, and lists ask for it alone
/// (Sprites lists by name prefix; a Sprite pill made carries the `pill`
/// label too, and one without it is never pill's).
pub const NAME_PREFIX: &str = "pill-";
/// The label every Sprite pill makes carries.
pub const PILL_LABEL: &str = "pill";
/// The hex digits after [`NAME_PREFIX`] in a Sprite's name: 48 random bits,
/// unique enough (a name taken is passed over), and short (see
/// [`service_name`]).
pub const NAME_HEX: usize = 12;

/// Sprites' sizes as pill offers them, smallest first: each one's name,
/// vCPUs and GiB of RAM (`config.max_cpus`, `config.max_ram_gb`). CPU-only.
pub const SIZES: &[(&str, u32, u32); 4] = &[("small", 2, 4), ("default", 4, 8), ("large", 8, 16), ("xlarge", 8, 32)];
const SIZE_NAMES: [&str; 4] = [SIZES[0].0, SIZES[1].0, SIZES[2].0, SIZES[3].0];
/// The size a sandbox gets when it asks for none.
pub const DEFAULT_SIZE: &str = "default";
/// How long a Sprite may sit idle before it suspends itself (memory and
/// processes kept; a request wakes it).
pub const IDLE_SUSPEND_MS: u64 = 300_000;

/// The time `create` keeps to look for a Sprite whose create got no answer.
const LOOKUP_MARGIN: Duration = Duration::from_secs(3);
/// The most of stdin `exec` passes on (pill sends at most 4 MiB a call).
const STDIN_MOST: usize = 5 * 1024 * 1024;
/// How long a command may run (pill gives `exec` 120 s).
const COMMAND_S: u64 = 115;
/// The most of each of stdout and stderr `exec` keeps: what pill reads.
const EXEC_OUTPUT_MOST: u64 = 4 * 1024 * 1024;
/// The most a packed work tree may be: Sprites' own ceiling for one exec.
const SYNC_OUTPUT_MOST: u64 = 10 * 1024 * 1024;
/// All `stop`, `kill`, `destroy`, `count` and `endpoint` may take: pill
/// gives a read or a stop 30 s.
const OVERALL_MS: u64 = 25_000;
const CREATE_WAIT_MS: u64 = CREATE_WAIT.as_millis() as u64;
const RESUME_WAIT_MS: u64 = RESUME_WAIT.as_millis() as u64;
/// The exit code of a command stopped for running too long (as `timeout`).
pub const TIMED_OUT_EXIT: i32 = 124;

/// Sprites' states, as pill reads them.
const RUNNING: &[&str] = &["running"];
/// Loaded and running or waking in about a second: what `count` counts.
const ACTIVE: &[&str] = &["running", "warm"];
/// On its way up, by the runtime's own names (a start's `sprite_status`
/// lines, the changefeed). A Sprite's `status` is documented to say none of
/// them (`cold`, `warm`, `running`, `suspended`, `deleting`, `error`), so one
/// booting for the first time is told by [`state_of`] too.
const STARTING: &[&str] = &["booting", "repairing", "resuming", "waiting_for_image"];
/// How long after it was made a `cold` Sprite never seen running is still
/// booting: past pill's own wait for it (300 s), as a new image or a repair
/// may take minutes.
const FIRST_BOOT_MOST_S: i64 = 600;
/// Being deleted (Sprites 2 says `deleting` for a second or two before the
/// Sprite answers 404); the rest are kept should Sprites ever name a
/// deleted one: never a sandbox pill may still use.
const GONE: &[&str] = &["deleting", "deleted", "destroying", "destroyed", "terminated"];

/// Where the plugin runs: its environment, read once.
pub struct Env {
    pub token: Option<String>,
    pub base: String,
    /// The wait between looks while a Sprite starts.
    pub poll: Duration,
    /// All `create` may take, `resume`, and every short call.
    pub create_wait: Duration,
    pub resume_wait: Duration,
    pub overall: Duration,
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
            token: pill_sandbox_sdk::util::first_var(&[KEY_VAR, CREDENTIAL_VAR]),
            base: var("SPRITES_API_URL").unwrap_or_else(|| api::DEFAULT_URL.to_owned()),
            poll: millis("PILL_SANDBOX_SPRITES_POLL_MS", 1_000),
            create_wait: wait("PILL_SANDBOX_SPRITES_CREATE_WAIT_MS", CREATE_WAIT_MS, CREATE_WAIT_MS),
            resume_wait: wait("PILL_SANDBOX_SPRITES_RESUME_WAIT_MS", RESUME_WAIT_MS, OVERALL_MS),
            overall: within_call(millis("PILL_SANDBOX_SPRITES_DEADLINE_MS", OVERALL_MS), call_s),
        }
    }

    /// Every form of the token, never to be printed.
    pub fn secrets(&self) -> Vec<String> {
        self.token.as_deref().map(api::token_secrets).unwrap_or_default()
    }

    /// The token's identifying forms ([`api::identifying_secrets`]): what a
    /// successful answer hides, and what a narrowed copy must not hold.
    pub fn identifying_secrets(&self) -> Vec<String> {
        self.token.as_deref().map(api::identifying_secrets).unwrap_or_default()
    }

    fn client(&self) -> Result<Client, Fail> {
        let token = self.token.as_deref().ok_or_else(|| Fail::new(1, "no_credential", format!("no Sprites token: set {KEY_VAR} (or {CREDENTIAL_VAR})")))?;
        Client::new(&self.base, token).map_err(|why| Fail::new(1, "internal", why))
    }

    fn deadline(&self, what: &'static str) -> Deadline {
        Deadline::within(self.overall, what)
    }
}

/// `create --size`'s value: one of [`SIZES`].
pub fn size(raw: &str) -> Result<&'static str, Fail> {
    pill_sandbox_sdk::one_of("--size", raw, &SIZE_NAMES)
}

/// The vCPUs and GiB of RAM a size has.
pub fn resources(size: &str) -> Option<(u32, u32)> {
    SIZES.iter().find(|(name, _, _)| *name == size).map(|(_, cpu, ram)| (*cpu, *ram))
}

/// The sizes as `describe.resources` says them (v1.2). CPU-only: no `gpus`.
pub fn describe_resources() -> DescribeResources {
    let (default_vcpu, default_ram_gb) = resources(DEFAULT_SIZE).unwrap_or((4, 8));
    DescribeResources {
        sizes: SIZES.iter().map(|(name, cpu, ram)| SizeTier::new(name, *cpu, *ram)).collect(),
        default_vcpu: Some(default_vcpu),
        default_ram_gb: Some(default_ram_gb.into()),
        ..DescribeResources::default()
    }
}

/// The handshake: no network, no token needed.
pub fn describe() -> Value {
    let d = Describe {
        api: API,
        name: "sprites.dev".into(),
        secrets: vec![KEY_VAR.into()],
        setup_url: Some(SETUP_URL.into()),
        create: ["project", "size"].map(String::from).to_vec(),
        fields: Fields { active_count: true, live_sandboxes: true, owning_thread: true, image: false, age: true, resources: true, stop_action: true, warm_bases: false },
        capabilities: Some(Capabilities { endpoint: true, resume: true, closed_inbound: None, bind_all_interfaces: false, endpoint_revoke: false, renew: false, ..Capabilities::default() }),
        resources: Some(describe_resources()),
        tier: None,
    };
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// The spec's state for one of Sprites'.
pub fn spec_state(status: &str) -> &'static str {
    if RUNNING.contains(&status) {
        "running"
    } else if STARTING.contains(&status) {
        "starting"
    } else {
        "stopped"
    }
}

/// The spec's state of a Sprite at `now` (seconds since 1970). One still
/// booting for the first time is `starting`, never `stopped`, which pill
/// would give up on in seconds: pill makes each with `start: true`, so one
/// that is `cold`, was never seen running (`last_running_at`), names no
/// `stop_reason` or `last_error` (its boot failed) and was made within
/// [`FIRST_BOOT_MOST_S`] has yet to come up.
pub fn state_of(sprite: &Value, now: i64) -> &'static str {
    let status = status_of(sprite);
    let said = |key: &str| sprite.get(key).is_some_and(|v| !v.is_null() && v.as_str() != Some(""));
    let young = || made_at(sprite).is_some_and(|made| now.saturating_sub(made) < FIRST_BOOT_MOST_S);
    if status == "cold" && !["last_running_at", "stop_reason", "last_error", "last_error_message"].into_iter().any(said) && young() {
        "starting"
    } else {
        spec_state(&status)
    }
}

/// When a Sprite was made (seconds since 1970), by whichever of its two
/// times can be read.
fn made_at(sprite: &Value) -> Option<i64> {
    ["created_at_ms", "created_at"].into_iter().find_map(|key| sprite.get(key).and_then(epoch_s))
}

fn status_of(sprite: &Value) -> String {
    sprite.get("status").and_then(Value::as_str).unwrap_or("").to_owned()
}

/// What may stand in a label: letters, digits and `_` kept, anything else
/// one `-`, never two together.
fn slug(raw: &str, most: usize) -> String {
    let mut out = String::new();
    for c in raw.chars() {
        let kept = if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' };
        if kept == '-' && (out.is_empty() || out.ends_with('-')) {
            continue;
        }
        out.push(kept);
        if out.len() >= most {
            break;
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// A Sprite's name: [`NAME_PREFIX`] and `suffix` ([`NAME_HEX`] lowercase
/// hex), and nothing of its thread, which would make its services' URLs
/// too long to resolve (see [`service_name`]). The thread and project are
/// in its [`labels`], where `list` reads them.
pub fn sprite_name(suffix: &str) -> String {
    format!("{NAME_PREFIX}{suffix}")
}

/// A new Sprite name.
fn new_sprite_name() -> String {
    sprite_name(&pill_sandbox_sdk::util::idempotency_key("")[..NAME_HEX])
}

/// The labels a Sprite pill makes carries: `pill`, and its thread and
/// project, read back by `list` for `owning_thread`.
pub fn labels(thread: &str, project: Option<&str>) -> Vec<String> {
    let mut out = vec![PILL_LABEL.to_owned(), format!("pill-thread-{}", slug(thread, 100))];
    if let Some(p) = project.map(|p| slug(p, 100)).filter(|p| !p.is_empty()) {
        out.push(format!("pill-project-{p}"));
    }
    out
}

/// The body `create` sends.
pub fn create_body(name: &str, thread: &str, project: Option<&str>, size: &str) -> Value {
    let (cpus, ram) = resources(size).or_else(|| resources(DEFAULT_SIZE)).unwrap_or((4, 8));
    json!({
        "name": name,
        "labels": labels(thread, project),
        "start": true,
        // Its URLs take a token: none is ever public unless asked.
        "url_settings": { "auth": "sprite" },
        "config": { "max_cpus": cpus, "max_ram_gb": ram, "auto_idle": "suspend", "idle_timeout_ms": IDLE_SUSPEND_MS },
    })
}

fn labels_of(sprite: &Value) -> Vec<&str> {
    sprite.get("labels").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

/// Whether a Sprite is one pill made: named with [`NAME_PREFIX`] and
/// carrying the [`PILL_LABEL`] label.
pub fn is_pills(sprite: &Value) -> bool {
    sprite.get("name").and_then(Value::as_str).is_some_and(|n| n.starts_with(NAME_PREFIX)) && labels_of(sprite).contains(&PILL_LABEL)
}

/// One Sprite as `list` shows it: the declared fields alone.
pub fn list_item(sprite: &Value, now: i64) -> Option<Value> {
    let id = sprite.get("name")?.as_str()?;
    sandbox_id(id).ok()?;
    let mut item = Map::new();
    item.insert("id".into(), json!(id));
    let labels = labels_of(sprite);
    for (prefix, key) in [("pill-thread-", "thread"), ("pill-project-", "project")] {
        if let Some(v) = labels.iter().find_map(|l| l.strip_prefix(prefix)).filter(|v| !v.is_empty()) {
            item.insert(key.into(), json!(v));
        }
    }
    if let Some(created) = made_at(sprite) {
        item.insert("up_s".into(), json!((now - created).max(0)));
    }
    let config = sprite.get("config");
    if let Some(cpu) = positive(config.and_then(|c| c.get("max_cpus"))) {
        item.insert("vcpu".into(), cpu);
    }
    if let Some(ram) = positive(config.and_then(|c| c.get("max_ram_gb"))) {
        item.insert("mem_gb".into(), ram);
    }
    Some(Value::Object(item))
}

/// Runs one command. `stdin` is read by `exec` alone.
pub fn run(args: &[String], env: &Env, stdin: &mut dyn FnMut() -> Result<Option<Vec<u8>>, Fail>) -> Result<Done, Fail> {
    let Some(command) = args.first() else {
        return Err(Fail::usage("name a command: describe, count, list, create, status, exec, sync, stop, kill, destroy, endpoint or resume"));
    };
    let rest = &args[1..];
    match command.as_str() {
        "describe" => Ok(Done::Json(describe())),
        "warm" => Err(Fail::unsupported("sprites.dev keeps no warm bases: a Sprite's checkpoints go with the Sprite")),
        "endpoint" => {
            let (before, id, more) = after_dashes(rest, "endpoint")?;
            let opts: Vec<String> = before.iter().chain(more).cloned().collect();
            let (valued, public) = flag(&opts, "--public")?;
            let given = options(&valued, &["--port"])?;
            let port = port(option(&given, "--port").ok_or_else(|| Fail::usage("`endpoint` needs `--port <p>`"))?)?;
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
            let given = options(rest, &["--image", "--thread", "--project", "--size"])?;
            let image = option(&given, "--image").ok_or_else(|| Fail::usage("`create` needs `--image`"))?;
            let thread = option(&given, "--thread").ok_or_else(|| Fail::usage("`create` needs `--thread`"))?;
            // v1.2 `--size` wins; else an `--image` that names a size; else the default.
            let size = match option(&given, "--size") {
                Some(s) => size(s)?,
                None => SIZE_NAMES.iter().copied().find(|s| *s == image).unwrap_or(DEFAULT_SIZE),
            };
            create(&env.client()?, env, thread, option(&given, "--project"), size).map(Done::Json)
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

fn sprite_path(id: &str) -> String {
    format!("/v1/sprites/{}", segment(id))
}

fn gone(err: &ApiError) -> bool {
    matches!(err.status(), Some(404 | 410))
}

fn get(c: &Client, id: &str, within: Duration) -> Result<Value, ApiError> {
    c.call(Method::GET, &sprite_path(id), None, within)
}

/// One page of pill's Sprites, and the token of the next.
fn page(c: &Client, cursor: Option<&str>, within: Duration) -> Result<(Vec<Value>, Option<String>), Fail> {
    let mut path = format!("/v1/sprites?prefix={}&max_results=200", api::query(NAME_PREFIX));
    if let Some(cursor) = cursor {
        path.push_str("&continuation_token=");
        path.push_str(&api::query(cursor));
    }
    let got = c.call(Method::GET, &path, None, within)?;
    let Some(Value::Array(items)) = got.get("sprites") else {
        return Err(Fail::bad_answer("sprites.dev's list of Sprites is not a list"));
    };
    let more = got.get("has_more").and_then(Value::as_bool).unwrap_or(true);
    let next = got
        .get("next_continuation_token")
        .or_else(|| got.get("pagination").and_then(|p| p.get("next_page_token")))
        .and_then(Value::as_str)
        .filter(|t| more && !t.is_empty())
        .map(str::to_owned);
    // A Sprite pill did not make is never pill's, whatever the prefix matched.
    let mine = items.iter().filter(|s| is_pills(s)).cloned().collect();
    Ok((mine, next))
}

pub fn count(c: &Client, env: &Env) -> Result<Value, Fail> {
    let deadline = env.deadline("count");
    let (mut n, mut cursor) = (0u64, None::<String>);
    for _ in 0..500 {
        let (items, next) = page(c, cursor.as_deref(), deadline.request()?)?;
        let now = now_s();
        n += items.iter().filter(|s| ACTIVE.contains(&status_of(s).as_str()) || state_of(s, now) == "starting").count() as u64;
        match next {
            Some(next) if Some(&next) != cursor.as_ref() => cursor = Some(next),
            _ => return Ok(json!({ "active": n })),
        }
    }
    Err(Fail::timeout("sprites.dev's list of Sprites did not end within 500 pages"))
}

/// Every Sprite pill made that is not being deleted: suspended and
/// stopped ones too, so none is left unseen (they keep their disks).
pub fn list(c: &Client, cursor: Option<&str>) -> Result<Value, Fail> {
    let (items, next) = page(c, cursor, REQUEST)?;
    let now = now_s();
    let sandboxes: Vec<Value> = items.iter().filter(|s| !GONE.contains(&status_of(s).as_str())).filter_map(|s| list_item(s, now)).collect();
    Ok(json!({ "sandboxes": sandboxes, "next": next }))
}

/// A Sprite being deleted is `not_found`, as one already gone: never
/// `stopped`, which pill would keep (and resume).
pub fn status(c: &Client, id: &str) -> Result<Value, Fail> {
    let got = get(c, id, REQUEST)?;
    let state = status_of(&got);
    if GONE.contains(&state.as_str()) {
        return Err(being_deleted(id));
    }
    Ok(json!({ "id": id, "state": state_of(&got, now_s()) }))
}

fn being_deleted(id: &str) -> Fail {
    Fail::new(1, pill_sandbox_sdk::codes::NOT_FOUND, format!("sprites.dev's Sprite {id} is being deleted"))
}

/// A create refused because the plan runs no more Sprites at once: the
/// spec's `capacity_exhausted`, so the hub tries elsewhere.
fn create_fail(err: ApiError) -> Fail {
    if api::AT_CAPACITY.contains(&err.code()) {
        return Fail::new(1, pill_sandbox_sdk::codes::CAPACITY_EXHAUSTED, err.to_string());
    }
    err.into()
}

/// Whether a request that got no answer may have reached Sprites all the
/// same: no answer in time, or a gateway's (502-504). A connection never
/// made did not.
fn maybe_sent(err: &ApiError) -> bool {
    match err {
        ApiError::Network { why, .. } => why.starts_with("no answer within"),
        _ => matches!(err.status(), Some(502..=504)),
    }
}

/// `create`: a Sprite for `thread`, waited for until it runs. Still on its
/// way when the time is up: `starting`. One that failed is deleted, and one
/// that could not be deleted is `starting` too, for pill to destroy.
pub fn create(c: &Client, env: &Env, thread: &str, project: Option<&str>, size: &str) -> Result<Value, Fail> {
    let secrets = env.secrets();
    let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let deadline = Deadline::within(env.create_wait, "create").with_request(env.create_wait);
    let said = |id: &str, state: &str| json!({ "id": id, "state": state, "image": size });
    let mut name = new_sprite_name();
    // Names taken by others (409) are passed over twice at most; a request
    // with no answer is asked again once, under the same name.
    let (mut renamed, mut asked_again) = (0, false);
    let made = loop {
        let body = create_body(&name, thread, project, size);
        // Time is kept to look for it after, should the answer not come.
        let within = deadline.request()?.saturating_sub(LOOKUP_MARGIN).max(Duration::from_secs(1));
        match c.call(Method::POST, "/v1/sprites", Some(&body), within) {
            Ok(made) => break made,
            // Our own name taken after a lost answer: that ask made it.
            Err(err) if err.status() == Some(409) && asked_again && err.code() == "already_exists" => break get(c, &name, deadline.request()?).map_err(create_fail)?,
            // Taken by another, or still being deleted: another name.
            Err(err) if err.status() == Some(409) && renamed < 2 => {
                renamed += 1;
                name = new_sprite_name();
            }
            // No answer: it may have been made all the same. Look first; a
            // Sprite that may be being made is `starting` under its name
            // (pill asks `status`, and destroys it), never an orphan.
            Err(err) if err.is_transient() => {
                let look = match deadline.request() {
                    Ok(within) => get(c, &name, within),
                    Err(_) if maybe_sent(&err) => return Ok(said(&name, "starting")),
                    Err(fail) => return Err(fail),
                };
                match look {
                    Ok(found) => break found,
                    Err(look) if gone(&look) && !asked_again => {
                        asked_again = true;
                        std::thread::sleep(env.poll.min(deadline.left()));
                    }
                    Err(look) if gone(&look) => return Err(create_fail(err)),
                    Err(_) if maybe_sent(&err) => return Ok(said(&name, "starting")),
                    Err(_) => return Err(create_fail(err)),
                }
            }
            Err(err) => return Err(create_fail(err)),
        }
    };
    let id = made.get("name").and_then(Value::as_str).unwrap_or(&name).to_owned();
    sandbox_id(&id).map_err(|_| Fail::bad_answer("sprites.dev gave a name pill cannot pass on"))?;
    // It failed: deleted (one already gone is), else kept as `starting`.
    let failed = |fail: Fail| {
        let deleted = match c.call(Method::DELETE, &sprite_path(&id), None, deadline.cleanup()) {
            Err(err) if !gone(&err) => Err(Fail::from(err)),
            _ => Ok(()),
        };
        failed_create(said(&id, "starting"), fail, deleted, &held)
    };
    let mut state = status_of(&made);
    while !RUNNING.contains(&state.as_str()) {
        if state == "error" || GONE.contains(&state.as_str()) {
            let why = made.get("last_error_message").or_else(|| made.get("last_error")).and_then(Value::as_str).map(|e| format!(": {}", cut(e, 300, &held))).unwrap_or_default();
            return failed(Fail::new(1, pill_sandbox_sdk::codes::CREATE_FAILED, format!("sprites.dev's Sprite {id} did not start (it is {state}){why}")));
        }
        if deadline.left() < env.poll + Duration::from_millis(500) {
            return Ok(said(&id, "starting"));
        }
        std::thread::sleep(env.poll);
        let Ok(within) = deadline.request() else {
            return Ok(said(&id, "starting"));
        };
        match get(c, &id, within) {
            Ok(now) => state = status_of(&now),
            // A moment's trouble, or asked too often: look again.
            Err(err) if err.is_transient() || gone(&err) || err.status().is_some_and(|s| s >= 500 || s == 429) => {}
            Err(err) => return failed(err.into()),
        }
    }
    Ok(said(&id, "running"))
}

/// `text` with every secret hidden first, then cut to `most` characters:
/// a cut never leaves part of a secret behind.
pub fn cut(text: &str, most: usize, secrets: &[&str]) -> String {
    pill_sandbox_sdk::redact_secrets(text, secrets).chars().take(most).collect()
}

/// How a command ended: its output's exact bytes and exit code, or its
/// time ran out.
#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit: i32,
    pub truncated: bool,
    pub timed_out: bool,
}

/// A command's NDJSON events as how it ended. A stream with an error event
/// fails as that error (`exec_timeout` is a command stopped for its time);
/// one with no final `exec` event did not finish.
pub fn ran(lines: &[Value], secrets: &[&str]) -> Result<Ran, Fail> {
    if let Some((code, message)) = raw::stream_error(lines, secrets) {
        if code == "exec_timeout" {
            return Ok(Ran { stdout: Vec::new(), stderr: Vec::new(), exit: TIMED_OUT_EXIT, truncated: false, timed_out: true });
        }
        let said = if message.is_empty() { String::new() } else { format!(": {message}") };
        return Err(Fail::new(1, &code, format!("sprites.dev's exec failed ({code}){said}")));
    }
    let done = lines.iter().rev().find(|l| l.get("exit_status").is_some()).ok_or_else(|| Fail::bad_answer("sprites.dev's exec ended without the command's exit status"))?;
    let base64 = done.get("encoding").and_then(Value::as_str) == Some("base64");
    // Base64 (asked for) is the exact bytes; text, from an API that did not
    // honour the ask, is passed on as it came.
    let bytes = |key: &str| -> Result<Vec<u8>, Fail> {
        let raw = done.get(key).and_then(Value::as_str).unwrap_or("");
        if base64 {
            base64::engine::general_purpose::STANDARD.decode(raw).map_err(|err| Fail::bad_answer(format!("sprites.dev's exec gave {key} that is not base64: {err}")))
        } else {
            Ok(raw.as_bytes().to_vec())
        }
    };
    let exit = done.get("exit_status").and_then(Value::as_i64).map(exit_code).unwrap_or(1);
    Ok(Ran { stdout: bytes("stdout")?, stderr: bytes("stderr")?, exit, truncated: done.get("truncated").and_then(Value::as_bool) == Some(true), timed_out: false })
}

/// Runs `line` with `/bin/sh -lc` in the Sprite, keeping at most `most`
/// bytes of each output. Exec starts a stopped Sprite first.
fn command(c: &Client, id: &str, line: &str, most: u64, secrets: &[&str]) -> Result<Ran, Fail> {
    command_within(c, id, line, most, secrets, COMMAND_S)
}

fn command_within(c: &Client, id: &str, line: &str, most: u64, secrets: &[&str], budget_s: u64) -> Result<Ran, Fail> {
    // `base64`: the output's exact bytes (text replaces what is not UTF-8).
    let body = json!({ "command": line, "timeout_ms": budget_s * 1000, "stream": false, "max_output_bytes": most, "output_encoding": "base64" });
    let lines = c.stream(Method::POST, &format!("{}/exec", sprite_path(id)), &body, Duration::from_secs(budget_s + 15))?;
    ran(&lines, secrets)
}

/// The line `exec` sends: the command in the work folder (made first), its
/// stdin from `stdin_file` when it has one. The shell opens that file as
/// the command's stdin and removes it before anything else runs, so
/// nothing is left however the command ends (killed, or past its time);
/// a file it could not open is removed all the same, with the shell's
/// exit kept.
pub fn exec_line(cmd: &[String], stdin_file: Option<&str>) -> String {
    let run = shell_line(cmd);
    match stdin_file {
        None => format!("mkdir -p {WORK_DIR} && cd {WORK_DIR} && {run}"),
        Some(file) => {
            let file = shell_line(&[file.to_owned()]);
            format!("{{ rm -f {file}; mkdir -p {WORK_DIR} && cd {WORK_DIR} && {run}; }} < {file} || {{ s=$?; rm -f {file}; exit $s; }}")
        }
    }
}

/// Where one `exec`'s stdin is written: a new name in [`STDIN_DIR`].
pub fn stdin_file(key: &str) -> String {
    format!("{STDIN_DIR}/{key}")
}

/// `fs/write`'s path for `file`: `0644` (root writes it; `sprite` reads it
/// in its own `0700` folder) and never a parent made (root's folder there
/// would keep `sprite` from removing the file).
pub fn stdin_write_path(id: &str, file: &str) -> String {
    format!("{}/fs/write?path={}&mode=0644&mkdirParents=false", sprite_path(id), api::query(file))
}

/// The line that makes [`STDIN_DIR`], as `sprite` and private to it.
pub fn stdin_dir_line() -> String {
    format!("mkdir -p -m 700 {STDIN_DIR}")
}

/// The line that removes a stdin file left behind.
fn remove_line(file: &str) -> String {
    format!("rm -f {}", shell_line(&[file.to_owned()]))
}

/// Writes `bytes` to a new file in [`STDIN_DIR`] and names it. A write
/// refused (the folder not made yet: Sprites answers 500) makes the folder
/// as `sprite` and writes once more; a write that still fails leaves no
/// file behind.
fn stage_stdin(c: &Client, id: &str, bytes: &[u8], secrets: &[&str]) -> Result<String, Fail> {
    let file = stdin_file(&pill_sandbox_sdk::util::idempotency_key("")[..16]);
    let path = stdin_write_path(id, &file);
    let within = Duration::from_secs(60);
    let err = match c.upload(&path, bytes, within) {
        Ok(_) => return Ok(file),
        Err(err) => err,
    };
    let remove = || {
        let _ = command_within(c, id, &remove_line(&file), 1024, secrets, 10);
    };
    // No answer (up to 5 MiB is not sent twice), or not allowed, paid for
    // or throttled: no other try would do. What may have been written goes.
    if err.is_network() || matches!(err.status(), Some(401 | 402 | 403 | 429)) {
        if maybe_sent(&err) {
            remove();
        }
        return Err(err.into());
    }
    let made = command_within(c, id, &stdin_dir_line(), 1024, secrets, 15)?;
    if made.exit != 0 {
        let said = cut(&String::from_utf8_lossy(&made.stderr), 300, secrets);
        return Err(Fail::new(1, pill_sandbox_sdk::codes::INTERNAL, format!("could not make {STDIN_DIR} for the command's stdin (exit {}): {}", made.exit, said.trim())));
    }
    match c.upload(&path, bytes, within) {
        Ok(_) => Ok(file),
        Err(again) => {
            remove();
            Err(again.into())
        }
    }
}

/// `stderr` with `notes` after it, cut first so the two together are at
/// most the 4 MiB the hub takes of a stream: the notes are never the bytes
/// it drops.
pub fn noted(mut stderr: Vec<u8>, notes: &[u8]) -> Vec<u8> {
    stderr.truncate((EXEC_OUTPUT_MOST as usize).saturating_sub(notes.len()));
    stderr.extend_from_slice(notes);
    stderr
}

pub fn exec(c: &Client, env: &Env, id: &str, cmd: &[String], stdin: Option<Vec<u8>>) -> Result<Done, Fail> {
    let secrets = env.secrets();
    let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
    // Exec takes no stdin over HTTP: it is written to a file first.
    let file = match stdin.filter(|s| !s.is_empty()) {
        Some(bytes) => Some(stage_stdin(c, id, &bytes, &held)?),
        None => None,
    };
    let ran = match command(c, id, &exec_line(cmd, file.as_deref()), EXEC_OUTPUT_MOST, &held) {
        Ok(ran) => ran,
        Err(fail) => {
            // The exec itself failed: its stdin file may be left. Remove it.
            if let Some(file) = &file {
                let _ = command_within(c, id, &remove_line(file), 1024, &held, 10);
            }
            return Err(fail);
        }
    };
    let mut notes = Vec::new();
    if ran.truncated {
        notes.extend_from_slice(b"\npill-sandbox-sprites: the command's output was cut at 4 MiB\n");
    }
    if ran.timed_out {
        notes.extend_from_slice(format!("\npill-sandbox-sprites: the command ran past {COMMAND_S} s and was stopped\n").as_bytes());
    }
    Ok(Done::Passed { stdout: ran.stdout, stderr: noted(ran.stderr, &notes), exit: ran.exit })
}

/// The shell line that prints the sandbox's work as a base64 gzipped tar:
/// nothing when there is no work folder, and a failing exit if packing it
/// fails (never a short archive).
pub fn sync_line() -> String {
    format!("d={WORK_DIR}; if [ ! -d \"$d\" ]; then exit 0; fi; tmp=$(mktemp) || exit 1; trap 'rm -f \"$tmp\"' EXIT; tar -C \"$d\" -czf \"$tmp\" . && base64 < \"$tmp\"")
}

pub fn sync(c: &Client, env: &Env, id: &str, to: &Path) -> Result<Value, Fail> {
    let secrets = env.secrets();
    let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let ran = command(c, id, &sync_line(), SYNC_OUTPUT_MOST, &held).map_err(|f| Fail::new(1, pill_sandbox_sdk::codes::SYNC_FAILED, f.message))?;
    let failed = |why: String| Err(Fail::new(1, pill_sandbox_sdk::codes::SYNC_FAILED, why));
    if ran.timed_out {
        return failed("packing the sandbox's work took too long".into());
    }
    if ran.exit != 0 {
        let said = cut(&String::from_utf8_lossy(&ran.stderr), 400, &held);
        return failed(format!("packing the sandbox's work exited {}: {}", ran.exit, said.trim()));
    }
    if ran.truncated {
        return failed("the sandbox's work is past sprites.dev's 10 MiB exec output limit".into());
    }
    let packed: Vec<u8> = ran.stdout.into_iter().filter(|b| !b.is_ascii_whitespace()).collect();
    let gz = base64::engine::general_purpose::STANDARD.decode(&packed).map_err(|err| Fail::new(1, pill_sandbox_sdk::codes::SYNC_FAILED, format!("the sandbox's work did not arrive whole: {err}")))?;
    std::fs::create_dir_all(to).map_err(|err| Fail::new(1, pill_sandbox_sdk::codes::SYNC_FAILED, format!("could not make {}: {err}", to.display())))?;
    let root = to.canonicalize().map_err(|err| Fail::new(1, pill_sandbox_sdk::codes::SYNC_FAILED, format!("{}: {err}", to.display())))?;
    let unpacked = untar::unpack_gz(&gz, &root).map_err(|err| Fail::new(1, pill_sandbox_sdk::codes::SYNC_FAILED, err.to_string()))?;
    Ok(json!({ "bytes": unpacked.bytes, "files": unpacked.files, "skipped": unpacked.skipped }))
}

/// `stop` suspends the Sprite (memory and processes kept, no compute
/// billed; pill synced its work first); `kill` stops it now (`force`:
/// no graceful shutdown), and takes a Sprite already gone as stopped.
/// A stop whose stream outlasts the call is believed once a look reads
/// the Sprite stopped.
pub fn stop(c: &Client, env: &Env, id: &str, kill: bool) -> Result<Value, Fail> {
    let deadline = env.deadline(if kill { "kill" } else { "stop" });
    let (path, body) = if kill { (format!("{}/stop", sprite_path(id)), json!({ "force": true })) } else { (format!("{}/suspend", sprite_path(id)), json!({})) };
    let stopped = json!({ "id": id, "state": "stopped" });
    let secrets = env.secrets();
    let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
    match c.stream(Method::POST, &path, &body, deadline.request()?) {
        Ok(lines) => match raw::stream_error(&lines, &held) {
            None => Ok(stopped),
            Some((code, message)) => Err(Fail::new(1, &code, format!("sprites.dev did not stop {id} ({code}): {message}"))),
        },
        Err(err) if kill && gone(&err) => Ok(stopped),
        Err(err) if err.is_transient() => match get(c, id, deadline.request()?) {
            Ok(now) if state_of(&now, now_s()) == "stopped" => Ok(stopped),
            Err(look) if kill && gone(&look) => Ok(stopped),
            _ => Err(err.into()),
        },
        Err(err) => Err(err.into()),
    }
}

/// Deletes the Sprite and its disk, and answers once it is gone: Sprites
/// accepts the delete (204) and goes on reading the Sprite (`deleting`, a
/// second or two) before it answers 404. Already gone is destroyed. A
/// Sprite still `deleting` when the time is up is destroyed too (`status`
/// says `not_found` for it); one still there in any other state is not,
/// and pill asks again.
pub fn destroy(c: &Client, env: &Env, id: &str) -> Result<Value, Fail> {
    let deadline = env.deadline("destroy");
    let destroyed = || Ok(json!({ "id": id, "state": "destroyed" }));
    loop {
        match c.call(Method::DELETE, &sprite_path(id), None, deadline.request()?) {
            Ok(_) => break,
            Err(err) if gone(&err) => return destroyed(),
            Err(err) if err.is_transient() && deadline.left() > Duration::from_secs(2) => std::thread::sleep(Duration::from_millis(500)),
            Err(err) => return Err(err.into()),
        }
    }
    let mut last = String::new();
    loop {
        if deadline.left() < Duration::from_millis(500) {
            break;
        }
        match get(c, id, deadline.request()?) {
            Err(err) if gone(&err) => return destroyed(),
            Ok(now) => last = status_of(&now),
            Err(err) if err.is_transient() => {}
            Err(err) => return Err(err.into()),
        }
        if deadline.left() < env.poll + Duration::from_millis(500) {
            break;
        }
        std::thread::sleep(env.poll);
    }
    if GONE.contains(&last.as_str()) {
        return destroyed();
    }
    let said = if last.is_empty() { "there".to_owned() } else { last };
    Err(Fail::timeout(format!("sprites.dev took the delete of {id} and it is still {said} after {} ms", env.overall.as_millis())))
}

/// `resume`: a running Sprite answers `running`; any other is started
/// (`POST .../start`: a warm Sprite wakes in about a second, a suspended
/// one carries on where it was) and answers `running` once Sprites says it
/// resumed or booted. A start whose answer does not come in time, after it
/// was sent, answers `starting` (pill asks `status` after); a Sprite being
/// deleted is `not_found`, and a start that fails `resume_failed`.
pub fn resume(c: &Client, env: &Env, id: &str) -> Result<Value, Fail> {
    let deadline = Deadline::within(env.resume_wait, "resume").with_request(env.resume_wait);
    let secrets = env.secrets();
    let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let running = || Ok(json!({ "id": id, "state": "running" }));
    let starting = || Ok(json!({ "id": id, "state": "starting" }));
    let now = get(c, id, deadline.request()?)?;
    match status_of(&now).as_str() {
        s if RUNNING.contains(&s) => return running(),
        s if GONE.contains(&s) => return Err(being_deleted(id)),
        _ => {}
    }
    let mut sent = false;
    loop {
        let Ok(within) = deadline.request() else {
            return if sent { starting() } else { Err(Fail::timeout(format!("`resume` did not finish within {} ms", env.resume_wait.as_millis()))) };
        };
        match c.stream(Method::POST, &format!("{}/start", sprite_path(id)), &json!({}), within) {
            Ok(lines) => {
                if let Some((code, message)) = raw::stream_error(&lines, &held) {
                    let code = if code == "sprite_spend_limit_reached" { code } else { pill_sandbox_sdk::codes::RESUME_FAILED.to_owned() };
                    return Err(Fail::new(1, &code, format!("sprites.dev's Sprite {id} did not start again: {message}")));
                }
                let done = lines.iter().any(|l| matches!(l.get("type").and_then(Value::as_str), Some("sprite_resumed" | "vm")) || l.get("status").and_then(Value::as_str) == Some("running"));
                return if done { running() } else { starting() };
            }
            // Sent, and no answer in time: the start goes on at Sprites.
            Err(err) if err.is_network() && deadline.left() < Duration::from_secs(1) => return starting(),
            Err(err) if err.is_transient() => {
                sent = true;
                if deadline.left() < env.poll + Duration::from_millis(500) {
                    return starting();
                }
                std::thread::sleep(env.poll);
            }
            Err(err) if err.status() == Some(409) && err.code() == "already_running" => return running(),
            Err(err) => return Err(err.into()),
        }
    }
}

/// The service an endpoint's port is reached through, one per port: `p`
/// and the port, at most 6 characters.
///
/// Sprites 2 gives a named service the URL
/// `https://SERVICE--NAME--default--ORG.sprites.app/`, all one DNS label,
/// which may be at most 63 characters ([`MAX_DNS_LABEL`]): a longer one
/// never resolves. SERVICE is at most 6 (`p65535`), NAME 17 (`pill-` and
/// [`NAME_HEX`] hex), and the rest 4 + 9 (`--` and `--default--`), so 36 in
/// all: an organization's name of up to 27 characters fits. A longer one
/// is refused plainly (`bad_answer`, naming the limit), never handed back
/// as a URL that cannot resolve.
pub fn service_name(port: u16) -> String {
    format!("p{port}")
}

/// The longest DNS label: RFC 1035.
pub const MAX_DNS_LABEL: usize = 63;

/// The longest label of `url`'s host, and that label.
pub fn longest_host_label(url: &str) -> (usize, &str) {
    let host = url.split("://").nth(1).unwrap_or(url).split(['/', ':', '?', '#']).next().unwrap_or("");
    host.split('.').map(|l| (l.len(), l)).max_by_key(|(n, _)| *n).unwrap_or((0, ""))
}

/// `endpoint`: port `port` of the Sprite on its own HTTPS URL, through a
/// named Sprites 2 service. The service is defined for the port, its URL
/// set to take a token (or, with `--public`, none), and read back. Private
/// unless Sprites says its URL answers anonymously: the hub then sends
/// `Authorization` with a token narrowed to reaching Sprites' services
/// alone (`service.proxy`, on Sprites named like this one), never the
/// provider's own token: where Sprites cannot narrow it, `not_private`. A
/// port asked private that is not is `not_private`, with no URL.
pub fn endpoint(c: &Client, env: &Env, id: &str, port: u16, public: bool) -> Result<Value, Fail> {
    let deadline = env.deadline("endpoint");
    let service = service_name(port);
    let service_path = format!("{}/services/{}", sprite_path(id), segment(&service));
    let definition = json!({ "endpoint": { "port": port, "protocol": "http" }, "description": format!("pill: port {port} of this sandbox") });
    let secrets = env.secrets();
    let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let lines = c.stream(Method::PUT, &service_path, &definition, deadline.request()?)?;
    if let Some((code, message)) = raw::stream_error(&lines, &held) {
        return Err(Fail::new(1, &code, format!("sprites.dev did not define the service for port {port} ({code}): {message}")));
    }
    // `url_settings` in a request of its own, as Sprites 2 asks.
    let auth = if public { "public" } else { "sprite" };
    let settings = json!({ "url_settings": { "services": { service.as_str(): { "auth": auth } } } });
    let updated = c.call(Method::PUT, &sprite_path(id), Some(&settings), deadline.request()?)?;
    let set_auth = updated.get("url_settings").and_then(|u| u.get("services")).and_then(|s| s.get(&service)).and_then(|s| s.get("auth")).and_then(Value::as_str);
    // The header's token, when it is private: narrowed if Sprites can.
    let mut header = if public { None } else { Some(narrowed_token(c, env, id, &deadline)?) };
    let result = (|| {
        // Read with the token's forms hidden in any error before it is cut.
        let minted: Vec<String> = header.iter().flat_map(|t| [api::token_secrets(t), vec![api::authorization(t), api::narrowed_authorization(env.token.as_deref().unwrap_or(""), t)]].concat()).collect();
        let minted: Vec<&str> = minted.iter().map(String::as_str).collect();
        let got = c.call_hiding(Method::GET, &service_path, &minted, deadline.request()?)?;
        let data = got.get("data").filter(|d| d.is_object()).unwrap_or(&got);
        let url = data.get("public_url").and_then(Value::as_str).unwrap_or("");
        if !url.starts_with("https://") || url.contains(char::is_whitespace) || url.contains('@') {
            return Err(Fail::bad_answer(format!("sprites.dev defined port {port} of {id} and gave no https:// URL for it")));
        }
        let (longest, label) = longest_host_label(url);
        if longest > MAX_DNS_LABEL {
            return Err(Fail::bad_answer(format!(
                "sprites.dev's URL for port {port} of {id} cannot resolve: its host's label `{label}` is {longest} characters, past DNS's {MAX_DNS_LABEL} (the organization's name is too long for Sprites' service URLs)"
            )));
        }
        let exposure = data.get("exposure").and_then(Value::as_str);
        // Sprites' `exposure` says whether the URL answers anonymously (a
        // service grant may admit anyone whatever the URL settings say);
        // without it, the URL settings just written.
        let private = match exposure {
            Some(exposure) => exposure == "authenticated",
            None => set_auth == Some("sprite"),
        };
        if !private && !public {
            return Err(Fail::new(1, pill_sandbox_sdk::codes::NOT_PRIVATE, format!("sprites.dev's URL for port {port} of {id} answers without a token; make it private again before using it")));
        }
        // Asked public and still private: it needs its token all the same.
        if private && header.is_none() {
            header = Some(narrowed_token(c, env, id, &deadline)?);
        }
        let headers = match (&header, private) {
            (Some(token), true) => [("Authorization".to_owned(), api::narrowed_authorization(env.token.as_deref().unwrap_or(""), token))].into(),
            _ => Default::default(),
        };
        let answer = EndpointAnswer { url: url.to_owned(), port: Some(port), public: !private, headers, expires_at: None, lifetime: None };
        serde_json::to_value(answer).map_err(|err| Fail::new(1, "internal", err.to_string()))
    })();
    result.map_err(|mut fail| {
        // A failure never shows the header's token (shown on success alone).
        if let Some(token) = &header {
            let held = api::token_secrets(token);
            fail.scrub(&held.iter().map(String::as_str).collect::<Vec<_>>());
            fail.scrub(&[api::authorization(token).as_str(), api::narrowed_authorization(env.token.as_deref().unwrap_or(""), token).as_str()]);
        }
        fail
    })
}

/// How long a narrowed endpoint token lives (as a Blaxel preview token).
pub const NARROWED_TTL_S: u64 = 30 * 86_400;

/// `POST /v1/tokens/attenuate`'s body for `id`'s endpoint: Sprites'
/// `proxy` action on that one Sprite (`sprites` maps a name to its
/// actions), the `service.proxy` privilege alone, for [`NARROWED_TTL_S`].
pub fn narrowing(id: &str) -> Value {
    json!({ "sprites": { id: ["proxy"] }, "privileges": ["service.proxy"], "ttl": NARROWED_TTL_S })
}

/// A token that reaches one Sprite's web services alone (`proxy` on `id`,
/// `service.proxy`), from `POST /v1/tokens/attenuate`: a
/// narrowed copy of the provider's token, never the token itself (the hub
/// drops an answer that holds a credential). A token Sprites cannot narrow
/// (an opaque one from before macaroons: a 400, or an API without the
/// call) fails closed: `not_private`, and `--public` still works.
fn narrowed_token(c: &Client, env: &Env, id: &str, deadline: &Deadline) -> Result<String, Fail> {
    // Its identifying forms alone: a narrowed Fly.io macaroon keeps the
    // discharge parts of the token it narrows.
    let own = env.identifying_secrets();
    let body = narrowing(id);
    let not_private = |why: &str| Fail::new(1, pill_sandbox_sdk::codes::NOT_PRIVATE, format!("sprites.dev could not narrow the token for {id}'s URL ({why}); only `--public` is offered with this token"));
    match c.call(Method::POST, "/v1/tokens/attenuate", Some(&body), deadline.request()?) {
        Ok(got) => match got.get("token").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty() && !t.contains(['\r', '\n'])) {
            Some(token) if own.iter().any(|o| o == token || o.contains(token) || token.contains(o.as_str())) => Err(not_private("it gave the token back unchanged")),
            Some(token) => Ok(token.to_owned()),
            None => Err(Fail::bad_answer("sprites.dev narrowed the token and gave none back")),
        },
        Err(err) if matches!(err.status(), Some(400 | 404 | 405 | 501)) => Err(not_private(&format!("it answered {}", err.status().unwrap_or(0)))),
        Err(err) => Err(err.into()),
    }
}

/// stdin, read by `exec` alone.
pub fn read_stdin() -> Result<Option<Vec<u8>>, Fail> {
    pill_sandbox_sdk::args::read_stdin(STDIN_MOST)
}

/// Runs a command and prints its end, every form of the token hidden. A
/// successful `endpoint` alone hides the forms that identify it and not
/// the rest: its header is a narrowed token, never this one, and a
/// narrowed Fly.io macaroon keeps the token's discharge parts.
pub fn main_with(args: &[String], env: &Env) -> i32 {
    let result = run(args, env, &mut read_stdin);
    let endpoint_answer = matches!((args.first().map(String::as_str), &result), (Some("endpoint"), Ok(_)));
    let secrets = if endpoint_answer { env.identifying_secrets() } else { env.secrets() };
    let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
    pill_sandbox_sdk::finish(result, &held, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_after_stderr_fit_within_4_mib() {
        let most = EXEC_OUTPUT_MOST as usize;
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
    fn names_are_sprites_own_and_unique() {
        assert_eq!(sprite_name("a1b2c3d4e5f6"), "pill-a1b2c3d4e5f6");
        // S3: no thread in it, and short: always `pill-` and 12 hex.
        let (a, b) = (new_sprite_name(), new_sprite_name());
        for name in [&a, &b] {
            assert_eq!(name.len(), NAME_PREFIX.len() + NAME_HEX, "{name}");
            let hex = name.strip_prefix(NAME_PREFIX).unwrap();
            assert!(hex.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)), "{name}");
            assert!(sandbox_id(name).is_ok() && !name.contains("--"), "{name}");
        }
        assert_ne!(a, b);
    }

    #[test]
    fn labels_carry_the_thread_and_project() {
        assert_eq!(labels("thr_1", Some("prj_2")), vec!["pill", "pill-thread-thr_1", "pill-project-prj_2"]);
        assert_eq!(labels("thr_1", None), vec!["pill", "pill-thread-thr_1"]);
        assert_eq!(labels("thr 1\n", Some("")), vec!["pill", "pill-thread-thr-1"]);
    }

    #[test]
    fn create_asks_a_size_private_urls_and_idle_suspend() {
        let body = create_body("pill-t-1", "thr_1", Some("prj_1"), "large");
        assert_eq!(body["config"]["max_cpus"], 8);
        assert_eq!(body["config"]["max_ram_gb"], 16);
        assert_eq!(body["config"]["auto_idle"], "suspend");
        assert_eq!(body["url_settings"]["auth"], "sprite");
        assert_eq!(body["start"], true);
        assert_eq!(create_body("n", "t", None, "nope")["config"]["max_cpus"], 4);
        assert_eq!(size("xlarge").unwrap(), "xlarge");
        assert_eq!(size("medium").unwrap_err().code, "invalid_input");
    }

    #[test]
    fn describe_says_what_sprites_has() {
        let d = describe();
        assert_eq!(d["name"], "sprites.dev");
        assert_eq!(d["secrets"], json!(["SPRITES_TOKEN"]));
        assert_eq!(d["fields"]["warm_bases"], false);
        assert_eq!(d["capabilities"], json!({ "endpoint": true, "resume": true }));
        assert_eq!(d["resources"]["default_vcpu"], 4);
        assert_eq!(d["resources"]["default_ram_gb"], 8);
        let sizes: Vec<(String, u64, u64)> = d["resources"]["sizes"].as_array().unwrap().iter().map(|s| (s["name"].as_str().unwrap().to_owned(), s["vcpu"].as_u64().unwrap(), s["ram_gb"].as_u64().unwrap())).collect();
        assert_eq!(sizes, vec![("small".into(), 2, 4), ("default".into(), 4, 8), ("large".into(), 8, 16), ("xlarge".into(), 8, 32)]);
        assert!(d["resources"].get("gpus").is_none());
        assert_eq!(d["create"], json!(["project", "size"]));
    }

    #[test]
    fn states_and_list_items() {
        assert_eq!(GONE[0], "deleting");
        assert_eq!((spec_state("running"), spec_state("warm"), spec_state("suspended"), spec_state("cold"), spec_state("")), ("running", "stopped", "stopped", "stopped", "stopped"));
        for booting in ["booting", "repairing", "resuming", "waiting_for_image"] {
            assert_eq!(spec_state(booting), "starting", "{booting}");
        }
        let sprite = json!({ "name": "pill-0a1b2c3d4e5f", "status": "running", "labels": ["pill", "pill-thread-thr_1", "pill-project-prj_9"], "created_at_ms": 1_000_000_000_000i64, "config": { "max_cpus": 4, "max_ram_gb": 8.0 } });
        let item = list_item(&sprite, 1_000_000_060).unwrap();
        assert_eq!(item, json!({ "id": "pill-0a1b2c3d4e5f", "thread": "thr_1", "project": "prj_9", "up_s": 60, "vcpu": 4, "mem_gb": 8 }));
        // The suite's thread comes back whole from its label, for the sweep.
        let suite = json!({ "name": "pill-0a1b2c3d4e5f", "labels": labels("pill-e2e-416b7557-c3-thread", None) });
        assert_eq!(list_item(&suite, 0).unwrap()["thread"], "pill-e2e-416b7557-c3-thread");
        // pill's: the name and the `pill` label, both.
        assert!(is_pills(&sprite) && is_pills(&suite));
        assert!(!is_pills(&json!({ "name": "pill-0a1b2c3d4e5f", "labels": ["other"] })));
        assert!(!is_pills(&json!({ "name": "mine", "labels": ["pill"] })));
        assert!(list_item(&json!({ "name": "-rf" }), 0).is_none());
        assert!(list_item(&json!({}), 0).is_none());
    }

    #[test]
    fn a_sprite_booting_for_the_first_time_is_starting() {
        let made = 1_000_000_000i64;
        let cold = json!({ "status": "cold", "created_at_ms": made * 1000, "last_running_at": null });
        assert_eq!((state_of(&cold, made + 5), state_of(&cold, made + FIRST_BOOT_MOST_S)), ("starting", "stopped"));
        // By its ISO time alone, too.
        assert_eq!(state_of(&json!({ "status": "cold", "created_at": "2001-09-09T01:46:40Z" }), made + 5), "starting");
        assert_eq!(state_of(&json!({ "status": "cold", "created_at_ms": null, "created_at": "2001-09-09T01:46:40Z" }), made + 5), "starting");
        // It ran, says why it stopped or did not boot, or its age is not known: stopped.
        let with = |key: &str, v: Value| {
            let mut s = cold.clone();
            s[key] = v;
            state_of(&s, made + 5)
        };
        assert_eq!(with("last_running_at", json!("2001-09-09T01:46:42Z")), "stopped");
        assert_eq!(with("stop_reason", json!({ "reason": "requested" })), "stopped");
        assert_eq!(with("last_error", json!("no machine")), "stopped");
        assert_eq!(with("last_error", json!({ "code": "boot_failed" })), "stopped");
        assert_eq!(with("last_error_message", json!("no machine")), "stopped");
        assert_eq!((with("last_error", Value::Null), with("last_error", json!(""))), ("starting", "starting"));
        assert_eq!(state_of(&json!({ "status": "cold" }), made), "stopped");
        for (status, want) in [("running", "running"), ("warm", "stopped"), ("suspended", "stopped"), ("error", "stopped")] {
            assert_eq!(with("status", json!(status)), want, "{status}");
        }
    }

    #[test]
    fn a_command_s_events_are_how_it_ended() {
        let lines = vec![json!({ "type": "exec_status" }), json!({ "type": "exec", "exit_status": 3, "stdout": "o", "stderr": "e", "truncated": true })];
        assert_eq!(ran(&lines, &[]).unwrap(), Ran { stdout: b"o".to_vec(), stderr: b"e".to_vec(), exit: 3, truncated: true, timed_out: false });
        let b64 = vec![json!({ "type": "exec", "exit_status": 0, "encoding": "base64", "stdout": "aGk=", "stderr": "" })];
        assert_eq!(ran(&b64, &[]).unwrap().stdout, b"hi");
        let timeout = vec![json!({ "type": "error", "error": { "code": "exec_timeout", "message": "killed" } })];
        assert!(ran(&timeout, &[]).unwrap().timed_out);
        let failed = ran(&[json!({ "type": "error", "error": { "code": "sprite_not_running", "message": "tok_9999 no" } })], &["tok_9999"]).unwrap_err();
        assert_eq!(failed.code, "sprite_not_running");
        assert!(!failed.message.contains("tok_9999"));
        assert_eq!(ran(&[json!({ "type": "exec_status" })], &[]).unwrap_err().code, "bad_answer");
        assert_eq!(ran(&[json!({ "exit_status": -9 })], &[]).unwrap().exit, 137);
    }

    #[test]
    fn base64_output_is_its_exact_bytes() {
        // X2: every byte value, and bytes that are not UTF-8, come back as
        // they were: never replaced with U+FFFD.
        let all: Vec<u8> = (0..=255u8).collect();
        let err = vec![0xff, 0xfe, b'e', 0x00, 0x80];
        let enc = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        let lines = vec![json!({ "type": "exec_status" }), json!({ "type": "exec", "exit_status": 0, "encoding": "base64", "stdout": enc(&all), "stderr": enc(&err) })];
        let got = ran(&lines, &[]).unwrap();
        assert_eq!((got.stdout, got.stderr), (all, err));
        // Base64 that is not: an answer that cannot be used, never empty output.
        let bad = vec![json!({ "type": "exec", "exit_status": 0, "encoding": "base64", "stdout": "!!not base64!!", "stderr": "" })];
        assert_eq!(ran(&bad, &[]).unwrap_err().code, "bad_answer");
    }

    #[test]
    fn a_sprite_being_deleted_is_never_stopped() {
        // X3: Sprites 2 says `deleting` until it answers 404.
        for gone in ["deleting", "deleted", "destroyed", "terminated"] {
            assert!(GONE.contains(&gone), "{gone}");
            assert!(!ACTIVE.contains(&gone) && !RUNNING.contains(&gone));
        }
        assert_eq!(being_deleted("pill-x").code, "not_found");
        for kept in ["running", "warm", "cold", "suspended", "error"] {
            assert!(!GONE.contains(&kept), "{kept}");
        }
    }

    #[test]
    fn stdin_is_staged_where_sprite_reads_and_removes_it() {
        // S1: `fs/write` writes as root. Not `/tmp` (sticky: `sprite` could
        // not remove root's file), not a parent made by the write (root's);
        // a private folder `sprite` makes in its home, the file 0644 in it.
        let file = stdin_file("0123456789abcdef");
        assert_eq!(file, "/home/sprite/.pill-stdin/0123456789abcdef");
        assert!(file.starts_with("/home/sprite/") && !file.starts_with("/tmp"));
        assert_eq!(stdin_write_path("pill-t-1", &file), "/v1/sprites/pill-t-1/fs/write?path=%2Fhome%2Fsprite%2F.pill-stdin%2F0123456789abcdef&mode=0644&mkdirParents=false");
        assert_eq!(stdin_dir_line(), "mkdir -p -m 700 /home/sprite/.pill-stdin");
        assert_eq!(remove_line(&file), "rm -f /home/sprite/.pill-stdin/0123456789abcdef");
    }

    #[test]
    fn service_urls_fit_a_dns_label() {
        // S3: `SERVICE--NAME--default--ORG` within 63 for an org of 27.
        let name = new_sprite_name();
        let org = "o".repeat(27);
        let label = format!("{}--{name}--default--{org}", service_name(65535));
        assert_eq!(label.len(), MAX_DNS_LABEL, "{label}");
        assert_eq!(service_name(8080), "p8080");
        // The live org's URL: 56 characters.
        let url = format!("https://p41932--{name}--default--rowan-example-account-01.sprites.app/");
        assert!(longest_host_label(&url).0 <= MAX_DNS_LABEL);
        // The URL the old names made, which never resolved: 77.
        let old = "https://pill-41932--pill-pill-e2e-sp4a-ep-bcaf6cc0--default--rowan-example-account-01.sprites.app";
        assert_eq!(longest_host_label(old), (77, "pill-41932--pill-pill-e2e-sp4a-ep-bcaf6cc0--default--rowan-example-account-01"));
        assert_eq!(longest_host_label("https://a.bc:443/x"), (2, "bc"));
    }

    #[test]
    fn the_endpoint_token_is_narrowed_to_proxying_one_sprite() {
        assert_eq!(narrowing("pill-t-1"), json!({ "sprites": { "pill-t-1": ["proxy"] }, "privileges": ["service.proxy"], "ttl": 2_592_000 }));
    }

    #[test]
    fn exec_runs_in_the_work_folder_with_stdin_from_a_file() {
        let cmd = vec!["sh".to_owned(), "-c".to_owned(), "cat >> f".to_owned()];
        assert_eq!(exec_line(&cmd, None), "mkdir -p /home/sprite/work && cd /home/sprite/work && sh -c 'cat >> f'");
        // Removed first thing once open; removed too if it cannot be opened.
        assert_eq!(
            exec_line(&cmd, Some("/home/sprite/.pill-stdin/1")),
            "{ rm -f /home/sprite/.pill-stdin/1; mkdir -p /home/sprite/work && cd /home/sprite/work && sh -c 'cat >> f'; } < /home/sprite/.pill-stdin/1 || { s=$?; rm -f /home/sprite/.pill-stdin/1; exit $s; }"
        );
    }

    #[test]
    fn a_secret_is_hidden_before_a_cut() {
        let text = format!("{}tok_secret_42", "x".repeat(295));
        let said = cut(&text, 300, &["tok_secret_42"]);
        assert!(!said.contains("tok_s"), "{said}");
        assert!(said.starts_with(&"x".repeat(295)));
    }
}
