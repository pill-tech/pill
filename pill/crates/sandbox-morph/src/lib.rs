//! Morph Cloud as a pill sandbox provider.
//!
//! `pill-sandbox-morph` speaks the Pill Sandbox Plugin API, v1 with v1.1's
//! `resume` and v1.2's resource catalog (`docs/pill-sandbox-plugin-spec.md`),
//! over Morph Cloud's REST API (`https://cloud.morph.so/api/openapi.json`)
//! through `pill-sandbox-sdk`'s client: rustls with `ring`, never OpenSSL,
//! and no CLI. Its key comes from `MORPH_API_KEY` (or
//! `PILL_SANDBOX_CREDENTIAL`), is sent as `Authorization: Bearer`, and is
//! never printed.
//!
//! Morph is snapshot-first: a sandbox boots from a snapshot of a base
//! image at a size. Each size's snapshot is made once, under a digest
//! (`pill-base-2v-8g-32g`), and every later `create` of that size boots it.
//!
//! | Command | Morph Cloud |
//! | --- | --- |
//! | `create` | `GET /snapshot?digest=` (else `POST /snapshot`, waited until `ready`), `POST /instance` (`snapshot_id`, Pill metadata, `ttl_seconds`, `ttl_action: stop`), `GET /instance/{id}` until `ready`, then the work folder made |
//! | `status` | `GET /instance/{id}`: `pending` is `starting`, `ready` `running`, the rest `stopped` |
//! | `exec`, `sync` | `POST /instance/{id}/exec` `{"command": [line]}` (one shell line: Morph joins the array's words with spaces); `exec`'s output framed in base64 from files, stdin staged to a file first |
//! | `stop`, `kill` | `POST /instance/{id}/pause` (memory and processes kept, no compute billed) |
//! | `resume` | `POST /instance/{id}/resume`, then `GET` until `ready` |
//! | `destroy` | `DELETE /instance/{id}` (a 404 is done) |
//! | `count`, `list` | `GET /instance?metadata[pill]=1` |
//! | `endpoint --public` | `POST /instance/{id}/http` `{"name": "pill-<port>", "port", "auth_mode": "none"}` |
//!
//! A private `endpoint` is `unsupported` (exit 3), before anything is
//! exposed: Morph authenticates a private HTTP service (`auth_mode:
//! api_key`) with the account's own API key, which a plugin never prints
//! and the hub drops any answer holding. `endpoint` is left out of
//! `capabilities`, so threads are not placed on Morph; heavy jobs are.

use base64::Engine;
use pill_sandbox_sdk::args::{after_dashes, count_up_to, flag, no_more, one_of, option, options, ttl_s};
use pill_sandbox_sdk::deadline::{CREATE_WAIT, REQUEST, RESUME_WAIT};
use pill_sandbox_sdk::http::{query, segment, Api, ApiError, Method};
use pill_sandbox_sdk::protocol::{Capabilities, Describe, DescribeResources, EndpointAnswer, Fields, SizeTier, API};
use pill_sandbox_sdk::util::{now_s, positive, var};
use pill_sandbox_sdk::{call_timeout, codes, epoch_s, exit_code, failed_create, port, redact_secrets, sandbox_id, shell_line, untar, within_call, Auth, Deadline, Done, Fail, Provider};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::{Duration, Instant};

/// The name the key is declared under.
pub const KEY_VAR: &str = "MORPH_API_KEY";
pub const CREDENTIAL_VAR: &str = pill_sandbox_sdk::CREDENTIAL_VAR;
pub const SETUP_URL: &str = "https://cloud.morph.so";
/// Where Morph Cloud's API answers, unless `MORPH_API_URL` says otherwise.
pub const DEFAULT_URL: &str = "https://cloud.morph.so/api";
/// The base image a snapshot is made from, unless `--image` names another
/// `morphvm-` image.
pub const DEFAULT_IMAGE: &str = "morphvm-minimal";
/// The folder `exec` runs in and `sync` copies back.
pub const WORK_DIR: &str = "/root/work";
/// The metadata every sandbox this plugin makes carries, and those it lists.
pub const PILL_TAG: (&str, &str) = ("pill", "1");

/// Morph Cloud as its errors name it: 402 `payment_required`, 429
/// `rate_limited` (Protocol v1.2).
pub static MORPH: Provider = Provider { name: "Morph Cloud", passed_on: &[], v12_codes: true };

/// Sizes, smallest first: name, vCPUs, GiB of RAM, GiB of disk. Morph
/// bills `max(vcpus, ceil(RAM / 4 GiB), ceil(disk / 16 GiB))` MCUs an
/// hour, so each keeps 1 : 4 : 16 and pays for nothing unused.
pub const SIZES: &[(&str, u32, u32, u32); 4] = &[("small", 1, 4, 16), ("default", 2, 8, 32), ("large", 4, 16, 64), ("xlarge", 8, 32, 128)];
const SIZE_NAMES: [&str; 4] = [SIZES[0].0, SIZES[1].0, SIZES[2].0, SIZES[3].0];
pub const DEFAULT_SIZE: &str = "default";
pub const MAX_VCPU: u32 = 8;
pub const MAX_RAM_GB: u32 = 32;
/// GiB of RAM per vCPU, and of disk per MCU.
const RAM_PER_VCPU: u32 = 4;
const DISK_PER_MCU: u32 = 16;

/// The least and most a `--ttl` may ask. With no `--ttl`, the most: Morph
/// makes no thread's sandbox (it has no `endpoint`) and a heavy job always
/// passes its own, so this only bounds one made otherwise (by hand, or a
/// conformance run). `ttl_action: stop` ends the instance then.
const TTL_LEAST_S: u64 = 600;
const TTL_MOST_S: u64 = 7 * 86_400;
/// The most of stdin `exec` passes on, and the most of it one staging
/// command carries (base64 of it stays well under a command's length).
const STDIN_MOST: usize = 5 * 1024 * 1024;
const STDIN_CHUNK: usize = 48 * 1024;
/// How long a command may run: Morph's exec takes no limit, so the
/// command runs under `timeout` (exit 124 past it, as boat and Modal). In
/// effect 108 s: `exec`'s own 118 s ([`EXEC_WAIT_MS`]) less the ask's slack
/// ([`EXEC_SLACK`]) and `timeout`'s kill window ([`KILL_AFTER_S`]).
const COMMAND_S: u64 = 115;
/// The exit code of a command stopped for running too long.
pub const TIMED_OUT_EXIT: i32 = 124;
/// All of `exec` may take, stdin staged included (pill gives it 120 s).
const EXEC_WAIT_MS: u64 = (COMMAND_S + 3) * 1000;
/// What an HTTP ask is given past its command's own limit.
const EXEC_SLACK: Duration = Duration::from_secs(5);
/// The least of `create`'s time worth spending on the work folder once
/// the sandbox runs (`exec` makes it before every command anyway).
const WORK_DIR_LEAST: Duration = Duration::from_secs(2);
/// How long a sandbox asked to resume may still read `paused`.
const RESUME_GRACE: Duration = Duration::from_secs(10);
const OVERALL_MS: u64 = 25_000;
const CREATE_WAIT_MS: u64 = CREATE_WAIT.as_millis() as u64;
const RESUME_WAIT_MS: u64 = RESUME_WAIT.as_millis() as u64;

/// Where the plugin runs: its environment, read once.
pub struct Env {
    pub key: Option<String>,
    pub base: String,
    pub poll: Duration,
    pub create_wait: Duration,
    pub overall: Duration,
    pub resume_wait: Duration,
    /// All of `exec` may take, stdin staged included.
    pub exec_wait: Duration,
}

impl Env {
    pub fn from_process() -> Env {
        use pill_sandbox_sdk::util::millis;
        let call_s = call_timeout(var(pill_sandbox_sdk::TIMEOUT_VAR).as_deref());
        let wait = |name: &str, given: u64, not_given: u64| {
            let asked: Option<u64> = var(name).and_then(|v| v.parse().ok());
            within_call(Duration::from_millis(asked.unwrap_or(if call_s.is_some() { given } else { not_given })), call_s)
        };
        Env {
            key: pill_sandbox_sdk::util::first_var(&[KEY_VAR, CREDENTIAL_VAR]),
            base: var("MORPH_API_URL").unwrap_or_else(|| DEFAULT_URL.to_owned()),
            poll: millis("PILL_SANDBOX_MORPH_POLL_MS", 1_000),
            create_wait: wait("PILL_SANDBOX_MORPH_CREATE_WAIT_MS", CREATE_WAIT_MS, CREATE_WAIT_MS),
            overall: millis("PILL_SANDBOX_MORPH_DEADLINE_MS", OVERALL_MS),
            resume_wait: wait("PILL_SANDBOX_MORPH_RESUME_WAIT_MS", RESUME_WAIT_MS, OVERALL_MS),
            exec_wait: millis("PILL_SANDBOX_MORPH_EXEC_WAIT_MS", EXEC_WAIT_MS),
        }
    }

    pub fn morph(&self) -> Result<Morph<'_>, Fail> {
        let key = self.key.as_deref().ok_or_else(|| Fail::new(1, "no_credential", format!("no Morph Cloud key: set {KEY_VAR} (or {CREDENTIAL_VAR})")))?;
        let api = Api::new(&MORPH, &self.base, Auth::Bearer(key.to_owned()), concat!("pill-sandbox-morph/", env!("CARGO_PKG_VERSION"))).map_err(|why| Fail::new(1, "internal", why))?;
        Ok(Morph { env: self, api, key })
    }

    fn deadline(&self, what: &'static str) -> Deadline {
        Deadline::within(self.overall, what)
    }
}

/// `--size`'s value: one of [`SIZES`].
pub fn size(raw: &str) -> Result<&'static str, Fail> {
    one_of("--size", raw, &SIZE_NAMES)
}

/// A sandbox's vCPUs, GiB of RAM and GiB of disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub vcpu: u32,
    pub ram_gb: u32,
    pub disk_gb: u32,
}

/// The disk that costs nothing more: as many 16 GiB as the MCUs the CPUs
/// and RAM already bill.
pub fn mcu_disk(vcpu: u32, ram_gb: u32) -> u32 {
    vcpu.max(ram_gb.div_ceil(RAM_PER_VCPU)) * DISK_PER_MCU
}

/// `--size`, `--vcpu` and `--ram-gb` as one shape, each checked before
/// anything is asked: the size (else `default`), with `--vcpu` and
/// `--ram-gb` in its place; `--vcpu` alone takes 4 GiB a vCPU.
pub fn shape(size_raw: Option<&str>, vcpu_raw: Option<&str>, ram_raw: Option<&str>) -> Result<Shape, Fail> {
    let sized = size_raw.map(size).transpose()?;
    let vcpu = vcpu_raw.map(|v| count_up_to("--vcpu", v, MAX_VCPU)).transpose()?;
    let ram = ram_raw.map(|r| count_up_to("--ram-gb", r, MAX_RAM_GB)).transpose()?;
    if sized.is_some() && vcpu.is_none() && ram.is_none() {
        let (_, v, r, d) = SIZES.iter().find(|(n, ..)| Some(*n) == sized).copied().unwrap_or(SIZES[1]);
        return Ok(Shape { vcpu: v, ram_gb: r, disk_gb: d });
    }
    let (_, base_v, base_r, _) = SIZES.iter().find(|(n, ..)| *n == sized.unwrap_or(DEFAULT_SIZE)).copied().unwrap_or(SIZES[1]);
    let v = vcpu.unwrap_or(base_v);
    let r = match (ram, vcpu, sized) {
        (Some(r), _, _) => r,
        (None, Some(v), None) => (v * RAM_PER_VCPU).min(MAX_RAM_GB),
        _ => base_r,
    };
    Ok(Shape { vcpu: v, ram_gb: r, disk_gb: mcu_disk(v, r) })
}

/// The base image `--image` names: a `morphvm-` image as given, else
/// [`DEFAULT_IMAGE`] (pill's `default`, a size, `pill-rust`).
pub fn base_image(image: &str) -> &str {
    let ok = image.starts_with("morphvm-") && image.len() <= 64 && image.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.');
    if ok {
        image
    } else {
        DEFAULT_IMAGE
    }
}

/// The digest a size's snapshot is kept under: the same for every
/// `create` of that image and size, so it is made once and booted after.
pub fn digest(image: &str, s: &Shape) -> String {
    let sized = format!("{}v-{}g-{}g", s.vcpu, s.ram_gb, s.disk_gb);
    if image == DEFAULT_IMAGE {
        format!("pill-base-{sized}")
    } else {
        format!("pill-base-{image}-{sized}")
    }
}

/// `describe.resources` (v1.2): CPU-only, every size and the ceilings.
pub fn describe_resources() -> DescribeResources {
    let (_, default_vcpu, default_ram_gb, _) = SIZES[1];
    DescribeResources {
        sizes: SIZES.iter().map(|(name, cpu, ram, _)| SizeTier::new(name, *cpu, *ram)).collect(),
        max_vcpu: Some(MAX_VCPU),
        max_ram_gb: Some(MAX_RAM_GB),
        default_vcpu: Some(default_vcpu),
        default_ram_gb: Some(default_ram_gb.into()),
        gpus: Vec::new(),
        ..DescribeResources::default()
    }
}

/// The handshake: no network, no key needed.
pub fn describe() -> Value {
    let d = Describe {
        api: API,
        name: "Morph Cloud".into(),
        secrets: vec![KEY_VAR.into()],
        setup_url: Some(SETUP_URL.into()),
        create: ["project", "ttl", "size", "vcpu", "ram_gb"].map(String::from).to_vec(),
        fields: Fields { active_count: true, live_sandboxes: true, owning_thread: true, image: false, age: true, resources: true, stop_action: true, warm_bases: false },
        // `endpoint` left out: a private one needs a key of its own (above).
        capabilities: Some(Capabilities { endpoint: false, resume: true, closed_inbound: None, bind_all_interfaces: false, endpoint_revoke: false, renew: false, ..Capabilities::default() }),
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

/// The body `POST /instance` sends.
pub fn instance_body(snapshot_id: &str, thread: &str, opts: &CreateOpts) -> Value {
    let mut metadata = Map::new();
    metadata.insert(PILL_TAG.0.into(), json!(PILL_TAG.1));
    metadata.insert("pill_thread".into(), json!(thread));
    if let Some(p) = opts.project.filter(|p| !p.is_empty()) {
        metadata.insert("pill_project".into(), json!(p));
    }
    json!({ "snapshot_id": snapshot_id, "metadata": metadata, "ttl_seconds": opts.ttl_s, "ttl_action": "stop" })
}

/// The body `POST /snapshot` sends: sizes in MiB.
pub fn snapshot_body(image: &str, s: &Shape) -> Value {
    json!({ "image_id": image, "vcpus": s.vcpu, "memory": s.ram_gb * 1024, "disk_size": s.disk_gb * 1024, "digest": digest(image, s), "metadata": { PILL_TAG.0: PILL_TAG.1 } })
}

/// The spec's state for one of Morph's.
pub fn spec_state(status: &str) -> &'static str {
    match status {
        "pending" => "starting",
        "ready" => "running",
        _ => "stopped",
    }
}

/// Morph's states of an instance it is deleting, or has deleted.
pub const GONE: [&str; 6] = ["deleting", "deleted", "terminating", "terminated", "destroying", "destroyed"];

fn status_of(instance: &Value) -> &str {
    instance.get("status").and_then(Value::as_str).unwrap_or("")
}

/// Morph's states a sandbox is active (billed) in.
fn active(instance: &Value) -> bool {
    matches!(status_of(instance), "pending" | "ready" | "saving")
}

/// One sandbox as `list` shows it: the declared fields alone.
pub fn list_item(instance: &Value, now: i64) -> Option<Value> {
    let id = instance.get("id")?.as_str()?;
    sandbox_id(id).ok()?;
    let mut item = Map::new();
    item.insert("id".into(), json!(id));
    let meta = instance.get("metadata");
    for (name, key) in [("pill_thread", "thread"), ("pill_project", "project")] {
        if let Some(v) = meta.and_then(|m| m.get(name)).and_then(Value::as_str).filter(|v| !v.is_empty()) {
            item.insert(key.into(), json!(v));
        }
    }
    if let Some(created) = instance.get("created").and_then(epoch_s).filter(|c| *c > 0) {
        item.insert("up_s".into(), json!((now - created).max(0)));
    }
    let spec = instance.get("spec");
    if let Some(v) = positive(spec.and_then(|s| s.get("vcpus"))) {
        item.insert("vcpu".into(), v);
    }
    if let Some(mib) = spec.and_then(|s| s.get("memory")).and_then(Value::as_f64).filter(|m| m.is_finite() && *m > 0.0) {
        item.insert("mem_gb".into(), positive(Some(&json!((mib / 1024.0 * 100.0).round() / 100.0))).unwrap_or(json!(0)));
    }
    Some(Value::Object(item))
}

/// The line `exec` runs: the command in the work folder, made first,
/// stopped after `secs` (exit 124), killed 5 s after that if it lingers.
pub fn exec_line(cmd: &[String], secs: u64) -> String {
    let inner = format!("mkdir -p {WORK_DIR} && cd {WORK_DIR} && {}", shell_line(cmd));
    format!("timeout -k {KILL_AFTER_S} {secs} {}", shell_line(&["sh".to_owned(), "-c".to_owned(), inner]))
}

/// The line that prints the sandbox's work as a base64 gzipped tar.
pub fn sync_line() -> String {
    format!("d={WORK_DIR}; if [ ! -d \"$d\" ]; then exit 0; fi; tmp=$(mktemp) || exit 1; trap 'rm -f \"$tmp\"' EXIT; tar -C \"$d\" -czf \"$tmp\" . && base64 < \"$tmp\"")
}

/// The line that makes `file` for stdin, readable by its owner alone,
/// before a byte is written to it.
pub fn stdin_file_line(file: &str) -> String {
    format!("umask 077 && rm -f {file} && : > {file}")
}

/// The lines that stage stdin in `file`, a piece at a time, as base64:
/// Morph's exec API takes no stdin.
pub fn stdin_lines(file: &str, input: &[u8]) -> Vec<String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    input.chunks(STDIN_CHUNK).map(|piece| format!("umask 077 && printf '%s' '{}' | base64 -d >> {file}", b64.encode(piece))).collect()
}

/// The line that runs `cmd` with `file` as its stdin: the file is opened,
/// then removed before the command starts, so nothing is left behind
/// however the command ends.
pub fn with_stdin(file: &str, cmd: &[String], secs: u64) -> String {
    format!("{{ rm -f {file}; {}; }} < {file}", exec_line(cmd, secs))
}

/// The most of each of `exec`'s streams passed on: pill reads at most
/// 4 MiB of stdout and of stderr a call.
pub const EXEC_OUTPUT_MOST: usize = 4 * 1024 * 1024;

/// How long `timeout` waits, past a command's limit, before it kills it.
const KILL_AFTER_S: u64 = 5;

/// A tag no other exec names: its scratch folder's and its frame's.
fn scratch_tag() -> String {
    pill_sandbox_sdk::util::idempotency_key("").chars().filter(char::is_ascii_alphanumeric).take(16).collect()
}

/// An exec's scratch folder, its owner's alone.
pub fn scratch_dir(tag: &str) -> String {
    format!("/tmp/pill-exec-{tag}")
}

/// The marker an exec's frame is printed under.
pub fn marker(tag: &str) -> String {
    format!("pill-out-{tag}")
}

/// `line` with its output made binary-safe: Morph gives a command's stdout
/// and stderr as JSON strings, every byte that is not UTF-8 lost. So the
/// command writes them to files in `dir` (made here, its owner's alone),
/// whose sizes and first 4 MiB are printed in base64 under `marker` once it
/// ends ([`unframe`] reads them back), and `dir` is removed; the exit code
/// is the command's. stdin is `/dev/null` unless the line gives its own.
/// The folder and its files are made under `umask 077` in a subshell of
/// their own: the command keeps the caller's umask. A command it starts in
/// the background (`setsid ... &`) holds a file, never Morph's pipes, so the
/// exec answers once the command itself ends; one that keeps writing never
/// breaks the frame, as each stream's size is taken once and exactly that
/// much (at most 4 MiB) is printed.
pub fn frame_line(line: &str, dir: &str, marker: &str) -> String {
    let most = EXEC_OUTPUT_MOST;
    format!(
        "d={dir}; (umask 077 && mkdir -m 700 \"$d\" && : >\"$d/o\" && : >\"$d/e\") || exit 125; \
         ( {line} ) </dev/null >|\"$d/o\" 2>|\"$d/e\"; c=$?; \
         so=$(( $(wc -c <\"$d/o\") + 0 )); se=$(( $(wc -c <\"$d/e\") + 0 )); \
         bo=$so; [ \"$bo\" -gt {most} ] && bo={most}; be=$se; [ \"$be\" -gt {most} ] && be={most}; \
         printf '\\n%s %s %s\\n' {marker}-o \"$so\" \"$se\"; [ \"$bo\" -gt 0 ] && head -c \"$bo\" \"$d/o\" | base64; \
         printf '%s\\n' {marker}-e; [ \"$be\" -gt 0 ] && head -c \"$be\" \"$d/e\" | base64; printf '%s\\n' {marker}-z; rm -rf \"$d\"; exit $c"
    )
}

/// An exec's output read back from its frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Framed {
    /// The streams' whole sizes, as written.
    pub out_size: u64,
    pub err_size: u64,
    /// Their first 4 MiB, byte for byte.
    pub out: Vec<u8>,
    pub err: Vec<u8>,
}

/// A [`frame_line`]'s stdout back as the command's stdout and stderr; `None`
/// unless the frame arrived whole (its sizes told, its base64 whole, each
/// stream as long as told up to 4 MiB). The last of each marker line is the
/// frame's (base64 holds no `-`), so anything printed before it is passed
/// over.
pub fn unframe(stdout: &str, marker: &str) -> Option<Framed> {
    let (o, e, z) = (format!("{marker}-o "), format!("{marker}-e\n"), format!("{marker}-z"));
    let end = stdout.rfind(&z)?;
    let err_at = stdout[..end].rfind(&e)?;
    let out_at = stdout[..err_at].rfind(&o)?;
    let head_end = out_at + o.len() + stdout[out_at + o.len()..err_at].find('\n')?;
    let sizes: Vec<u64> = stdout[out_at + o.len()..head_end].split_whitespace().map(str::parse).collect::<Result<_, _>>().ok()?;
    let [out_size, err_size] = sizes[..] else { return None };
    let b64 = base64::engine::general_purpose::STANDARD;
    let decode = |text: &str| b64.decode(text.bytes().filter(|b| !b.is_ascii_whitespace()).collect::<Vec<u8>>()).ok();
    let (out, err) = (decode(&stdout[head_end..err_at])?, decode(&stdout[err_at + e.len()..end])?);
    let whole = |got: &[u8], size: u64| got.len() as u64 == size.min(EXEC_OUTPUT_MOST as u64);
    (whole(&out, out_size) && whole(&err, err_size)).then_some(Framed { out_size, err_size, out, err })
}

/// `stderr` with `notes` after it, cut first so the two together are at
/// most the 4 MiB the hub takes of a stream: the notes are never the bytes
/// it drops.
pub fn noted(mut stderr: Vec<u8>, notes: &[u8]) -> Vec<u8> {
    stderr.truncate(EXEC_OUTPUT_MOST.saturating_sub(notes.len()));
    stderr.extend_from_slice(notes);
    stderr
}

/// Runs one command. `stdin` is read by `exec` alone.
pub fn run(args: &[String], env: &Env, stdin: &mut dyn FnMut() -> Result<Option<Vec<u8>>, Fail>) -> Result<Done, Fail> {
    let Some(command) = args.first() else {
        return Err(Fail::usage("name a command: describe, count, list, create, status, exec, sync, stop, kill, resume, destroy or endpoint"));
    };
    let rest = &args[1..];
    match command.as_str() {
        "describe" => Ok(Done::Json(describe())),
        "count" => {
            options(rest, &[])?;
            env.morph()?.count().map(Done::Json)
        }
        "list" => {
            options(rest, &["--cursor"])?;
            env.morph()?.list().map(Done::Json)
        }
        "create" => {
            let given = options(rest, &["--image", "--thread", "--project", "--ttl", "--size", "--vcpu", "--ram-gb"])?;
            let image = option(&given, "--image").ok_or_else(|| Fail::usage("`create` needs `--image`"))?;
            let thread = option(&given, "--thread").ok_or_else(|| Fail::usage("`create` needs `--thread`"))?;
            let ttl = option(&given, "--ttl").map(|t| ttl_s(t, TTL_LEAST_S, TTL_MOST_S)).transpose()?.unwrap_or(TTL_MOST_S);
            let shape = shape(option(&given, "--size"), option(&given, "--vcpu"), option(&given, "--ram-gb"))?;
            let opts = CreateOpts { project: option(&given, "--project"), ttl_s: ttl, shape };
            env.morph()?.create(image, thread, &opts).map(Done::Json)
        }
        "status" => {
            let id = only_id(rest, "status")?;
            env.morph()?.status(id).map(Done::Json)
        }
        "exec" => {
            let (before, id, cmd) = after_dashes(rest, "exec")?;
            options(before, &[])?;
            if cmd.is_empty() {
                return Err(Fail::usage("`exec` takes a command after the sandbox's id"));
            }
            let morph = env.morph()?;
            let input = stdin()?;
            morph.exec(id, cmd, input)
        }
        "sync" => {
            let (before, id, more) = after_dashes(rest, "sync")?;
            no_more(more, "sync")?;
            let given = options(before, &["--to"])?;
            let to = option(&given, "--to").ok_or_else(|| Fail::usage("`sync` needs `--to <path>`"))?;
            env.morph()?.sync(id, Path::new(to)).map(Done::Json)
        }
        "stop" | "kill" => {
            let id = only_id(rest, command)?;
            env.morph()?.stop(id, command == "kill").map(Done::Json)
        }
        "resume" => {
            let id = only_id(rest, "resume")?;
            env.morph()?.resume(id).map(Done::Json)
        }
        "destroy" => {
            let id = only_id(rest, "destroy")?;
            env.morph()?.destroy(id).map(Done::Json)
        }
        "endpoint" => {
            let (before, id, more) = after_dashes(rest, "endpoint")?;
            let opts: Vec<String> = before.iter().chain(more).cloned().collect();
            let (valued, public) = flag(&opts, "--public")?;
            let given = options(&valued, &["--port"])?;
            let port = port(option(&given, "--port").ok_or_else(|| Fail::usage("`endpoint` needs `--port <p>`"))?)?;
            if !public {
                // Refused before anything is exposed (SP-3B ruling, option b):
                // a private endpoint is not offered at all, so `unsupported`.
                return Err(Fail::unsupported(
                    "Morph Cloud authenticates a private HTTP service with the account's own API key, which this plugin never prints: only `endpoint --public` is offered",
                ));
            }
            env.morph()?.endpoint_public(id, port).map(Done::Json)
        }
        "warm" => Err(Fail::unsupported("this plugin keeps no warm bases on Morph Cloud")),
        other => Err(Fail::unknown_command(other)),
    }
}

fn only_id<'a>(rest: &'a [String], what: &str) -> Result<&'a str, Fail> {
    let (before, id, more) = after_dashes(rest, what)?;
    options(before, &[])?;
    no_more(more, what)?;
    Ok(id)
}

fn gone(err: &ApiError) -> bool {
    matches!(err.status(), Some(404 | 410))
}

/// A client of Morph Cloud for one command.
pub struct Morph<'e> {
    env: &'e Env,
    api: Api,
    key: &'e str,
}

impl Morph<'_> {
    /// An API refusal as the spec's error, with Morph's own `detail` (its
    /// FastAPI errors' reason) said too, the key hidden from it.
    fn fail(&self, err: ApiError) -> Fail {
        let detail = match err.body().and_then(|b| b.get("detail")) {
            Some(Value::String(s)) => Some(s.clone()),
            Some(other @ (Value::Array(_) | Value::Object(_))) => Some(other.to_string()),
            _ => None,
        };
        let mut fail = Fail::from(err);
        if let Some(d) = detail {
            let d: String = redact_secrets(&d, &[self.key]).chars().take(300).collect();
            fail.message = format!("{}: {d}", fail.message);
        }
        fail
    }

    fn call(&self, method: Method, path: &str, body: Option<&Value>, within: Duration) -> Result<Value, ApiError> {
        self.api.call(method, path, body, &[], within)
    }

    fn get(&self, id: &str, within: Duration) -> Result<Value, ApiError> {
        self.call(Method::GET, &format!("/instance/{}", segment(id)), None, within)
    }

    /// The snapshot `create` boots for `image` at `shape`: the one already
    /// kept under its digest, else one made now; waited for until ready.
    pub fn base_snapshot(&self, image: &str, shape: &Shape, deadline: &Deadline) -> Result<String, Fail> {
        let digest = digest(image, shape);
        let found = self.call(Method::GET, &format!("/snapshot?digest={}", query(&digest)), None, deadline.request()?).map_err(|e| self.fail(e))?;
        let kept = found.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
        let usable = |s: &&Value| s.get("digest").and_then(Value::as_str) == Some(digest.as_str()) && matches!(s.get("status").and_then(Value::as_str), Some("ready" | "pending"));
        // A ready one first, else one still being made.
        let pick = kept.iter().filter(usable).min_by_key(|s| s.get("status").and_then(Value::as_str) != Some("ready")).cloned();
        let mut snapshot = match pick {
            Some(s) => s,
            None => self.call(Method::POST, "/snapshot", Some(&snapshot_body(image, shape)), deadline.clone().with_request(Duration::from_secs(60)).request()?).map_err(|e| self.fail(e))?,
        };
        let id = snapshot.get("id").and_then(Value::as_str).filter(|i| !i.is_empty()).ok_or_else(|| Fail::bad_answer("Morph Cloud gave a snapshot with no id"))?.to_owned();
        loop {
            match snapshot.get("status").and_then(Value::as_str) {
                Some("ready") => return Ok(id),
                Some("failed" | "deleting" | "deleted") => return Err(Fail::new(1, "create_failed", format!("Morph Cloud could not make the snapshot `{digest}`"))),
                _ => {}
            }
            if deadline.left() < self.env.poll + Duration::from_millis(200) {
                return Err(Fail::timeout(format!("Morph Cloud's snapshot `{digest}` was still being made; it is booted once ready")));
            }
            std::thread::sleep(self.env.poll);
            match self.call(Method::GET, &format!("/snapshot/{}", segment(&id)), None, deadline.request()?) {
                Ok(now) => snapshot = now,
                Err(err) if err.is_transient() => {}
                Err(err) => return Err(self.fail(err)),
            }
        }
    }

    /// `create`: an instance for `thread`, waited for until it is ready, its
    /// work folder made. Still starting when the time is up: `starting`. One
    /// that failed is deleted, and one that could not be deleted is
    /// `starting` too, for pill to destroy.
    pub fn create(&self, image: &str, thread: &str, opts: &CreateOpts) -> Result<Value, Fail> {
        let deadline = Deadline::within(self.env.create_wait, "create");
        let image = base_image(image);
        let snapshot = self.base_snapshot(image, &opts.shape, &deadline)?;
        // Never asked twice: a lost answer may have started one.
        let made = self.call(Method::POST, "/instance", Some(&instance_body(&snapshot, thread, opts)), deadline.clone().with_request(Duration::from_secs(60)).request()?).map_err(|e| self.fail(e))?;
        let id = made.get("id").and_then(Value::as_str).ok_or_else(|| Fail::bad_answer("Morph Cloud started an instance and gave no id"))?.to_owned();
        sandbox_id(&id).map_err(|_| Fail::bad_answer("Morph Cloud gave an id pill cannot pass on"))?;
        let said = |state: &str| json!({ "id": id, "state": state, "image": image });
        // It failed: deleted (one already gone is), else kept as `starting`.
        let failed = |fail: Fail| {
            let deleted = match self.call(Method::DELETE, &format!("/instance/{}", segment(&id)), None, deadline.cleanup()) {
                Err(err) if !gone(&err) => Err(self.fail(err)),
                _ => Ok(()),
            };
            failed_create(said("starting"), fail, deleted, &[self.key])
        };
        let mut status = status_of(&made).to_owned();
        while status != "ready" {
            if status == "error" {
                return failed(Fail::new(1, "create_failed", format!("Morph Cloud's instance {id} did not start (it is {status})")));
            }
            if deadline.left() < self.env.poll + Duration::from_millis(200) {
                return Ok(said("starting"));
            }
            std::thread::sleep(self.env.poll);
            let Ok(within) = deadline.request() else {
                return Ok(said("starting"));
            };
            match self.get(&id, within) {
                Ok(now) => status = status_of(&now).to_owned(),
                // A moment's trouble, or asked too often: look again.
                Err(err) if err.is_transient() || gone(&err) || err.status().is_some_and(|s| s >= 500 || s == 429) => {}
                Err(err) => return failed(self.fail(err)),
            }
        }
        // The work folder, within the call's own time alone: out of time,
        // the sandbox runs all the same (`exec` makes the folder first).
        let left = deadline.left();
        if left < WORK_DIR_LEAST {
            return Ok(said("running"));
        }
        let made_dir = self.run_line(&id, &format!("mkdir -p {WORK_DIR}"), left);
        match made_dir {
            Ok(done) if done.get("exit_code").and_then(Value::as_i64) == Some(0) => Ok(said("running")),
            Err(fail) if fail.code == "network" || fail.code == "timeout" => Ok(said("running")),
            other => {
                let why = match other {
                    Ok(done) => format!("it exited {}", done.get("exit_code").map(Value::to_string).unwrap_or_else(|| "without a code".into())),
                    Err(fail) => fail.message,
                };
                failed(Fail::new(1, "create_failed", format!("Morph Cloud's instance {id} could not make {WORK_DIR}: {why}")))
            }
        }
    }

    pub fn status(&self, id: &str) -> Result<Value, Fail> {
        let got = self.get(id, REQUEST).map_err(|e| self.fail(e))?;
        let status = status_of(&got);
        // One being deleted, or deleted, is gone: never `stopped`.
        if GONE.contains(&status) {
            return Err(Fail::new(1, codes::NOT_FOUND, format!("Morph Cloud's instance {id} is {status}")));
        }
        Ok(json!({ "id": id, "state": spec_state(status) }))
    }

    /// One shell line in the sandbox: Morph's `{exit_code, stdout, stderr}`.
    /// The line goes as a one-word `command`: Morph's exec runs over SSH,
    /// which joins the array's words with spaces into one line for the
    /// sandbox's shell (`["sh", "-c", "mkdir -p x"]` would run `sh -c
    /// mkdir -p x`, losing `-p x` to `$0` and `$1`).
    fn run_line(&self, id: &str, line: &str, within: Duration) -> Result<Value, Fail> {
        let body = json!({ "command": [line] });
        self.call(Method::POST, &format!("/instance/{}/exec", segment(id)), Some(&body), within).map_err(|e| self.fail(e))
    }

    /// Stages `input` in `file`, made under `umask 077` first, every piece
    /// within `deadline`.
    fn stage(&self, id: &str, file: &str, input: &[u8], deadline: &Deadline) -> Result<(), Fail> {
        let refused = || Fail::new(1, "bad_stdin", "stdin could not be passed to the sandbox");
        for line in std::iter::once(stdin_file_line(file)).chain(stdin_lines(file, input)) {
            let done = self.run_line(id, &line, deadline.request()?)?;
            if done.get("exit_code").and_then(Value::as_i64) != Some(0) {
                return Err(refused());
            }
        }
        Ok(())
    }

    /// Removes a staged stdin file, best effort, briefly.
    fn unstage(&self, id: &str, file: &str) {
        let _ = self.run_line(id, &format!("rm -f {file}"), Duration::from_secs(3));
    }

    /// `exec`: the command under `timeout`, in all within
    /// [`Env::exec_wait`], its stdout and stderr passed through byte for
    /// byte ([`frame_line`]). Its stdin, when given, is staged in a file
    /// only its owner reads, and removed on every failure; once the command
    /// has it open, before it starts.
    pub fn exec(&self, id: &str, cmd: &[String], stdin: Option<Vec<u8>>) -> Result<Done, Fail> {
        let deadline = Deadline::within(self.env.exec_wait, "exec");
        let staged = match stdin.filter(|s| !s.is_empty()) {
            None => None,
            Some(input) => {
                let file = format!("/tmp/{}", pill_sandbox_sdk::util::idempotency_key("pill-stdin-"));
                if let Err(fail) = self.stage(id, &file, &input, &deadline) {
                    self.unstage(id, &file);
                    return Err(fail);
                }
                Some(file)
            }
        };
        // The command's limit: what is left, less `timeout`'s kill window and the ask's own slack.
        let secs = deadline.left().saturating_sub(EXEC_SLACK + Duration::from_secs(KILL_AFTER_S)).as_secs().min(COMMAND_S);
        if secs == 0 {
            if let Some(file) = &staged {
                self.unstage(id, file);
            }
            return Err(Fail::timeout("staging stdin took all of `exec`'s time"));
        }
        let line = match &staged {
            None => exec_line(cmd, secs),
            Some(file) => with_stdin(file, cmd, secs),
        };
        let tag = scratch_tag();
        let dir = scratch_dir(&tag);
        // The command's own limit, `timeout`'s kill after it, and the ask.
        let done = match self.run_line(id, &frame_line(&line, &dir, &marker(&tag)), Duration::from_secs(secs + KILL_AFTER_S) + EXEC_SLACK) {
            Ok(done) => done,
            Err(fail) => {
                // The command may never have opened (and removed) its stdin,
                // or printed (and removed) its output.
                if let Some(file) = &staged {
                    self.unstage(id, file);
                }
                self.unscratch(id, &dir);
                return Err(fail);
            }
        };
        let exit = done.get("exit_code").and_then(Value::as_i64).map(exit_code).unwrap_or(1);
        let Some(framed) = unframe(done.get("stdout").and_then(Value::as_str).unwrap_or(""), &marker(&tag)) else {
            // Never the frame's text (or what it holds in base64) passed off
            // as the command's output, nor said. A stdin the command never
            // opened goes too.
            if let Some(file) = &staged {
                self.unstage(id, file);
            }
            self.unscratch(id, &dir);
            return Err(Fail::bad_answer("Morph Cloud answered the command's output without its frame (cut, or its files could not be made)"));
        };
        let mut notes = Vec::new();
        if framed.out_size > EXEC_OUTPUT_MOST as u64 || framed.err_size > EXEC_OUTPUT_MOST as u64 {
            notes.extend_from_slice(b"\npill-sandbox-morph: the command's output was cut at 4 MiB\n");
        }
        if exit == TIMED_OUT_EXIT {
            notes.extend_from_slice(format!("\npill-sandbox-morph: the command ran past {secs} s and was stopped\n").as_bytes());
        }
        Ok(Done::Passed { stdout: framed.out, stderr: noted(framed.err, &notes), exit })
    }

    /// Removes an exec's scratch folder, best effort, briefly.
    fn unscratch(&self, id: &str, dir: &str) {
        let _ = self.run_line(id, &format!("rm -rf {dir}"), Duration::from_secs(3));
    }

    pub fn sync(&self, id: &str, to: &Path) -> Result<Value, Fail> {
        let done = self.run_line(id, &sync_line(), Duration::from_secs(COMMAND_S + 15))?;
        if let Some(code) = done.get("exit_code").and_then(Value::as_i64).filter(|c| *c != 0) {
            let said: String = done.get("stderr").and_then(Value::as_str).unwrap_or("").chars().take(400).collect();
            return Err(Fail::new(1, "sync_failed", format!("packing the sandbox's work exited {code}: {}", said.trim())));
        }
        let packed: String = done.get("stdout").and_then(Value::as_str).unwrap_or("").chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let gz = base64::engine::general_purpose::STANDARD.decode(packed.as_bytes()).map_err(|err| Fail::new(1, "sync_failed", format!("the sandbox's work did not arrive whole: {err}")))?;
        if gz.is_empty() {
            return Ok(json!({ "bytes": 0, "files": 0, "skipped": 0 }));
        }
        std::fs::create_dir_all(to).map_err(|err| Fail::new(1, "sync_failed", format!("could not make {}: {err}", to.display())))?;
        let root = to.canonicalize().map_err(|err| Fail::new(1, "sync_failed", format!("{}: {err}", to.display())))?;
        let unpacked = untar::unpack_gz(&gz, &root).map_err(|err| Fail::new(1, "sync_failed", err.to_string()))?;
        Ok(json!({ "bytes": unpacked.bytes, "files": unpacked.files, "skipped": unpacked.skipped }))
    }

    /// `stop` and `kill` alike pause it: memory and processes kept, no
    /// compute billed. One already paused is stopped; one not there is
    /// stopped for `kill`, `not_found` for `stop`.
    pub fn stop(&self, id: &str, kill: bool) -> Result<Value, Fail> {
        let deadline = self.env.deadline(if kill { "kill" } else { "stop" });
        match self.call(Method::POST, &format!("/instance/{}/pause", segment(id)), None, deadline.request()?) {
            Ok(_) => {}
            Err(err) if kill && gone(&err) => {}
            Err(err) if matches!(err.status(), Some(400 | 409)) => {
                let now = self.get(id, deadline.request()?).map_err(|e| self.fail(e))?;
                if spec_state(status_of(&now)) != "stopped" {
                    return Err(self.fail(err));
                }
            }
            Err(err) => return Err(self.fail(err)),
        }
        Ok(json!({ "id": id, "state": "stopped" }))
    }

    /// `resume`: running is running; starting is waited for; a pause still
    /// being saved is waited out; paused is resumed and waited for. Back
    /// to paused, or `error`, once waking is `resume_failed`. Still waking
    /// when time is up: `starting`.
    pub fn resume(&self, id: &str) -> Result<Value, Fail> {
        let deadline = Deadline::within(self.env.resume_wait, "resume");
        let path = format!("/instance/{}/resume", segment(id));
        // When the resume was asked: a look may read `paused` a moment after.
        let mut asked: Option<Instant> = None;
        let mut waking = false;
        loop {
            let Ok(within) = deadline.request() else {
                return if waking { Ok(json!({ "id": id, "state": "starting" })) } else { Err(Fail::timeout(format!("`resume` did not finish within {} ms", self.env.resume_wait.as_millis()))) };
            };
            let now = match self.get(id, within) {
                Ok(now) => now,
                Err(err) if err.is_transient() => {
                    std::thread::sleep(self.env.poll.min(deadline.left()));
                    continue;
                }
                Err(err) => return Err(self.fail(err)),
            };
            match status_of(&now) {
                "ready" => return Ok(json!({ "id": id, "state": "running" })),
                "pending" => waking = true,
                "saving" => {}
                "paused" if asked.is_some_and(|at| at.elapsed() < RESUME_GRACE) => {}
                "paused" if asked.is_none() => {
                    match self.call(Method::POST, &path, None, deadline.request()?) {
                        Ok(got) if status_of(&got) == "ready" => return Ok(json!({ "id": id, "state": "running" })),
                        Ok(_) => {}
                        Err(err) if gone(&err) => return Err(self.fail(err)),
                        Err(err) if matches!(err.status(), Some(400 | 409)) => {}
                        Err(err) => return Err(self.fail(err)),
                    }
                    asked = Some(Instant::now());
                    waking = true;
                }
                other => {
                    return Err(Fail::new(1, "resume_failed", format!("Morph Cloud's instance {id} did not start again (it is {})", if other.is_empty() { "unknown" } else { other })));
                }
            }
            if deadline.left() < self.env.poll + Duration::from_millis(200) {
                return if waking { Ok(json!({ "id": id, "state": "starting" })) } else { Err(Fail::new(1, "sandbox_stopping", format!("Morph Cloud was still pausing {id} when the call's time was up"))) };
            }
            std::thread::sleep(self.env.poll);
        }
    }

    pub fn destroy(&self, id: &str) -> Result<Value, Fail> {
        let deadline = self.env.deadline("destroy");
        let path = format!("/instance/{}", segment(id));
        let started = Instant::now();
        loop {
            match self.call(Method::DELETE, &path, None, deadline.request()?) {
                Ok(_) => break,
                Err(err) if gone(&err) => break,
                // Busy (pausing, saving): asked again while there is time.
                Err(err) if err.status() == Some(409) && deadline.left() > self.env.poll + Duration::from_secs(1) => std::thread::sleep(self.env.poll),
                Err(err) if err.is_transient() && started.elapsed() < Duration::from_secs(5) => std::thread::sleep(self.env.poll),
                Err(err) => return Err(self.fail(err)),
            }
        }
        Ok(json!({ "id": id, "state": "destroyed" }))
    }

    /// Every instance this plugin made, whatever its state.
    fn instances(&self, within: Duration) -> Result<Vec<Value>, Fail> {
        let path = format!("/instance?{}={}", query(&format!("metadata[{}]", PILL_TAG.0)), PILL_TAG.1);
        let got = self.call(Method::GET, &path, None, within).map_err(|e| self.fail(e))?;
        match got.get("data") {
            Some(Value::Array(items)) => Ok(items.iter().filter(|i| i.get("metadata").and_then(|m| m.get(PILL_TAG.0)).and_then(Value::as_str) == Some(PILL_TAG.1)).cloned().collect()),
            _ => Err(Fail::bad_answer("Morph Cloud's list of instances is not a list")),
        }
    }

    pub fn count(&self) -> Result<Value, Fail> {
        let n = self.instances(self.env.deadline("count").request()?)?.iter().filter(|i| active(i)).count();
        Ok(json!({ "active": n }))
    }

    /// Morph lists every instance at once: one page.
    pub fn list(&self) -> Result<Value, Fail> {
        let now = now_s();
        let items: Vec<Value> = self.instances(REQUEST)?.iter().filter(|i| active(i)).filter_map(|i| list_item(i, now)).collect();
        Ok(json!({ "sandboxes": items, "next": null }))
    }

    /// `endpoint --public`: the port exposed with no key, under
    /// `pill-<port>` (exposed again, the same URL).
    pub fn endpoint_public(&self, id: &str, port: u16) -> Result<Value, Fail> {
        let name = format!("pill-{port}");
        let body = json!({ "name": name, "port": port, "auth_mode": "none" });
        let got = self.call(Method::POST, &format!("/instance/{}/http", segment(id)), Some(&body), REQUEST).map_err(|e| self.fail(e))?;
        let services = got.pointer("/networking/http_services").and_then(Value::as_array).cloned().unwrap_or_default();
        let service = services
            .iter()
            .find(|s| s.get("name").and_then(Value::as_str) == Some(name.as_str()) && s.get("port").and_then(Value::as_u64) == Some(u64::from(port)))
            .ok_or_else(|| Fail::bad_answer(format!("Morph Cloud exposed port {port} and listed no service for it")))?;
        let url = service.get("url").and_then(Value::as_str).unwrap_or("");
        if !url.starts_with("https://") || url.contains(char::is_whitespace) {
            return Err(Fail::bad_answer("Morph Cloud gave no https:// URL for the service"));
        }
        if service.get("auth_mode").and_then(Value::as_str).is_some_and(|m| m != "none") {
            return Err(Fail::bad_answer(format!("Morph Cloud kept port {port} behind its key; it was asked public")));
        }
        let answer = EndpointAnswer { url: url.to_owned(), port: Some(port), public: true, headers: Default::default(), expires_at: None, lifetime: None };
        serde_json::to_value(answer).map_err(|err| Fail::new(1, "internal", err.to_string()))
    }
}

/// stdin, when it is not a terminal: at most [`STDIN_MOST`] bytes.
pub fn read_stdin() -> Result<Option<Vec<u8>>, Fail> {
    pill_sandbox_sdk::args::read_stdin(STDIN_MOST)
}

/// Runs the plugin as a program would be run: the exit code to leave with.
pub fn main_with(args: &[String], env: &Env) -> i32 {
    let secrets: Vec<&str> = env.key.as_deref().into_iter().collect();
    let result = run(args, env, &mut read_stdin);
    pill_sandbox_sdk::finish(result, &secrets, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_keep_one_to_four_to_sixteen() {
        for (name, v, r, d) in SIZES {
            assert_eq!((r / v, d / v, size(name).unwrap()), (4, 16, *name), "{name}");
            assert_eq!(mcu_disk(*v, *r), *d);
        }
        assert_eq!(shape(None, None, None).unwrap(), Shape { vcpu: 2, ram_gb: 8, disk_gb: 32 });
        assert_eq!(shape(Some("xlarge"), None, None).unwrap(), Shape { vcpu: 8, ram_gb: 32, disk_gb: 128 });
        assert_eq!(shape(None, Some("3"), None).unwrap(), Shape { vcpu: 3, ram_gb: 12, disk_gb: 48 });
        // RAM past the CPUs' share bills MCUs of its own: the disk follows.
        assert_eq!(shape(Some("small"), None, Some("10")).unwrap(), Shape { vcpu: 1, ram_gb: 10, disk_gb: 48 });
        for (s, v, r) in [(Some("medium"), None, None), (None, Some("9"), None), (None, None, Some("33")), (None, Some("0"), None)] {
            assert_eq!(shape(s, v, r).unwrap_err().code, "invalid_input");
        }
    }

    #[test]
    fn digests_name_an_image_and_a_shape() {
        let s = shape(None, None, None).unwrap();
        assert_eq!(digest(DEFAULT_IMAGE, &s), "pill-base-2v-8g-32g");
        assert_eq!(digest("morphvm-ubuntu", &s), "pill-base-morphvm-ubuntu-2v-8g-32g");
        assert_eq!(snapshot_body(DEFAULT_IMAGE, &s), json!({ "image_id": "morphvm-minimal", "vcpus": 2, "memory": 8192, "disk_size": 32768, "digest": "pill-base-2v-8g-32g", "metadata": { "pill": "1" } }));
        for (given, used) in [("default", DEFAULT_IMAGE), ("pill-rust", DEFAULT_IMAGE), ("morphvm-ubuntu", "morphvm-ubuntu"), ("morphvm-x;rm", DEFAULT_IMAGE), ("MORPHVM-X", DEFAULT_IMAGE)] {
            assert_eq!(base_image(given), used, "{given}");
        }
    }

    #[test]
    fn describe_is_cpu_only_and_resumable() {
        let d = describe();
        assert_eq!(d["capabilities"], json!({ "endpoint": false, "resume": true }));
        assert_eq!(d["create"], json!(["project", "ttl", "size", "vcpu", "ram_gb"]));
        assert_eq!(
            d["resources"],
            json!({
                "sizes": [{ "name": "small", "vcpu": 1, "ram_gb": 4 }, { "name": "default", "vcpu": 2, "ram_gb": 8 }, { "name": "large", "vcpu": 4, "ram_gb": 16 }, { "name": "xlarge", "vcpu": 8, "ram_gb": 32 }],
                "max_vcpu": 8, "max_ram_gb": 32, "default_vcpu": 2, "default_ram_gb": 8
            })
        );
        assert!(d["resources"].get("gpus").is_none());
        let typed: Describe = serde_json::from_value(d.clone()).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(), d);
    }

    #[test]
    fn states_and_list_items() {
        assert_eq!((spec_state("pending"), spec_state("ready"), spec_state("paused"), spec_state("saving"), spec_state("error")), ("starting", "running", "stopped", "stopped", "stopped"));
        let i = json!({ "id": "morphvm_1", "status": "ready", "created": 100, "spec": { "vcpus": 2, "memory": 8192, "disk_size": 32768 }, "metadata": { "pill": "1", "pill_thread": "thr_1", "pill_project": "web" } });
        assert_eq!(list_item(&i, 160).unwrap(), json!({ "id": "morphvm_1", "thread": "thr_1", "project": "web", "up_s": 60, "vcpu": 2, "mem_gb": 8 }));
        assert!(list_item(&json!({ "id": "-x" }), 0).is_none());
        assert_eq!(instance_body("snap_1", "t", &CreateOpts { project: None, ttl_s: 600, shape: shape(None, None, None).unwrap() }), json!({ "snapshot_id": "snap_1", "metadata": { "pill": "1", "pill_thread": "t" }, "ttl_seconds": 600, "ttl_action": "stop" }));
    }

    #[test]
    fn stdin_is_staged_in_pieces_and_handed_to_the_command() {
        // The file is made for its owner alone before a byte is written.
        assert_eq!(stdin_file_line("/tmp/f"), "umask 077 && rm -f /tmp/f && : > /tmp/f");
        let input = vec![7u8; STDIN_CHUNK * 2 + 10];
        let lines = stdin_lines("/tmp/f", &input);
        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|l| l.starts_with("umask 077 && printf '%s' '") && l.ends_with("' | base64 -d >> /tmp/f") && l.len() < 70 * 1024));
        // Opened, then removed before the command starts.
        let cmd: Vec<String> = vec!["cat".into()];
        assert_eq!(with_stdin("/tmp/f", &cmd, 115), "{ rm -f /tmp/f; timeout -k 5 115 sh -c 'mkdir -p /root/work && cd /root/work && cat'; } < /tmp/f");
    }

    fn framed(marker: &str, out: &[u8], err: &[u8], sizes: (usize, usize)) -> String {
        let b64 = |b: &[u8]| {
            let t = base64::engine::general_purpose::STANDARD.encode(b);
            t.as_bytes().chunks(76).map(|c| String::from_utf8_lossy(c).into_owned() + "\n").collect::<String>()
        };
        format!("\n{marker}-o {} {}\n{}{marker}-e\n{}{marker}-z\n", sizes.0, sizes.1, b64(out), b64(err))
    }

    #[test]
    fn a_frame_is_read_back_byte_for_byte_or_not_at_all() {
        let every: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
        let text = framed("pill-out-t", &every, &[0xff, 0], (4096, 2));
        assert_eq!(unframe(&text, "pill-out-t"), Some(Framed { out_size: 4096, err_size: 2, out: every.clone(), err: vec![0xff, 0] }));
        // Chatter before the frame is passed over; empty streams are whole.
        assert_eq!(unframe(&format!("motd\n{}", framed("pill-out-t", b"", b"", (0, 0))), "pill-out-t"), Some(Framed { out_size: 0, err_size: 0, out: vec![], err: vec![] }));
        // Another tag, a size that does not match, a missing end or broken base64: not taken.
        assert_eq!(unframe(&text, "pill-out-u"), None);
        assert_eq!(unframe(&framed("pill-out-t", &every, &[0xff, 0], (4097, 2)), "pill-out-t"), None);
        assert_eq!(unframe(&text.replace("pill-out-t-z", ""), "pill-out-t"), None);
        assert_eq!(unframe(&text.replace("pill-out-t-e\n", "pill-out-t-e\n!!"), "pill-out-t"), None);
        assert_eq!(unframe(&text.replace("4096 2", "4096"), "pill-out-t"), None);
        // A stream past 4 MiB: its first 4 MiB, its whole size told.
        let big = vec![7u8; EXEC_OUTPUT_MOST];
        let f = unframe(&framed("pill-out-t", &big, b"", (EXEC_OUTPUT_MOST + 10, 0)), "pill-out-t").unwrap();
        assert_eq!((f.out.len(), f.out_size), (EXEC_OUTPUT_MOST, EXEC_OUTPUT_MOST as u64 + 10));
    }

    #[test]
    fn notes_after_stderr_fit_within_4_mib() {
        let note = b"\ncut at 4 MiB\n";
        let out = noted(vec![b'e'; EXEC_OUTPUT_MOST], note);
        assert_eq!(out.len(), EXEC_OUTPUT_MOST);
        assert!(out.ends_with(note));
        assert_eq!(noted(b"err".to_vec(), note), [&b"err"[..], &note[..]].concat());
        assert_eq!(noted(b"err".to_vec(), b""), b"err".to_vec());
    }

    /// Runs [`frame_line`] around `inner` in a real `sh`, as Morph would.
    fn frame_in_sh(inner: &str, dir: &str) -> (i32, String, std::time::Duration) {
        let started = std::time::Instant::now();
        let out = std::process::Command::new("sh").arg("-c").arg(frame_line(inner, dir, "pill-out-x")).output().unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), started.elapsed())
    }

    #[test]
    fn a_framed_line_in_a_real_shell_keeps_bytes_exits_and_no_scratch() {
        let dir = std::env::temp_dir().join(format!("pill-exec-test-{}", std::process::id()));
        let dir = dir.to_str().unwrap();
        for exit in [0, 1, 42, 255] {
            let (code, stdout, _) = frame_in_sh(&format!("printf '\\377\\000\\001a'; printf '\\376e' >&2; exit {exit}"), dir);
            let f = unframe(&stdout, "pill-out-x").unwrap_or_else(|| panic!("no frame: {stdout}"));
            assert_eq!((code, f.out, f.err), (exit, vec![0xff, 0, 1, b'a'], vec![0xfe, b'e']));
            assert!(!std::path::Path::new(dir).exists(), "its scratch folder is removed");
        }
        // The command keeps the caller's umask: 077 is the scratch folder's
        // alone. Pinned at 022, so it fails on the bug whatever this
        // machine's own umask is (0077 in some sandboxes).
        let pinned = std::process::Command::new("sh").arg("-c").arg(format!("umask 022; {}", frame_line("umask", dir, "pill-out-x"))).output().unwrap();
        assert_eq!(unframe(&String::from_utf8(pinned.stdout).unwrap(), "pill-out-x").unwrap().out, b"0022\n");
        // A login shell with `set -C` (noclobber) still writes the files made for it.
        let strict = std::process::Command::new("sh").arg("-c").arg(format!("set -C; {}", frame_line("printf kept", dir, "pill-out-x"))).output().unwrap();
        assert_eq!((strict.status.code(), unframe(&String::from_utf8(strict.stdout).unwrap(), "pill-out-x").unwrap().out), (Some(0), b"kept".to_vec()));
        // The command's stdin is /dev/null, never the exec's.
        let (_, stdout, _) = frame_in_sh("wc -c", dir);
        assert_eq!(unframe(&stdout, "pill-out-x").unwrap().out, b"0\n");
        // A job left in the background holds a file, never the exec's pipe:
        // the exec answers once the command itself ends.
        let (code, stdout, took) = frame_in_sh("sleep 30 & echo started", dir);
        assert_eq!((code, unframe(&stdout, "pill-out-x").unwrap().out), (0, b"started\n".to_vec()));
        assert!(took < std::time::Duration::from_secs(10), "took {took:?}");
        // A job left writing to its stdout and stderr as the frame is
        // printed: each stream as large as it was when sized, never a broken frame.
        for _ in 0..5 {
            let (code, stdout, _) = frame_in_sh("sh -c 'i=0; while [ $i -lt 20000 ]; do echo log; echo err >&2; i=$((i+1)); done' & echo started", dir);
            let f = unframe(&stdout, "pill-out-x").unwrap_or_else(|| panic!("no frame: {}", &stdout[..stdout.len().min(300)]));
            assert_eq!((code, f.out.len() as u64, f.err.len() as u64), (0, f.out_size, f.err_size));
            assert!(f.out.starts_with(b"started\n") || f.out.windows(8).any(|w| w == b"started\n"));
        }
        // Its folder cannot be made: exit 125, no frame.
        let blocker = std::env::temp_dir().join(format!("pill-exec-blocker-{}", std::process::id()));
        std::fs::write(&blocker, b"").unwrap();
        let (code, stdout, _) = frame_in_sh("true", &format!("{}/d", blocker.display()));
        assert_eq!((code, unframe(&stdout, "pill-out-x")), (125, None));
        let _ = std::fs::remove_file(&blocker);
    }

    #[test]
    fn a_command_runs_under_timeout() {
        assert_eq!(exec_line(&["true".into()], 7), "timeout -k 5 7 sh -c 'mkdir -p /root/work && cd /root/work && true'");
        // The command's own words stay whole inside the quoting.
        let line = exec_line(&["echo".into(), "a b".into()], 115);
        assert!(line.starts_with("timeout -k 5 115 sh -c 'mkdir -p /root/work && cd /root/work && echo "), "{line}");
    }
}
