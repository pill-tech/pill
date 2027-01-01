//! instabox.sh as a pill sandbox provider.
//!
//! `pill-sandbox-instabox` speaks the Pill Sandbox Plugin API, v1 with the
//! v1.1 thread additions (`endpoint`, `resume`), v1.2's resource catalog
//! and header-authenticated endpoints, v1.3's macOS sandboxes and v1.6's
//! Windows and Android ones (`create --os`) and screens (`screen-start` and
//! the rest, [`screen`]) and v1.7's `daemon` and `create --endpoint-port`
//! (`docs/pill-sandbox-plugin-spec.md`), over instabox.sh's REST API (`https://api.instabox.sh/v1/openapi.json`):
//!
//! - Every change of a sandbox (`POST /v1/machines`, `start`, `stop`,
//!   `suspend`, `resume`, `DELETE`) is sent with an `Idempotency-Key` and
//!   answered `202` with an operation (`op_...`), polled with
//!   `GET /v1/operations/{id}?wait=` within the call's time. A server that
//!   answers with the sandbox at once is taken as it is.
//! - Commands run through `POST /v1/machines/{id}/exec` (`bash -lc`, stdin
//!   UTF-8 text of at most 1 MiB, output JSON text cut at 1 MiB): larger or
//!   binary stdin is staged in base64 pieces first; a command's stdout and
//!   stderr go to files in the sandbox and come back in base64, byte for
//!   byte; and `sync` reads the packed work tree back in pieces.
//! - A macOS sandbox (`create --os macos`) is made from the `macos`
//!   template with its Mac lease accepted (`acceptMinimumLease`: a whole
//!   Apple Silicon Mac, 12 vCPUs and 24 GiB, billed 24 hours at least),
//!   never sized or given a GPU. `stop` and `destroy` say `now`, so a Mac
//!   inside its lease's minimum is stopped or freed at once (its slot taken
//!   by the next macOS create under the same lease), not at the lease's
//!   end; `now` does nothing to a Linux sandbox. Every line run in a
//!   sandbox is POSIX, BSD's tools and GNU's alike.
//! - A Windows sandbox (`create --os windows`) is made from the `windows`
//!   template in one of its three sizes ([`WINDOWS_SIZES`]), its licence
//!   billed on top. Its commands run in Git Bash as `dev`, so the lines run
//!   there are the ones run anywhere, the work folder under its home.
//! - An Android sandbox (`create --os android`) is a Linux one of the
//!   `android` template with a phone in a container: ready once the phone
//!   has booted, never smaller than instabox.sh's default size.
//! - A Linux sandbox starts from the template `create --image` names
//!   (`t3os`, `t3os@v1`: `templateId`), else `INSTABOX_TEMPLATE`'s (for the
//!   plugin run by hand: pill gives a plugin none of its environment, and
//!   passes the member's Default template as `--image`), else instabox.sh's
//!   own default ([`DEFAULT_TEMPLATE`]). A size's name there
//!   is a size, as it always was. A GPU sandbox starts from its type's own
//!   template and a macOS, Windows or Android one from its OS's, never from
//!   either.
//! - `endpoint` publishes a private port (`POST /v1/machines/{id}/ports`,
//!   `access: private`) and answers its clean `https://` URL with the port's
//!   token (`ibp_...`) as `Authorization: Bearer` in `headers` (which the
//!   proxy takes on a WebSocket's upgrade too), on stdout alone: every
//!   failure is scrubbed of it. The token is kept in the sandbox, so asking
//!   again for the same port answers the same token, never rotating it.
//!
//! Its key comes from `INSTABOX_API_KEY` (or `PILL_SANDBOX_CREDENTIAL`) and
//! is sent as `X-API-Key`; it is never printed.

use base64::Engine;
use pill_sandbox_sdk::args::{after_dashes, count_up_to, flag, no_more, one_of, option, options, port_of, ttl_s};
use pill_sandbox_sdk::deadline::{within_time, CREATE_WAIT, REQUEST, RESUME_WAIT};
use pill_sandbox_sdk::http::query;
use pill_sandbox_sdk::protocol::{Capabilities, Describe, DescribeAndroid, DescribeMacos, DescribeResources, DescribeWindows, EndpointAnswer, ErrorAnswer, Fields, SizeTier, API};
use pill_sandbox_sdk::util::{clean_name, epoch_s, idempotency_key, now_s, positive};
use pill_sandbox_sdk::{call_timeout, codes, exit_code, port, sandbox_id, segment, shell_line, Api, ApiError, Asked, Auth, Deadline, Done, Fail, Method, Provider, Ticket};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

mod adb;
pub mod screen;

/// The name the key is declared under.
pub const KEY_VAR: &str = "INSTABOX_API_KEY";
/// Where instabox.sh's API is, when not its own.
pub const URL_VAR: &str = "INSTABOX_API_URL";
/// The template a Linux sandbox starts from when `create --image` names
/// none, for the plugin run by hand: pill runs it with none of its own
/// environment.
pub const TEMPLATE_VAR: &str = "INSTABOX_TEMPLATE";
/// The name pill always gives the key.
pub const CREDENTIAL_VAR: &str = pill_sandbox_sdk::CREDENTIAL_VAR;
/// Where instabox.sh answers, unless `INSTABOX_API_URL` says otherwise.
pub const DEFAULT_URL: &str = "https://api.instabox.sh";
/// Where the account's API keys are made.
pub const SETUP_URL: &str = "https://dashboard.instabox.sh/api-keys";
/// The folder `exec` runs in and `sync` copies back: under the sandbox
/// user's home (`/data/home` for `dev`), whatever user it logs in as.
pub const WORK_DIR: &str = "\"${HOME:-/tmp}/work\"";

/// instabox.sh as its errors name it. A 403 that is a plan's limit, not a
/// bad key, is passed on by its own code.
pub static INSTABOX: Provider = Provider {
    name: "instabox.sh",
    passed_on: &["spec_not_allowed", "template_not_allowed", "template_limit", "template_job_only", "machine_cooldown"],
    v12_codes: true,
};

/// instabox.sh's sizes on its paid plans, smallest first: each one's name,
/// vCPUs and GiB of memory. `default` is what a sandbox asked none gets.
pub const SIZES: &[(&str, u32, u32); 4] = &[("small", 2, 4), ("default", 4, 8), ("large", 8, 16), ("xlarge", 16, 32)];
const SIZE_NAMES: [&str; 4] = [SIZES[0].0, SIZES[1].0, SIZES[2].0, SIZES[3].0];
/// The size a sandbox gets when it asks for none.
pub const DEFAULT_SIZE: &str = "default";
/// The most `create --vcpu` and `--ram-gb` ask (Builder's largest size).
pub const MAX_VCPU: u32 = 16;
pub const MAX_RAM_GB: u32 = 32;
/// The GPU types instabox.sh's GPU templates offer (paid plans only): the
/// name pill shows and `describe.resources.gpus` declares, and the name
/// instabox.sh's `gpu` takes on create. Cheapest first ($/hr: 0.49, 0.59,
/// 0.64, 0.99, 2.09, 2.69, 3.00), the order a member's Max GPU is read in.
pub const GPUS: &[(&str, &str)] =
    &[("T4", "t4"), ("RTX4090", "rtx4090"), ("L4", "l4"), ("RTX5090", "rtx5090"), ("A100", "a100"), ("PRO6000", "pro6000"), ("H100", "h100")];
/// The Linux templates `describe.resources.templates` offers, in the order
/// pill shows them (`GET /v1/templates`). Another of the account's is taken
/// by name all the same.
pub const TEMPLATES: &[&str] = &["t3os", "agent-browser", "universal", "omarchy", "minimal", "android", "t3"];
/// What instabox.sh starts a sandbox from when `templateId` is left out.
pub const DEFAULT_TEMPLATE: &str = "agent-browser";
/// The template a macOS sandbox is made from (`GET /v1/templates`).
pub const MACOS_TEMPLATE: &str = "macos";
/// A macOS sandbox's Mac, as instabox.sh gives every one: Apple Silicon,
/// 12 vCPUs, 24 GiB, with the Xcode Command Line Tools, leased 24 hours at
/// least.
pub const MACOS_VCPU: u32 = 12;
pub const MACOS_RAM_GB: u32 = 24;
pub const MACOS_LEASE_HOURS: u32 = 24;
/// The template a Windows sandbox is made from, and the sizes one comes in:
/// instabox.sh's from its default up, each with a licence billed by vCPU.
pub const WINDOWS_TEMPLATE: &str = "windows";
pub const WINDOWS_SIZES: [(&str, u32, u32); 3] = [SIZES[1], SIZES[2], SIZES[3]];
/// The template an Android sandbox is made from, the container its phone
/// runs in, and the least it runs in: instabox.sh's default size.
pub const ANDROID_TEMPLATE: &str = "android";
pub const ANDROID_CONTAINER: &str = "instabox-android";
/// `--os`'s values.
pub const OS_NAMES: [&str; 4] = ["linux", "macos", "windows", "android"];

/// What a sandbox runs, as `--os` names it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Os {
    #[default]
    Linux,
    Macos,
    Windows,
    Android,
}

impl Os {
    pub fn as_str(self) -> &'static str {
        match self {
            Os::Linux => OS_NAMES[0],
            Os::Macos => OS_NAMES[1],
            Os::Windows => OS_NAMES[2],
            Os::Android => OS_NAMES[3],
        }
    }

    /// Its name as a person reads it.
    fn name(self) -> &'static str {
        match self {
            Os::Linux => "Linux",
            Os::Macos => "macOS",
            Os::Windows => "Windows",
            Os::Android => "Android",
        }
    }

    /// `--os`'s value: one of [`OS_NAMES`].
    pub fn asked(raw: &str) -> Result<Os, Fail> {
        one_of("--os", raw, &OS_NAMES)?;
        Ok(Os::of(raw).unwrap_or_default())
    }

    /// The one a word or a template's id names; none for any other.
    fn of(word: &str) -> Option<Os> {
        [Os::Linux, Os::Macos, Os::Windows, Os::Android].into_iter().find(|os| os.as_str() == word)
    }

    /// The template it is made from alone; none for Linux, which has many.
    fn template(self) -> Option<&'static str> {
        match self {
            Os::Linux => None,
            Os::Macos => Some(MACOS_TEMPLATE),
            Os::Windows => Some(WINDOWS_TEMPLATE),
            Os::Android => Some(ANDROID_TEMPLATE),
        }
    }
}
/// Ports instabox.sh keeps for itself (the desktop's VNC and Orca).
pub const RESERVED_PORTS: &[u16] = &[5901, 6768];
/// `--ttl`'s seconds become `archiveSeconds`: the sandbox is stopped (its
/// files kept) then, if it still runs. instabox.sh takes 60 to 86400.
const TTL_LEAST_S: u64 = 600;
const TTL_MOST_S: u64 = 86_400;
/// The most of stdin `exec` passes on, and what goes in one request as
/// text (instabox.sh takes at most 1 MiB of UTF-8).
const STDIN_MOST: usize = 5 * 1024 * 1024;
const STDIN_INLINE: usize = 1_000_000;
/// Raw bytes per staged piece of stdin: 768 KiB of base64.
const STAGE_PIECE: usize = 576 * 1024;
/// How long a command may run (pill gives `exec` 120 s).
const COMMAND_S: u64 = 115;
/// The exit code of a command stopped for running too long (as `timeout`).
pub const TIMED_OUT_EXIT: i32 = 124;
/// How long a member's command may run: less than pill's 120 s for `exec`,
/// so what it wrote can still be read back when it runs too long.
pub const EXEC_S: u64 = 100;
/// All of an `exec` (pill gives it 120 s), when pill gives no time.
const EXEC_WITHIN: Duration = Duration::from_secs(117);
/// The least time removing a scratch file is given, though its request was let
/// go of or has none left: within the 3 seconds pill still waits then.
const TIDY_LEAST: Duration = Duration::from_secs(2);
/// The least time left worth asking the sandbox once more after a command.
const READ_BACK_LEAST: Duration = Duration::from_secs(5);
/// Raw bytes of each of stdout and stderr a command's own answer carries
/// (about 820 KB of base64 each, under instabox.sh's 1 MiB cut of a
/// stream), and the most of each `exec` passes on (instabox.sh's own cut).
pub const EXEC_PIECE: usize = 600 * 1024;
pub const OUTPUT_MOST: usize = 1024 * 1024;
/// What marks a command's report among what its login shell prints.
const EXEC_MARK: &str = "pill-exec-";
/// `sync`: raw bytes read back per request (about 700 KB of base64, under
/// instabox.sh's 1 MiB output cut), the most it brings back, and how long
/// it may take in all.
const SYNC_PIECE: usize = 512 * 1024;
const SYNC_MOST: u64 = 256 * 1024 * 1024;
const SYNC_WITHIN: Duration = Duration::from_secs(COMMAND_S);
/// All `stop`, `kill`, `destroy` and `count` may take: pill gives a read or
/// a stop 30 s.
const OVERALL_MS: u64 = 25_000;
const CREATE_WAIT_MS: u64 = CREATE_WAIT.as_millis() as u64;
const RESUME_WAIT_MS: u64 = RESUME_WAIT.as_millis() as u64;
/// instabox.sh's longest long-poll of an operation.
const OP_WAIT_S: u64 = 25;
/// Sandboxes asked for per page.
const PAGE: u32 = 100;
/// The least time `create` keeps for making the work folder once its
/// sandbox runs; with less, `exec` makes it.
const MKDIR_LEAST: Duration = Duration::from_secs(5);
/// How long `screen-start` waits for a screen: a template without a desktop
/// installs one first (about half a minute), and a phone boots.
const SCREEN_WAIT_MS: u64 = 180_000;
/// How long one `screen-action` may take, when pill gives no time.
const ACTION_WITHIN_MS: u64 = 60_000;
/// The least time `create` keeps, after waiting out a `429 rate_limited`,
/// for the create itself and its sandbox to start.
const CREATE_AFTER_WAIT: Duration = Duration::from_secs(15);

/// instabox.sh's states a sandbox is active in, and waking in.
const ACTIVE: &[&str] = &["creating", "starting", "running", "resuming"];
const STARTING: &[&str] = &["creating", "starting", "resuming"];
/// instabox.sh's states of a sandbox on its way out (`MachineState`): it
/// answers `deleting` for a moment after a delete, then 404.
pub const GOING: &[&str] = &["deleting", "deleted"];

/// Where the plugin runs: its environment, read once per command.
pub struct Env {
    /// The daemon's client, asking for one request ([`daemon`]); none for a
    /// command run by itself, which makes its own.
    client: Option<Api>,
    pub key: Option<String>,
    pub base: String,
    /// [`TEMPLATE_VAR`]'s template, if it names one.
    pub template: Option<String>,
    /// When the call began: every wait ends in time from here, not from
    /// when the client was ready.
    pub started: Instant,
    /// The wait between looks.
    pub poll: Duration,
    /// How long `create` waits for a sandbox to run, `resume` for one to
    /// run again (each cut to end before `PILL_SANDBOX_TIMEOUT_S`).
    pub create_wait: Duration,
    pub resume_wait: Duration,
    /// How long `exec` asks again while its sandbox is still starting.
    pub exec_wait: Duration,
    /// All an `exec` may take, its output read back included.
    pub exec_within: Duration,
    /// All `stop`, `kill`, `destroy` and `count` may take, within the call's
    /// time when pill gives one.
    pub overall: Duration,
    /// How long `screen-start` waits for a screen to run.
    pub screen_wait: Duration,
    /// All one `screen-action` may take.
    pub action_within: Duration,
}

impl Env {
    /// The environment a command is run with.
    pub fn from_process() -> Env {
        let call_s = call_timeout(pill_sandbox_sdk::util::var(pill_sandbox_sdk::TIMEOUT_VAR).as_deref());
        Env::given(call_s.map(Duration::from_secs))
    }

    /// The environment of a call that begins now and that pill gives `call`
    /// in all.
    fn given(call: Option<Duration>) -> Env {
        use pill_sandbox_sdk::util::{first_var, millis, var};
        let started = Instant::now();
        let wait = |name: &str, given: u64, not_given: u64| {
            let asked: Option<u64> = var(name).and_then(|v| v.parse().ok());
            within_time(Duration::from_millis(asked.unwrap_or(if call.is_some() { given } else { not_given })), call)
        };
        Env {
            client: None,
            key: first_var(&[KEY_VAR, CREDENTIAL_VAR]),
            base: var(URL_VAR).unwrap_or_else(|| DEFAULT_URL.to_owned()),
            template: var(TEMPLATE_VAR).map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()),
            started,
            poll: millis("PILL_SANDBOX_INSTABOX_POLL_MS", 1_000),
            create_wait: wait("PILL_SANDBOX_INSTABOX_CREATE_WAIT_MS", CREATE_WAIT_MS, CREATE_WAIT_MS),
            resume_wait: wait("PILL_SANDBOX_INSTABOX_RESUME_WAIT_MS", RESUME_WAIT_MS, OVERALL_MS),
            exec_wait: millis("PILL_SANDBOX_INSTABOX_EXEC_WAIT_MS", 30_000),
            exec_within: within_time(EXEC_WITHIN, call),
            overall: within_time(millis("PILL_SANDBOX_INSTABOX_DEADLINE_MS", OVERALL_MS), call),
            screen_wait: wait("PILL_SANDBOX_INSTABOX_SCREEN_WAIT_MS", SCREEN_WAIT_MS, SCREEN_WAIT_MS),
            action_within: wait("PILL_SANDBOX_INSTABOX_ACTION_MS", ACTION_WITHIN_MS, ACTION_WITHIN_MS),
        }
    }

    fn api(&self) -> Result<Api, Fail> {
        if let Some(api) = &self.client {
            return Ok(api.clone());
        }
        let key = self.key.as_deref().ok_or_else(|| Fail::new(1, codes::NO_CREDENTIAL, format!("no instabox.sh key: set {KEY_VAR} (or {CREDENTIAL_VAR})")))?;
        client(&self.base, key).map_err(|why| Fail::new(1, codes::INTERNAL, why))
    }

    /// The end of `what`, which may take `wait` from the call's start.
    fn deadline(&self, wait: Duration, what: &'static str) -> Deadline {
        Deadline::within(wait.saturating_sub(self.started.elapsed()), what)
    }
}

/// A client of instabox.sh at `base`, sending its key as `X-API-Key`.
pub fn client(base: &str, key: &str) -> Result<Api, String> {
    Api::new(&INSTABOX, base, Auth::Header("X-API-Key".into(), key.to_owned()), concat!("pill-sandbox-instabox/", env!("CARGO_PKG_VERSION")))
}

/// An API's refusal as the spec says it: `no_capacity` (no host has room)
/// and `quota_exceeded` (the plan's sandbox limit, "sandbox limit reached
/// (1 of 1)") are `capacity_exhausted`, so pill tries the next provider;
/// `template_not_allowed` (a GPU, macOS or other template the plan does
/// not offer) is `payment_required`; `minimum_lease_required` (a Mac's
/// lease not accepted) is `unsupported`, so pill passes the provider over
/// for the job without counting it failing. The provider's message is kept.
fn fail(err: ApiError) -> Fail {
    let code = match err.code() {
        "no_capacity" | "quota_exceeded" => Some(codes::CAPACITY_EXHAUSTED),
        "template_not_allowed" => Some(codes::PAYMENT_REQUIRED),
        "minimum_lease_required" => Some(codes::UNSUPPORTED),
        _ => None,
    };
    let mut fail: Fail = err.into();
    if let Some(code) = code {
        fail.code = code.into();
    }
    fail
}

fn gone(err: &ApiError) -> bool {
    matches!(err.status(), Some(404 | 410))
}

/// How long instabox.sh asks to be left alone before a request is sent
/// again: its `retryAfterSeconds` (the `Retry-After` header's value in the
/// body), else the "try again in N seconds" of its message.
pub fn retry_after(err: &ApiError) -> Option<Duration> {
    let body = err.body().and_then(|b| b.get("error")).filter(|e| e.is_object());
    if let Some(s) = body.and_then(|e| e.get("retryAfterSeconds")).and_then(Value::as_u64).filter(|s| *s > 0) {
        return Some(Duration::from_secs(s));
    }
    let message = body.and_then(|e| e.get("message")).and_then(Value::as_str).unwrap_or("");
    let lower = message.to_ascii_lowercase();
    let at = lower.find("try again in ")? + "try again in ".len();
    let digits: String = lower[at..].chars().take_while(char::is_ascii_digit).collect();
    let n: u64 = digits.parse().ok().filter(|n| *n > 0)?;
    let unit = lower[at + digits.len()..].trim_start();
    Some(if unit.starts_with("ms") || unit.starts_with("milli") { Duration::from_millis(n) } else if unit.starts_with("min") { Duration::from_secs(n * 60) } else { Duration::from_secs(n) })
}

/// A moment's trouble worth looking again after: no answer, or a gateway's.
fn passing(err: &ApiError) -> bool {
    err.is_network() || err.status().is_some_and(|s| s >= 500)
}

/// `create --size`'s value: one of [`SIZES`].
pub fn size(raw: &str) -> Result<&'static str, Fail> {
    one_of("--size", raw, &SIZE_NAMES)
}

/// `create --gpu`'s value: one of [`GPUS`], in any case, as instabox.sh's
/// `gpu` takes it.
pub fn gpu(raw: &str) -> Result<&'static str, Fail> {
    GPUS.iter().find(|(shown, _)| shown.eq_ignore_ascii_case(raw)).map(|(_, wire)| *wire).ok_or_else(|| {
        let names: Vec<&str> = GPUS.iter().map(|(shown, _)| *shown).collect();
        Fail::invalid_input(format!("`--gpu` is one of {}, not `{}`", names.join(", "), raw.chars().take(40).collect::<String>()))
    })
}

/// The vCPUs and GiB of memory of one of instabox.sh's sizes.
pub fn resources(size: &str) -> Option<(u32, u32)> {
    SIZES.iter().find(|(name, _, _)| *name == size).map(|(_, cpu, ram)| (*cpu, *ram))
}

/// The size a vCPU and memory pair is, if it is one.
fn size_named(vcpu: u32, ram_gb: u32) -> Option<&'static str> {
    SIZES.iter().find(|(_, c, r)| *c == vcpu && *r == ram_gb).map(|(name, _, _)| *name)
}

/// instabox.sh's sizes as `describe.resources` says them (v1.2).
pub fn describe_resources() -> DescribeResources {
    let (default_vcpu, default_ram_gb) = resources(DEFAULT_SIZE).unwrap_or((4, 8));
    DescribeResources {
        sizes: SIZES.iter().map(|(name, cpu, ram)| SizeTier::new(name, *cpu, *ram)).collect(),
        max_vcpu: Some(MAX_VCPU),
        max_ram_gb: Some(MAX_RAM_GB),
        default_vcpu: Some(default_vcpu),
        default_ram_gb: Some(default_ram_gb.into()),
        gpus: GPUS.iter().map(|(shown, _)| (*shown).to_owned()).collect(),
        macos: Some(DescribeMacos { min_lease_hours: Some(MACOS_LEASE_HOURS), vcpu: Some(MACOS_VCPU), ram_gb: Some(MACOS_RAM_GB), xcode_preinstalled: false }),
        windows: Some(DescribeWindows { sizes: WINDOWS_SIZES.iter().map(|(name, cpu, ram)| SizeTier::new(name, *cpu, *ram)).collect(), default_vcpu: Some(default_vcpu), default_ram_gb: Some(default_ram_gb), license_surcharge: true }),
        android: Some(DescribeAndroid { default_vcpu: Some(default_vcpu), default_ram_gb: Some(default_ram_gb), template: Some(ANDROID_TEMPLATE.into()) }),
        templates: TEMPLATES.iter().map(|t| (*t).to_owned()).collect(),
    }
}

/// The options `create` takes besides `image` and `thread`.
fn create_options() -> Vec<String> {
    ["project", "ttl", "isolated", "size", "vcpu", "ram_gb", "gpu", "os", "endpoint_port"].map(String::from).to_vec()
}

/// The handshake: no network, no key needed.
pub fn describe() -> Value {
    let d = Describe {
        api: API,
        name: "instabox.sh".into(),
        secrets: vec![KEY_VAR.into()],
        setup_url: Some(SETUP_URL.into()),
        create: create_options(),
        fields: Fields { active_count: true, live_sandboxes: true, owning_thread: true, image: true, age: true, resources: true, stop_action: true, warm_bases: false },
        // instabox.sh has no inbound modes: a sandbox takes no connection
        // but through its API and the ports it publishes.
        capabilities: Some(Capabilities { endpoint: true, resume: true, screen: true, screen_stream: true, screen_vnc: true, daemon: true, ..Capabilities::default() }),
        resources: Some(describe_resources()),
        tier: None,
    };
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// The sandbox in an answer: an operation's `machine`, or the answer.
fn machine_of(v: &Value) -> &Value {
    match v.get("machine") {
        Some(inner) if inner.is_object() => inner,
        _ => v,
    }
}

fn state_of(machine: &Value) -> &str {
    machine.get("state").and_then(Value::as_str).unwrap_or("")
}

/// Running and taking commands: `runtime.ready`, its host answering.
fn ready(machine: &Value) -> bool {
    let runtime = machine.get("runtime");
    state_of(machine) == "running" && runtime.and_then(|r| r.get("ready")).and_then(Value::as_bool) == Some(true) && runtime.and_then(|r| r.get("hostUnreachable")).and_then(Value::as_bool) != Some(true)
}

/// The spec's state for an instabox.sh sandbox: `running` once it takes
/// commands, `starting` while it wakes, `stopped` otherwise (paused and
/// stopped alike: `resume` wakes either).
pub fn spec_state(machine: &Value) -> &'static str {
    let state = state_of(machine);
    if ready(machine) {
        "running"
    } else if state == "running" || STARTING.contains(&state) {
        "starting"
    } else {
        "stopped"
    }
}

fn last_error(machine: &Value) -> String {
    machine.get("lastError").and_then(|e| e.get("message")).and_then(Value::as_str).filter(|m| !m.is_empty()).map(|m| format!(": {}", m.chars().take(300).collect::<String>())).unwrap_or_default()
}

/// The template a sandbox was made from, as instabox.sh says it, and its
/// version where it says one.
fn template_of(machine: &Value) -> Option<(&str, Option<&str>)> {
    let said = machine.get("template")?;
    let word = |key: &str| said.get(key).and_then(Value::as_str).filter(|v| !v.is_empty());
    Some((word("id")?, word("version")))
}

/// A size `--image` names, in any case.
fn image_size(image: &str) -> Option<&'static str> {
    SIZE_NAMES.iter().copied().find(|s| s.eq_ignore_ascii_case(image))
}

/// One sandbox as `list` shows it: the declared fields alone.
pub fn list_item(machine: &Value, now: i64) -> Option<Value> {
    let id = machine.get("id")?.as_str()?;
    let mut item = Map::new();
    item.insert("id".into(), json!(id));
    let meta = machine.get("metadata");
    for (label, key) in [("pill.thread", "thread"), ("pill.project", "project")] {
        if let Some(v) = meta.and_then(|m| m.get(label)).and_then(Value::as_str).filter(|v| !v.is_empty()) {
            item.insert(key.into(), json!(v));
        }
    }
    if let Some(created) = machine.get("createdAt").and_then(epoch_s) {
        item.insert("up_s".into(), json!((now - created).max(0)));
    }
    if let Some(name) = machine.get("name").and_then(Value::as_str).map(clean_name).filter(|n| !n.is_empty()) {
        item.insert("name".into(), json!(name));
    }
    let kept = |key: &str| meta.and_then(|m| m.get(key)).and_then(Value::as_str).filter(|v| !v.is_empty());
    if let Some(image) = template_of(machine).map(|(id, _)| id).or_else(|| kept("pill.template")).or_else(|| kept("pill.os")) {
        item.insert("image".into(), json!(image));
    }
    let spec = machine.get("spec");
    if let Some(cpu) = positive(spec.and_then(|s| s.get("vcpus"))) {
        item.insert("vcpu".into(), cpu);
    }
    if let Some(mib) = spec.and_then(|s| s.get("memMiB")).and_then(Value::as_f64).filter(|m| m.is_finite() && *m > 0.0) {
        item.insert("mem_gb".into(), positive(Some(&json!((mib / 1024.0 * 100.0).round() / 100.0))).unwrap_or(json!(0)));
    }
    Some(Value::Object(item))
}

/// Runs one command. `stdin` is read by `exec` alone.
pub fn run(args: &[String], env: &Env, stdin: &mut dyn FnMut() -> Result<Option<Vec<u8>>, Fail>) -> Result<Done, Fail> {
    let Some(command) = args.first() else {
        return Err(Fail::usage("name a command: describe, count, list, create, status, exec, sync, stop, kill, destroy, endpoint, resume, daemon or a screen's (screen-start, screen-action, ...)"));
    };
    let rest = &args[1..];
    match command.as_str() {
        "describe" => Ok(Done::Json(describe())),
        "count" => {
            options(rest, &[])?;
            count(&env.api()?, env).map(Done::Json)
        }
        "list" => {
            let given = options(rest, &["--cursor", "--project"])?;
            list(&env.api()?, option(&given, "--cursor"), option(&given, "--project")).map(Done::Json)
        }
        "create" => {
            let (valued, isolated) = flag(rest, "--isolated")?;
            let given = options(&valued, &["--image", "--thread", "--project", "--ttl", "--size", "--vcpu", "--ram-gb", "--gpu", "--os", "--endpoint-port"])?;
            let image = option(&given, "--image").ok_or_else(|| Fail::usage("`create` needs `--image`"))?;
            let thread = label("--thread", option(&given, "--thread").ok_or_else(|| Fail::usage("`create` needs `--thread`"))?)?;
            let project = option(&given, "--project").map(|p| label("--project", p)).transpose()?;
            let opts = CreateOpts {
                project,
                ttl_s: option(&given, "--ttl").map(|t| ttl_s(t, TTL_LEAST_S, TTL_MOST_S)).transpose()?,
                size: option(&given, "--size").map(size).transpose()?,
                vcpu: option(&given, "--vcpu").map(|v| count_up_to("--vcpu", v, MAX_VCPU)).transpose()?,
                ram_gb: option(&given, "--ram-gb").map(|v| count_up_to("--ram-gb", v, MAX_RAM_GB)).transpose()?,
                gpu: option(&given, "--gpu").map(gpu).transpose()?,
                isolated,
                os: option(&given, "--os").map(Os::asked).transpose()?.unwrap_or_default(),
                endpoint_port: option(&given, "--endpoint-port").map(|p| port_of("--endpoint-port", p).and_then(publishable)).transpose()?,
            };
            if opts.size.is_some() && (opts.vcpu.is_some() || opts.ram_gb.is_some()) {
                return Err(Fail::invalid_input("name a `--size`, or `--vcpu` and `--ram-gb`, not both"));
            }
            opts.check_os()?;
            opts.check_gpu(image)?;
            create(&env.api()?, env, image, thread, &opts).map(Done::Json)
        }
        "status" | "stop" | "kill" | "destroy" | "resume" => {
            let (before, id, more) = after_dashes(rest, command)?;
            options(before, &[])?;
            no_more(more, command)?;
            let api = env.api()?;
            match command.as_str() {
                "status" => status(&api, id),
                "stop" => stop(&api, env, id, false),
                "kill" => stop(&api, env, id, true),
                "destroy" => destroy(&api, env, id),
                _ => resume(&api, env, id),
            }
            .map(Done::Json)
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
            sync(&env.api()?, env, id, Path::new(to)).map(Done::Json)
        }
        "endpoint" => {
            // Its options may come before `--` or after the id.
            let (before, id, more) = after_dashes(rest, "endpoint")?;
            let opts: Vec<String> = before.iter().chain(more).cloned().collect();
            let (valued, public) = flag(&opts, "--public")?;
            let given = options(&valued, &["--port"])?;
            let port = port(option(&given, "--port").ok_or_else(|| Fail::usage("`endpoint` needs `--port <p>`"))?).and_then(publishable)?;
            endpoint(&env.api()?, env, id, port, public).map(Done::Json)
        }
        _ if command.starts_with("screen-") => screen::run(command, rest, env, stdin),
        "warm" => Err(Fail::unsupported("instabox.sh keeps no warm bases for pill (`warm_bases` is not declared)")),
        // v1.4's and v1.7's, which it does not declare.
        "endpoint-revoke" | "upload-tar" => Err(Fail::unsupported(format!("instabox.sh has no `{command}` for pill (it is not declared)"))),
        "daemon" => Err(Fail::usage("`daemon` is run alone, with nothing after it")),
        other => Err(Fail::unknown_command(other)),
    }
}

/// `daemon` (v1.7): every command but a screen's, many at once, on one client
/// whose connections to instabox.sh are kept from one to the next. Its key is
/// looked at first ([`Api::for_daemon`]).
fn daemon(env: &Env) -> i32 {
    let said = pill_sandbox_sdk::Daemon { plugin: "pill-sandbox-instabox", secrets: env.key.iter().cloned().collect(), takes: create_options() };
    pill_sandbox_sdk::daemon::run(said, || {
        let api = env.api()?.for_daemon(&format!("/v1/machines?limit=1&metadata={}", query("pill:1")))?;
        Ok(move |ticket: &Ticket, asked: &Asked| {
            let env = Env { client: Some(api.with_ticket(ticket.clone())), ..Env::given(ticket.time_left()) };
            run(&asked.args, &env, &mut || stdin_of(asked))
        })
    })
}

/// What a daemon's `exec` is given on stdin: at most [`STDIN_MOST`] bytes.
fn stdin_of(asked: &Asked) -> Result<Option<Vec<u8>>, Fail> {
    let Some(b64) = &asked.stdin_b64 else { return Ok(None) };
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| Fail::usage("`stdin_b64` is not base64"))?;
    if bytes.len() > STDIN_MOST {
        return Err(Fail::new(1, codes::BAD_STDIN, format!("stdin is past {} MiB", STDIN_MOST / (1024 * 1024))));
    }
    Ok(Some(bytes))
}

/// `port`, unless it is one instabox.sh keeps ([`RESERVED_PORTS`]).
fn publishable(port: u16) -> Result<u16, Fail> {
    if RESERVED_PORTS.contains(&port) {
        return Err(Fail::invalid_input(format!("port {port} is instabox.sh's own (5901 and 6768 are kept for its desktop and Orca)")));
    }
    Ok(port)
}

/// A thread's or project's id as a metadata value: at most 512 characters
/// and no control characters (instabox.sh's limit).
fn label<'a>(option: &str, raw: &'a str) -> Result<&'a str, Fail> {
    if raw.is_empty() || raw.chars().count() > 512 || raw.chars().any(char::is_control) {
        return Err(Fail::invalid_input(format!("`{option}` is 1 to 512 characters, none of them a control character")));
    }
    Ok(raw)
}

/// One page of pill's sandboxes (metadata `pill=1`), and the next's cursor.
fn page(api: &Api, cursor: Option<&str>, project: Option<&str>, within: Duration) -> Result<(Vec<Value>, Option<String>), Fail> {
    let mut path = format!("/v1/machines?limit={PAGE}&metadata={}", query("pill:1"));
    if let Some(project) = project {
        path.push_str(&format!("&metadata={}", query(&format!("pill.project:{project}"))));
    }
    if let Some(cursor) = cursor {
        path.push_str(&format!("&cursor={}", query(cursor)));
    }
    let got = api.call(Method::GET, &path, None, &[], within).map_err(fail)?;
    let Some(Value::Array(items)) = got.get("machines") else {
        return Err(Fail::bad_answer("instabox.sh's list of sandboxes is not a list"));
    };
    let next = got.get("nextCursor").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_owned);
    Ok((items.clone(), next))
}

/// Active, and pill's own (metadata `pill=1`): checked here too, so a
/// server that ignored the filter never shows another sandbox to pill.
fn active(machine: &Value) -> bool {
    ACTIVE.contains(&state_of(machine)) && machine.get("metadata").and_then(|m| m.get("pill")).and_then(Value::as_str) == Some("1")
}

/// `count`: pill's active sandboxes, every page. Pages left past the
/// deadline are an error, never a short count.
pub fn count(api: &Api, env: &Env) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, "count");
    let (mut n, mut cursor) = (0u64, None::<String>);
    for _ in 0..500 {
        let (items, next) = page(api, cursor.as_deref(), None, deadline.request()?)?;
        n += items.iter().filter(|m| active(m)).count() as u64;
        match next {
            Some(next) if Some(&next) != cursor.as_ref() => cursor = Some(next),
            _ => return Ok(json!({ "active": n })),
        }
    }
    Err(Fail::timeout("instabox.sh's list of sandboxes did not end within 500 pages"))
}

/// `list`: one page of pill's active sandboxes, of one project if asked.
pub fn list(api: &Api, cursor: Option<&str>, project: Option<&str>) -> Result<Value, Fail> {
    let (items, next) = page(api, cursor, project, REQUEST)?;
    let now = now_s();
    let sandboxes: Vec<Value> = items.iter().filter(|m| active(m)).filter_map(|m| list_item(m, now)).collect();
    Ok(json!({ "sandboxes": sandboxes, "next": next }))
}

fn get(api: &Api, id: &str, within: Duration) -> Result<Value, ApiError> {
    api.call(Method::GET, &format!("/v1/machines/{}", segment(id)), None, &[], within).map(|v| machine_of(&v).clone())
}

/// Whether an answer is an operation (`op_...` with its `machineId`), not
/// the sandbox itself.
fn is_operation(v: &Value) -> bool {
    v.get("machineId").is_some() || v.get("id").and_then(Value::as_str).is_some_and(|id| id.starts_with("op_"))
}

/// One change of a sandbox, sent with its own `Idempotency-Key` (and
/// `extra` headers). An answer lost on the way, or a gateway's, is asked
/// again once with the same key: instabox.sh makes one change for it. The
/// outer error is the call's time running out.
fn change(api: &Api, method: Method, path: &str, body: Option<&Value>, extra: &[(&str, &str)], deadline: &Deadline) -> Result<Result<Value, ApiError>, Fail> {
    change_under(&idempotency_key("pill-"), &mut false, api, method, path, body, extra, deadline)
}

/// [`change`] under the caller's own `key`: `unsure` is set once an answer was
/// lost, as the change may have been made then whatever a later answer says.
#[allow(clippy::too_many_arguments)]
fn change_under(key: &str, unsure: &mut bool, api: &Api, method: Method, path: &str, body: Option<&Value>, extra: &[(&str, &str)], deadline: &Deadline) -> Result<Result<Value, ApiError>, Fail> {
    let mut headers: Vec<(&str, &str)> = vec![("Idempotency-Key", key)];
    headers.extend_from_slice(extra);
    let mut lost = |got: &Result<Value, ApiError>| {
        let lost = got.as_ref().is_err_and(ApiError::is_transient);
        *unsure |= lost;
        lost
    };
    let got = api.call(method.clone(), path, body, &headers, deadline.request()?);
    if !lost(&got) || deadline.left() <= Duration::from_secs(2) {
        return Ok(got);
    }
    api.pause(Duration::from_millis(500));
    let got = api.call(method, path, body, &headers, deadline.request()?);
    lost(&got);
    Ok(got)
}

/// The codes a hub reads as "nothing was made" (the spec's `--job`), and a
/// daemon's `cancelled`, which says so too: never given once a sandbox may
/// have been.
const REFUSALS: [&str; 9] = ["invalid_input", "unsupported", "size_refused", "unauthorized", "forbidden", "api_key_action_forbidden", "quota_exceeded", "rate_limited", codes::CANCELLED];

/// Why a `create` was not taken. Once `unsure` whether an earlier ask made a
/// sandbox, a code that says none was ([`REFUSALS`]) is about the last ask
/// alone: `create_failed`, and the hub looks for the sandbox.
fn not_made(fail: Fail, unsure: bool) -> Fail {
    if !unsure || !REFUSALS.iter().any(|c| c.eq_ignore_ascii_case(fail.code.trim())) {
        return fail;
    }
    Fail::new(1, codes::CREATE_FAILED, format!("{}; an earlier answer was lost, so a sandbox may have been made", fail.message))
}

/// How an operation ended, as far as it was waited for.
enum OpEnd {
    /// `succeeded`: the operation as it is then (its `machine` among it).
    Succeeded(Value),
    /// Still going when the time ran out.
    Pending,
}

/// A failed operation as `code` (`create_failed`, `resume_failed`, ...):
/// `no_capacity` is `capacity_exhausted` whatever the change.
fn op_failed(op: &Value, code: &str) -> Fail {
    let err = op.get("error");
    let theirs = err.and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("");
    let said: String = err.and_then(|e| e.get("message")).and_then(Value::as_str).unwrap_or("no reason given").chars().take(400).collect();
    let what = op.get("type").and_then(Value::as_str).unwrap_or("change");
    let machine = op.get("machineId").and_then(Value::as_str).unwrap_or("the sandbox");
    let code = if theirs == "no_capacity" { codes::CAPACITY_EXHAUSTED } else { code };
    let theirs = if theirs.is_empty() { String::new() } else { format!(" ({theirs})") };
    Fail::new(1, code, format!("instabox.sh's {what} of {machine} failed{theirs}: {said}"))
}

/// Waits for an operation to end within `deadline`, long-polling
/// `GET /v1/operations/{id}?wait=` and never past the deadline.
fn wait_op(api: &Api, env: &Env, mut op: Value, deadline: &Deadline, failed: &str) -> Result<OpEnd, Fail> {
    let id = op.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
    loop {
        match op.get("state").and_then(Value::as_str) {
            Some("succeeded") => return Ok(OpEnd::Succeeded(op)),
            Some("failed") => return Err(op_failed(&op, failed)),
            _ => {}
        }
        if id.is_empty() {
            return Err(Fail::bad_answer("instabox.sh took the change and gave no operation id"));
        }
        let left = deadline.left();
        if left < Duration::from_millis(1200) {
            return Ok(OpEnd::Pending);
        }
        // Long-poll for what is left, ending a little before it.
        let wait_s = left.as_secs().saturating_sub(2).min(OP_WAIT_S);
        let path = if wait_s > 0 { format!("/v1/operations/{}?wait={wait_s}s", segment(&id)) } else { format!("/v1/operations/{}", segment(&id)) };
        let within = Duration::from_secs(wait_s + 2).min(left.saturating_sub(Duration::from_millis(500)));
        let asked = Instant::now();
        match api.call(Method::GET, &path, None, &[], within) {
            Ok(now) => op = now,
            Err(err) if passing(&err) => {}
            Err(err) => return Err(fail(err)),
        }
        // An answer that came at once (a server that does not long-poll):
        // look again after the poll's wait, never in a busy loop.
        let quick = env.poll.saturating_sub(asked.elapsed());
        if !quick.is_zero() && !matches!(op.get("state").and_then(Value::as_str), Some("succeeded" | "failed")) {
            api.pause(quick.min(deadline.left()));
        }
    }
}

/// What `create` is given besides its base and thread.
#[derive(Debug, Clone, Default)]
pub struct CreateOpts<'a> {
    pub project: Option<&'a str>,
    /// `archiveSeconds`: stopped then, files kept.
    pub ttl_s: Option<u64>,
    /// v1.2 `--size`, which wins over a size `--image` names.
    pub size: Option<&'static str>,
    /// v1.2 `--vcpu` and `--ram-gb`: one alone takes the other at
    /// instabox.sh's 1 vCPU to 2 GiB.
    pub vcpu: Option<u32>,
    pub ram_gb: Option<u32>,
    /// v1.2 `--gpu`: one of [`GPUS`]; its size comes with the type.
    pub gpu: Option<&'static str>,
    /// None of the account's Secrets, Vault items or identities.
    pub isolated: bool,
    /// v1.3 `--os`: any but Linux is made from its OS's own template, a
    /// Mac's with its lease accepted.
    pub os: Os,
    /// v1.7 `--endpoint-port`: a port published privately once the sandbox
    /// runs, its address answered with it.
    pub endpoint_port: Option<u16>,
}

impl CreateOpts<'_> {
    /// Whether its size and GPU are ones its OS comes in: a Mac as it is,
    /// Windows in its own sizes, Android from the default size up, and none
    /// of them with a GPU.
    fn check_os(&self) -> Result<(), Fail> {
        if self.os == Os::Linux {
            return Ok(());
        }
        if self.gpu.is_some() {
            return Err(Fail::invalid_input(format!("{} sandboxes do not take GPUs (`--gpu`)", self.os.name())));
        }
        let (numbers, named) = self.sized("");
        match self.os {
            Os::Macos if self.size.is_some() || self.vcpu.is_some() || self.ram_gb.is_some() => {
                Err(Fail::invalid_input(format!("instabox.sh's macOS sandboxes are one Apple Silicon size ({MACOS_VCPU}c/{MACOS_RAM_GB}G): leave out `--size`, `--vcpu` and `--ram-gb`")))
            }
            Os::Windows if !WINDOWS_SIZES.iter().any(|(name, _, _)| Some(*name) == named) => {
                let sizes: Vec<String> = WINDOWS_SIZES.iter().map(|(name, cpu, ram)| format!("{name} ({cpu}c/{ram}G)")).collect();
                Err(Fail::invalid_input(format!("instabox.sh's Windows sandboxes are {}: name one of them (`--size`), or its `--vcpu` and `--ram-gb`", sizes.join(", "))))
            }
            Os::Android => {
                let (least_cpu, least_ram) = resources(DEFAULT_SIZE).unwrap_or((4, 8));
                match numbers {
                    Some((cpu, ram)) if cpu < least_cpu || ram < least_ram => Err(Fail::invalid_input(format!("an Android sandbox needs {least_cpu}c/{least_ram}G at least"))),
                    _ => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }

    /// Whether a GPU sandbox is asked no size, by `--size`, by numbers or by
    /// an `--image` that names one: it comes in its GPU type's own, and
    /// instabox.sh takes no other beside the GPU.
    fn check_gpu(&self, image: &str) -> Result<(), Fail> {
        let by_image = image_size(image.trim()).is_some_and(|size| size != DEFAULT_SIZE);
        if self.gpu.is_some() && (by_image || self.size.is_some() || self.vcpu.is_some() || self.ram_gb.is_some()) {
            return Err(Fail::invalid_input("instabox.sh's GPU sandboxes come in their GPU type's own size: with `--gpu`, leave out `--size`, `--vcpu`, `--ram-gb` and an `--image` that names a size"));
        }
        Ok(())
    }

    /// The vCPUs and GiB asked, and the size they are when they are one.
    fn sized(&self, image: &str) -> (Option<(u32, u32)>, Option<&'static str>) {
        match (self.vcpu, self.ram_gb) {
            (Some(c), Some(r)) => (Some((c, r)), size_named(c, r)),
            (Some(c), None) => (Some((c, c * 2)), size_named(c, c * 2)),
            (None, Some(r)) => (Some(((r / 2).max(1), r)), size_named((r / 2).max(1), r)),
            (None, None) => {
                let name = self.size.or_else(|| image_size(image)).unwrap_or(DEFAULT_SIZE);
                (resources(name).filter(|_| name != DEFAULT_SIZE), Some(name))
            }
        }
    }
}

/// A sandbox's name: `pill-`, the thread's id as instabox.sh takes a name
/// (lowercase letters, digits and `-`), and `suffix`, so two never clash.
pub fn machine_name(thread: &str, suffix: &str) -> String {
    let mut slug = String::new();
    for c in thread.chars() {
        let c = if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' };
        if !(c == '-' && (slug.is_empty() || slug.ends_with('-'))) {
            slug.push(c);
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        format!("pill-{suffix}")
    } else {
        format!("pill-{slug}-{suffix}")
    }
}

/// Whether `image` names no template: left blank, `default`, or a size
/// (`--image large`, a size as it always was).
fn names_no_template(image: &str) -> bool {
    image.is_empty() || image_size(image).is_some()
}

/// A template's name as instabox.sh takes it in `templateId`: its id
/// (lowercase letters, digits, `-` and `_`, at most 64), with a version
/// after `@` if one is asked. Never `macos`, `windows` or a GPU's: those
/// are asked by `--os` and `--gpu`, which pill holds to what the member
/// allows.
pub fn template(raw: &str) -> Result<String, Fail> {
    let shown: String = raw.chars().take(100).collect();
    let (base, version) = raw.split_once('@').map_or((raw, None), |(b, v)| (b, Some(v)));
    let base = base.to_ascii_lowercase();
    match base.as_str() {
        "macos" => return Err(Fail::invalid_input(format!("`{shown}` is not a Linux template: ask for a Mac with `--os macos`"))),
        "windows" => return Err(Fail::invalid_input(format!("`{shown}` is not a Linux template: ask for Windows with `--os windows`"))),
        _ if base == "gpu" || base.starts_with("gpu-") => return Err(Fail::invalid_input(format!("`{shown}` is not a Linux template: ask for a GPU with `--gpu <type>`"))),
        _ => {}
    }
    let id_ok = base.len() <= 64 && base.starts_with(|c: char| c.is_ascii_alphanumeric()) && base.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    let version_ok = version.is_none_or(|v| (1..=64).contains(&v.len()) && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')));
    if !id_ok || !version_ok {
        return Err(Fail::invalid_input(format!("`{shown}` is not an instabox.sh template (`--image`): name one such as `t3os`, or `t3os@<version>`")));
    }
    Ok(version.map_or_else(|| base.clone(), |v| format!("{base}@{v}")))
}

/// The template a sandbox asked `image` starts from, `default` being
/// [`TEMPLATE_VAR`]'s: None where instabox.sh picks it (its own default, a
/// GPU type's) and where the OS says it. An `image` asked of a GPU sandbox,
/// a Mac, Windows or Android, which have their own, is refused, never
/// dropped.
fn chosen_template(image: &str, default: Option<&str>, opts: &CreateOpts) -> Result<Option<String>, Fail> {
    let image = image.trim();
    let asked = Some(image).filter(|i| !names_no_template(i));
    if let Some(own) = opts.os.template() {
        return match asked.filter(|i| !i.eq_ignore_ascii_case(own)) {
            Some(_) => Err(Fail::invalid_input(format!("{} sandboxes start from instabox.sh's `{own}` template alone: leave out `--image`", opts.os.name()))),
            None => Ok(None),
        };
    }
    if opts.gpu.is_some() {
        return match asked {
            Some(_) => Err(Fail::invalid_input("a GPU sandbox starts from its GPU type's own template: leave out `--image` with `--gpu`")),
            None => Ok(None),
        };
    }
    asked.or_else(|| default.map(str::trim).filter(|t| !names_no_template(t))).map(template).transpose()
}

/// The body `create` sends instabox.sh (`CreateMachineRequest`, which
/// refuses any key it does not know).
///
/// `template` is what [`chosen_template`] gave.
fn create_body(image: &str, template: Option<&str>, thread: &str, opts: &CreateOpts, suffix: &str) -> Value {
    let mut meta = Map::new();
    meta.insert("pill".into(), json!("1"));
    meta.insert("pill.thread".into(), json!(thread));
    if let Some(project) = opts.project.filter(|p| !p.is_empty()) {
        meta.insert("pill.project".into(), json!(project));
    }
    if opts.os != Os::Linux {
        meta.insert("pill.os".into(), json!(opts.os.as_str()));
    }
    if let Some(template) = template {
        meta.insert("pill.template".into(), json!(template));
    }
    let mut body = json!({ "name": machine_name(thread, suffix), "metadata": meta });
    if let Some(own) = opts.os.template() {
        body["templateId"] = json!(own);
    }
    // An image that names a size sizes a Linux sandbox alone.
    let image = if opts.os == Os::Linux { image } else { "" };
    if opts.os == Os::Macos {
        // A whole Mac, its 24-hour lease accepted (else `400
        // minimum_lease_required`); its size is the Mac's, never asked.
        body["acceptMinimumLease"] = json!(true);
    } else if let Some((vcpu, ram_gb)) = opts.sized(image).0.filter(|_| opts.gpu.is_none()) {
        // Never beside a GPU, whose type is its size.
        body["vcpus"] = json!(vcpu);
        body["memMiB"] = json!(ram_gb * 1024);
    }
    if let Some(template) = template {
        body["templateId"] = json!(template);
    }
    if let Some(gpu) = opts.gpu {
        body["gpu"] = json!(gpu);
    }
    if let Some(ttl) = opts.ttl_s {
        body["archiveSeconds"] = json!(ttl.clamp(TTL_LEAST_S, TTL_MOST_S));
    }
    if opts.isolated {
        body["secrets"] = json!([]);
        body["envSecrets"] = json!([]);
        body["vault"] = json!(false);
    }
    body
}

/// `create`: a sandbox for `thread`, waited for until it takes commands,
/// its work folder made and, asked for, [`CreateOpts::endpoint_port`]
/// published. Still starting when the time is up: `starting`.
///
/// Once it has an id it is answered with it: a port that cannot be published
/// is `endpoint_error` beside it, never a failure, and a request cancelled
/// from then on (a daemon's) is `starting`, for pill to destroy. Cancelled
/// before instabox.sh is asked, nothing is made; while it is asked, its answer
/// is waited for.
pub fn create(api: &Api, env: &Env, image: &str, thread: &str, opts: &CreateOpts) -> Result<Value, Fail> {
    let ticket = api.ticket();
    // What makes a sandbox, or deletes one, is asked to its end.
    let sure = &api.detached();
    let deadline = env.deadline(env.create_wait, "create");
    let suffix: String = idempotency_key("").chars().take(8).collect();
    let image = image.trim();
    let template = chosen_template(image, env.template.as_deref(), opts)?;
    let body = create_body(image, template.as_deref(), thread, opts, &suffix);
    // The base it started from (the spec's optional `image`): as it was
    // asked where that is what it got (a size's name, or a template), so
    // pill never tells a job it got another. A version asked is held to the
    // one instabox.sh says it gave. Left out for a GPU sandbox instabox.sh
    // names none of.
    let said = |mut out: Value, machine: &Value| {
        let sized = image_size(image).filter(|s| opts.os == Os::Linux && opts.gpu.is_none() && *s != DEFAULT_SIZE).map(str::to_owned);
        let chosen = template.clone();
        let pinned = template.as_deref().is_some_and(|t| t.contains('@'));
        let started = match template_of(machine) {
            Some((id, Some(version))) if pinned => Some(format!("{id}@{version}")),
            Some((id, _)) => chosen.filter(|t| t.split('@').next() == Some(id)).or_else(|| Some(id.to_owned())),
            None if opts.os != Os::Linux => opts.os.template().map(str::to_owned),
            None if opts.gpu.is_some() => None,
            None => chosen.or_else(|| Some(DEFAULT_TEMPLATE.to_owned())),
        };
        if let Some(started) = sized.or(started) {
            out["image"] = json!(started);
        }
        out
    };
    // A template the account does not have (`400 bad_request`, naming those
    // it does), or that its plan does not offer (`403`), is `unsupported`,
    // naming it: another provider may have that base, and this one is not
    // failing, nor out of credit for any other. So is a size past the plan's
    // (`spec_not_allowed`), in instabox.sh's own words: it is the vCPUs or RAM
    // it refused, not the template, unless it names the template.
    let refused = |err: ApiError| {
        let (status, code) = (err.status(), err.code().to_owned());
        let mut fail = fail(err);
        // The workspace's running Windows vCPUs are all in use: another
        // provider may have room, as with a full plan.
        if opts.os == Os::Windows && code == "template_limit" {
            fail.code = codes::CAPACITY_EXHAUSTED.into();
        }
        let Some(template) = template.as_deref() else { return fail };
        let says_template = fail.message.to_ascii_lowercase().contains("template");
        let of_template = match code.as_str() {
            "template_not_allowed" | "template_limit" | "template_job_only" => true,
            "bad_request" => status == Some(400) && says_template,
            "spec_not_allowed" => says_template,
            _ => false,
        };
        if of_template || code == "spec_not_allowed" {
            fail.code = codes::UNSUPPORTED.into();
        }
        if of_template {
            fail.message = format!("no `{template}` sandbox for this account (`--image`): {}", fail.message);
        }
        fail
    };
    // Whether an answer was lost: a sandbox may be made for the key by then, so
    // it is asked under that key alone from there on, never for a second.
    let (mut key, mut unsure) = (idempotency_key("pill-"), false);
    let made = loop {
        // Nothing is made yet, as far as is known.
        api.go_on().map_err(|err| not_made(fail(err), unsure))?;
        match change_under(&key, &mut unsure, sure, Method::POST, "/v1/machines", Some(&body), &[], &deadline)? {
            Ok(made) => break made,
            // Too many starts in the last minute (the Free plan allows 3): waited
            // out as instabox.sh asks, while the create's time allows it. A
            // refused create made nothing, so the next ask has a key of its own.
            Err(err) if err.status() == Some(429) && err.code() == "rate_limited" => match retry_after(&err) {
                Some(wait) if deadline.left() > wait + CREATE_AFTER_WAIT => {
                    api.pause(wait + Duration::from_millis(250));
                    if !unsure {
                        key = idempotency_key("pill-");
                    }
                }
                _ => return Err(not_made(fail(err), unsure)),
            },
            Err(err) => return Err(not_made(refused(err), unsure)),
        }
    };
    let id = if is_operation(&made) { made.get("machineId") } else { machine_of(&made).get("id") }
        .and_then(Value::as_str)
        .ok_or_else(|| Fail::bad_answer("instabox.sh took the create and named no sandbox"))?
        .to_owned();
    sandbox_id(&id).map_err(|_| Fail::bad_answer("instabox.sh gave a sandbox id pill cannot pass on"))?;
    ticket.made(&id);
    let starting = |machine: &Value| Ok(said(json!({ "id": id, "state": "starting" }), machine));
    // A sandbox that failed is deleted with a budget of its own: never
    // left running up a bill because the create's time was spent. One that
    // could not be deleted is there still, and said so with its id: a failure
    // would leave it with nothing knowing of it. One whose request was let go
    // of has not failed: pill is told of it, and destroys it.
    let failed = |fail: Fail, machine: &Value| {
        if ticket.is_cancelled() {
            return starting(machine);
        }
        if let Err(undeleted) = destroy_within(sure, env, &id, REQUEST) {
            let brief = |fail: &Fail| api.brief(&redact_port_tokens(&fail.message), 120);
            api.warn(&format!("sandbox {id} failed and could not be deleted, and is said to be starting: {}; its delete: {}", brief(&fail), brief(&undeleted)));
            return starting(machine);
        }
        ticket.unmade();
        Err(fail)
    };
    let mut machine = if is_operation(&made) {
        match wait_op(api, env, made, &deadline, codes::CREATE_FAILED) {
            Ok(OpEnd::Succeeded(op)) if machine_of(&op).get("id").is_some() => machine_of(&op).clone(),
            Ok(OpEnd::Succeeded(_)) => Value::Null,
            Ok(OpEnd::Pending) => return starting(&Value::Null),
            Err(fail) => return failed(fail, &Value::Null),
        }
    } else {
        machine_of(&made).clone()
    };
    // Waited for, so an `exec` right after works.
    while !ready(&machine) {
        let state = state_of(&machine);
        if matches!(state, "error" | "deleting" | "deleted" | "stopped" | "stopping" | "suspended") {
            let why = last_error(&machine);
            return failed(Fail::new(1, codes::CREATE_FAILED, format!("instabox.sh's sandbox {id} did not start (it is {state}){why}")), &machine);
        }
        if deadline.left() < env.poll + Duration::from_millis(500) {
            return starting(&machine);
        }
        if !machine.is_null() {
            api.pause(env.poll);
        }
        // The id is known from here on: out of time is `starting` with it,
        // and a refusal deletes the sandbox before it is told.
        let Ok(within) = deadline.request() else {
            return starting(&machine);
        };
        match get(api, &id, within) {
            Ok(now) => machine = now,
            // A moment's trouble, a sandbox not listed yet, or asked too often: look again.
            Err(err) if passing(&err) || gone(&err) || err.status() == Some(429) => machine = json!({ "state": "creating" }),
            Err(err) => return failed(fail(err), &machine),
        }
    }
    // It runs: answered with the address asked for, or why there is none.
    let running = |machine: &Value| {
        let mut out = json!({ "id": id, "state": "running" });
        if let Some(port) = opts.endpoint_port {
            match endpoint_by(api, &id, port, false, &Deadline::within(env.overall.min(deadline.left()), "endpoint")) {
                Ok(at) => out["endpoint"] = at,
                Err(_) if ticket.is_cancelled() => return starting(machine),
                Err(fail) => out["endpoint_error"] = json!(ErrorAnswer::from(fail)),
            }
        }
        Ok(said(out, machine))
    };
    // `exec` runs in the work folder, and `sync` copies it back. Making it
    // now proves the sandbox takes commands; with too little time left it
    // is left to `exec`, which makes it before every command.
    if deadline.left() < MKDIR_LEAST {
        return if opts.os == Os::Android { starting(&machine) } else { running(&machine) };
    }
    let asking = Asking { retry_for: Duration::from_secs(10), poll: env.poll, most: deadline.left(), quiet: true };
    let made_dir = command(api, &id, &format!("mkdir -p {WORK_DIR}"), None, 15, asking);
    let broke = match made_dir {
        Ok(done) if done.get("exitCode").and_then(Value::as_i64) == Some(0) => None,
        Ok(done) => Some(format!("it exited {}", done.get("exitCode").map(Value::to_string).unwrap_or_else(|| "without a code".into()))),
        // Cut short by the create's time alone: as with too little of it left
        // to begin.
        Err(_) if deadline.left() < Duration::from_millis(500) => return if opts.os == Os::Android { starting(&machine) } else { running(&machine) },
        Err(fail) => Some(fail.message),
    };
    if let Some(why) = broke {
        return failed(Fail::new(1, codes::CREATE_FAILED, format!("instabox.sh's sandbox {id} could not make its work folder: {why}")), &machine);
    }
    // A phone takes `adb` once it has booted, about 20 seconds after its
    // sandbox: until then it is still starting.
    if opts.os == Os::Android {
        match adb::booted_within(api, env, &id, &deadline) {
            Ok(true) => {}
            Ok(false) => return starting(&machine),
            Err(fail) => return failed(fail, &machine),
        }
    }
    running(&machine)
}

/// `status`: a sandbox being deleted, or deleted, is `not_found`, never
/// `stopped` (which `resume` would try to wake).
pub fn status(api: &Api, id: &str) -> Result<Value, Fail> {
    let machine = get(api, id, REQUEST).map_err(fail)?;
    let state = state_of(&machine);
    if GOING.contains(&state) {
        return Err(Fail::new(1, codes::NOT_FOUND, format!("instabox.sh's sandbox {id} is {state}")));
    }
    Ok(json!({ "id": id, "state": spec_state(&machine) }))
}

/// `stop` and `kill` alike stop the sandbox (`POST /stop`, its files kept,
/// so `stop`'s "work synced back" holds: pill syncs before it asks). A
/// paused sandbox is stopped with its saved memory dropped. `kill` takes a
/// sandbox already gone as stopped; `stop` reports it not found. Always
/// `now`: a macOS sandbox inside its lease's minimum stops at once, never
/// at the lease's end (it does nothing to a Linux one).
pub fn stop(api: &Api, env: &Env, id: &str, kill: bool) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, if kill { "kill" } else { "stop" });
    let path = format!("/v1/machines/{}/stop", segment(id));
    let stopped = || Ok(json!({ "id": id, "state": "stopped" }));
    let mut body = json!({ "now": true });
    loop {
        match change(api, Method::POST, &path, Some(&body), &[], &deadline)? {
            Ok(op) => {
                if is_operation(&op) {
                    // Taken: waited for while there is time, stopped either way.
                    wait_op(api, env, op, &deadline, "stop_failed")?;
                }
                return stopped();
            }
            Err(err) if kill && gone(&err) => return stopped(),
            Err(err) if err.status() == Some(409) => {
                let machine = get(api, id, deadline.request()?).map_err(fail)?;
                match state_of(&machine) {
                    "stopped" | "stopping" | "deleting" | "deleted" => return stopped(),
                    // Paused: stopped without waking it, its memory dropped.
                    "suspended" if body.get("discardMemory").is_none() => body = json!({ "discardMemory": true, "now": true }),
                    _ if deadline.left() > env.poll + Duration::from_secs(1) => api.pause(env.poll),
                    _ => return Err(fail(err)),
                }
            }
            Err(err) => return Err(fail(err)),
        }
    }
}

/// `destroy`: deletes the sandbox and its storage (`DELETE ?now=true`,
/// confirmed by its id in `X-Confirm-Delete`). One already gone is
/// destroyed. `now`: a macOS sandbox inside its lease's minimum is deleted
/// at once (its Mac free for the next macOS create under the same lease),
/// never left until the lease's end; it does nothing to a Linux one.
pub fn destroy(api: &Api, env: &Env, id: &str) -> Result<Value, Fail> {
    destroy_by(api, env, id, &env.deadline(env.overall, "destroy"), true)
}

/// `destroy` with a budget of its own, from now: a failed `create`'s
/// cleanup, which must reach instabox.sh whatever time the create used. The
/// delete taken is enough; it is not waited for.
pub fn destroy_within(api: &Api, env: &Env, id: &str, within: Duration) -> Result<Value, Fail> {
    destroy_by(api, env, id, &Deadline::within(within, "destroy"), false)
}

fn destroy_by(api: &Api, env: &Env, id: &str, deadline: &Deadline, wait: bool) -> Result<Value, Fail> {
    let path = format!("/v1/machines/{}?now=true", segment(id));
    let destroyed = || Ok(json!({ "id": id, "state": "destroyed" }));
    loop {
        match change(api, Method::DELETE, &path, None, &[("X-Confirm-Delete", id)], deadline)? {
            Ok(op) => {
                if wait && is_operation(&op) {
                    wait_op(api, env, op, deadline, "destroy_failed")?;
                }
                break;
            }
            Err(err) if gone(&err) => return destroyed(),
            // Another change is under way: ask again once it may be done.
            Err(err) if err.code() == "operation_conflict" && deadline.left() > env.poll + Duration::from_secs(1) => api.pause(retry_after(&err).unwrap_or(env.poll).min(Duration::from_secs(5))),
            Err(err) => return Err(fail(err)),
        }
    }
    if wait {
        wait_gone(api, env, id, deadline);
    }
    destroyed()
}

/// Looks at a deleted sandbox until instabox.sh no longer has it (404),
/// within `deadline`: until then it still holds one of the plan's
/// sandboxes (the Free plan has one), and a create right after is refused
/// `quota_exceeded`. The delete was taken either way.
fn wait_gone(api: &Api, env: &Env, id: &str, deadline: &Deadline) {
    loop {
        let Ok(within) = deadline.request() else { return };
        match get(api, id, within) {
            Err(err) if gone(&err) => return,
            Ok(machine) if state_of(&machine) == "deleted" => return,
            Ok(_) => {}
            Err(err) if passing(&err) || err.status() == Some(429) => {}
            // A refusal of the look itself: the delete was taken, enough.
            Err(_) => return,
        }
        if deadline.left() < env.poll + Duration::from_millis(500) {
            return;
        }
        api.pause(env.poll);
    }
}

/// `resume`: wakes a paused (`POST /resume`) or stopped (`POST /start`)
/// sandbox and waits until it takes commands. Running is running, waking is
/// waited for, a stop or pause still going is waited out. Once a wake was
/// taken, a sandbox back to stopped or paused is `resume_failed`; one that
/// is gone `not_found`. Still waking when the time is up: `starting`.
pub fn resume(api: &Api, env: &Env, id: &str) -> Result<Value, Fail> {
    let deadline = env.deadline(env.resume_wait, "resume");
    let running = || Ok(json!({ "id": id, "state": "running" }));
    let mut waking = false;
    let mut asked = false;
    let out_of_time = |waking: bool| {
        if waking {
            Ok(json!({ "id": id, "state": "starting" }))
        } else {
            Err(Fail::timeout(format!("`resume` did not finish within {} ms", env.resume_wait.as_millis())))
        }
    };
    loop {
        let Ok(within) = deadline.request() else { return out_of_time(waking) };
        let machine = match get(api, id, within) {
            Ok(m) => m,
            Err(err) if passing(&err) => {
                if deadline.left() < env.poll + Duration::from_millis(200) {
                    return out_of_time(waking);
                }
                api.pause(env.poll);
                continue;
            }
            Err(err) => return Err(fail(err)),
        };
        let state = state_of(&machine);
        if ready(&machine) {
            return running();
        }
        match state {
            "running" | "creating" | "starting" | "resuming" => waking = true,
            "stopping" | "suspending" => {}
            "suspended" | "stopped" if asked => {
                return Err(Fail::new(1, codes::RESUME_FAILED, format!("instabox.sh's sandbox {id} did not start again (it is {state}){}", last_error(&machine))));
            }
            "suspended" | "stopped" => {
                let path = format!("/v1/machines/{}/{}", segment(id), if state == "suspended" { "resume" } else { "start" });
                match change(api, Method::POST, &path, Some(&json!({})), &[], &deadline)? {
                    Ok(op) => {
                        asked = true;
                        waking = true;
                        if is_operation(&op) {
                            match wait_op(api, env, op, &deadline, codes::RESUME_FAILED)? {
                                OpEnd::Succeeded(op) if ready(machine_of(&op)) => return running(),
                                OpEnd::Succeeded(_) => {}
                                OpEnd::Pending => return out_of_time(true),
                            }
                        }
                        continue;
                    }
                    Err(err) if gone(&err) => return Err(fail(err)),
                    // Another change holds it: look again.
                    Err(err) if err.status() == Some(409) => {}
                    Err(err) => return Err(fail(err)),
                }
            }
            "error" => return Err(Fail::new(1, codes::RESUME_FAILED, format!("instabox.sh's sandbox {id} is in error{}", last_error(&machine)))),
            "deleting" | "deleted" => return Err(Fail::new(1, codes::NOT_FOUND, format!("instabox.sh's sandbox {id} is deleted"))),
            _ => {}
        }
        if deadline.left() < env.poll + Duration::from_millis(200) {
            return out_of_time(waking);
        }
        api.pause(env.poll);
    }
}

/// How a command is asked: again for `retry_for` while its sandbox is not
/// running yet, and each request within `most`. `quiet`: pill's own
/// housekeeping, run as `argv: [sh, -c, line]` rather than through the
/// login shell (`bash -lc`) a member's command gets.
#[derive(Debug, Clone, Copy)]
struct Asking {
    retry_for: Duration,
    poll: Duration,
    most: Duration,
    quiet: bool,
}

impl Asking {
    fn quiet(self, most: Duration) -> Asking {
        Asking { quiet: true, most, ..self }
    }
}

/// A refusal that means the sandbox is not taking commands yet, before the
/// command ran: asked again. A 503 is asked again only when instabox.sh
/// says it may be (`retryable`), never once the command may have run.
fn not_yet(err: &ApiError) -> bool {
    let retryable = err.body().and_then(|b| b.get("error")).and_then(|e| e.get("retryable")).and_then(Value::as_bool) == Some(true);
    // Too many requests at once (`429 quota_exceeded`, retryable) is
    // refused before the command starts.
    matches!(err.code(), "machine_not_running" | "runtime_not_ready" | "operation_conflict") || (matches!(err.status(), Some(503 | 429)) && retryable)
}

/// Runs `line` in the sandbox (`bash -lc`) and waits up to `timeout_s`.
fn command(api: &Api, id: &str, line: &str, stdin: Option<&str>, timeout_s: u64, how: Asking) -> Result<Value, Fail> {
    let started = Instant::now();
    let path = format!("/v1/machines/{}/exec", segment(id));
    loop {
        // Every command pill runs stays out of the sandbox's history: a
        // job's looks come every few seconds.
        let mut body = if how.quiet { json!({ "argv": ["sh", "-c", line] }) } else { json!({ "cmd": line }) };
        body["timeoutSeconds"] = json!(timeout_s);
        body["noHistory"] = json!(true);
        if let Some(stdin) = stdin {
            body["stdin"] = json!(stdin);
        }
        match api.call(Method::POST, &path, Some(&body), &[], Duration::from_secs(timeout_s + 15).min(how.most)) {
            Ok(done) => return Ok(done),
            Err(err) if not_yet(&err) && started.elapsed() < how.retry_for => api.pause(how.poll),
            Err(err) => return Err(fail(err)),
        }
    }
}

/// The line `exec` sends: the command in the work folder, made first if it
/// is not there yet, its stdin from `stdin_file` when it was staged: opened,
/// then removed at once, before the command runs.
pub fn exec_line(cmd: &[String], stdin_file: Option<&str>) -> String {
    match stdin_file {
        None => format!("mkdir -p {WORK_DIR} && cd {WORK_DIR} && {}", shell_line(cmd)),
        Some(file) => format!("exec < {file} && rm -f {file} && mkdir -p {WORK_DIR} && cd {WORK_DIR} && {}", shell_line(cmd)),
    }
}

/// A file under `/tmp` no other call names.
fn scratch_file(what: &str) -> String {
    let tag: String = idempotency_key("").chars().take(16).collect();
    format!("/tmp/pill-{what}-{tag}")
}

/// The tag of one `exec`'s output files and marks: 16 hex digits.
fn exec_tag() -> String {
    idempotency_key("").chars().take(16).collect()
}

/// The files a command's stdout and stderr are written to in the sandbox.
pub fn out_files(tag: &str) -> (String, String) {
    (format!("/tmp/pill-out-{tag}"), format!("/tmp/pill-err-{tag}"))
}

/// What reads a command's output files back (`$o`, `$e` and its exit code
/// `$x` set): their sizes and exit code after a mark of `tag`, then the
/// first [`EXEC_PIECE`] bytes of stdout in base64 on stdout and of stderr
/// on stderr, each between marks (each under instabox.sh's 1 MiB cut of its
/// stream). Each piece is cut at the size just told (never more than the
/// piece), so a job still writing to the file between the two never makes
/// the piece longer than its size says. Files read whole are removed. An
/// empty piece runs no `head` at all: BSD/macOS `head -c 0` exits 1 with
/// `illegal byte count -- 0` on stderr, which would break the frame.
pub fn report_line(tag: &str) -> String {
    format!(
        "so=$(wc -c < \"$o\" | tr -d ' '); se=$(wc -c < \"$e\" | tr -d ' '); \
po=$so; [ \"$po\" -le {EXEC_PIECE} ] || po={EXEC_PIECE}; pe=$se; [ \"$pe\" -le {EXEC_PIECE} ] || pe={EXEC_PIECE}; \
printf '\\n{EXEC_MARK}{tag} %s %s %s\\n' \"$x\" \"$so\" \"$se\"; [ \"$po\" -gt 0 ] && head -c \"$po\" \"$o\" | base64; echo {EXEC_MARK}{tag}-end; \
printf '\\n{EXEC_MARK}{tag}-err\\n' >&2; [ \"$pe\" -gt 0 ] && head -c \"$pe\" \"$e\" | base64 >&2; echo {EXEC_MARK}{tag}-end >&2; \
if [ \"$so\" -le {EXEC_PIECE} ] && [ \"$se\" -le {EXEC_PIECE} ]; then rm -f \"$o\" \"$e\"; fi"
    )
}

/// The line `exec` runs: [`exec_line`] in a subshell whose stdout and
/// stderr are files of the caller's alone, then [`report_line`], exiting
/// with the command's code. instabox.sh passes output as JSON text (any byte
/// that is not UTF-8 lost), so it comes back in base64, byte for byte.
/// Files, not pipes: a job the command starts in the background (`setsid
/// ... &`, `nohup`) that keeps an inherited stdout never holds the exec
/// open, and never dies of a broken pipe once the exec has answered.
pub fn exec_wrapped(inner: &str, tag: &str) -> String {
    let (o, e) = out_files(tag);
    format!("o={o}; e={e}; (umask 077 && : > \"$o\" && : > \"$e\") || exit 1; ( {inner} ) >| \"$o\" 2>| \"$e\"; x=$?; {}; exit $x", report_line(tag))
}

/// What reads back the output files of a command that ran too long and was
/// stopped (exit 124), as [`exec_wrapped`] would have.
pub fn timed_out_report_line(tag: &str) -> String {
    let (o, e) = out_files(tag);
    format!("o={o}; e={e}; x={TIMED_OUT_EXIT}; [ -f \"$o\" ] && [ -f \"$e\" ] || exit 1; {}", report_line(tag))
}

/// A command's output as [`report_line`] printed it: its exit code, the
/// full sizes of its stdout and stderr, and their first bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Framed {
    pub exit: i32,
    pub out_size: u64,
    pub err_size: u64,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
}

/// The base64 in `text` from the end of `begin` to `end`, decoded.
fn between(text: &str, begin: &str, end: &str) -> Option<Vec<u8>> {
    let from = text.find(begin)? + begin.len();
    let to = from + text[from..].find(end)?;
    let b64: Vec<u8> = text[from..to].bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(b64).ok()
}

/// [`Framed`] from an exec's stdout and stderr, or `None` when they do not
/// hold `tag`'s marks whole (a login profile's chatter around them is
/// passed over).
pub fn unframe(tag: &str, stdout: &str, stderr: &str) -> Option<Framed> {
    let head = format!("{EXEC_MARK}{tag} ");
    let end = format!("{EXEC_MARK}{tag}-end");
    let at = stdout.find(&head)? + head.len();
    let line = stdout[at..].split('\n').next()?;
    let nums: Vec<&str> = line.split_whitespace().collect();
    let [x, so, se] = nums.as_slice() else { return None };
    let (exit, out_size, err_size): (i64, u64, u64) = (x.parse().ok()?, so.parse().ok()?, se.parse().ok()?);
    let out = between(&stdout[at..], &format!("{line}\n"), &end)?;
    let err = between(stderr, &format!("{EXEC_MARK}{tag}-err\n"), &end)?;
    let first = |size: u64| size.min(EXEC_PIECE as u64) as usize;
    (out.len() == first(out_size) && err.len() == first(err_size)).then(|| Framed { exit: exit_code(exit), out_size, err_size, out, err })
}

/// What an exec's stderr said before `tag`'s frame began: a login
/// profile's chatter, never the frame's base64 of the command's own stderr
/// (which may hold what the redactor cannot tell is a secret once encoded).
fn before_frame<'a>(tag: &str, stderr: &'a str) -> &'a str {
    let mark = format!("{EXEC_MARK}{tag}");
    stderr.find(&mark).map_or(stderr, |at| &stderr[..at])
}

/// `exec`: the command's own output and exit code, passed through byte for
/// byte. stdin that is UTF-8 text of at most 1 MiB goes with the command;
/// any other is staged to a file in base64 pieces first.
pub fn exec(api: &Api, env: &Env, id: &str, cmd: &[String], stdin: Option<Vec<u8>>) -> Result<Done, Fail> {
    let how = Asking { retry_for: env.exec_wait, poll: env.poll, most: Duration::from_secs(EXEC_S + 15), quiet: false };
    let tag = exec_tag();
    let run = |inner: &str, text: Option<&str>| command(api, id, &exec_wrapped(inner, &tag), text, EXEC_S, how);
    let done = match stdin.filter(|s| !s.is_empty()) {
        None => run(&exec_line(cmd, None), None)?,
        Some(bytes) => match String::from_utf8(bytes) {
            Ok(text) if text.len() <= STDIN_INLINE => run(&exec_line(cmd, None), Some(&text))?,
            Ok(text) => staged(api, id, cmd, text.as_bytes(), how, &run)?,
            Err(err) => staged(api, id, cmd, err.as_bytes(), how, &run)?,
        },
    };
    read_back(api, env, id, &tag, &done, how)
}

/// How a command line runs: the line, and the stdin file it reads, if any.
type RunLine<'a> = &'a dyn Fn(&str, Option<&str>) -> Result<Value, Fail>;

/// stdin too large or not text: written to a file in base64 pieces, then
/// the command run with it.
/// The file is its owner's alone (`umask 077`), and removed however the
/// staging or the command fails.
fn staged(api: &Api, id: &str, cmd: &[String], bytes: &[u8], how: Asking, run: RunLine) -> Result<Value, Fail> {
    let file = scratch_file("stdin");
    let b64 = base64::engine::general_purpose::STANDARD;
    let go = || {
        for piece in bytes.chunks(STAGE_PIECE) {
            let done = command(api, id, &stage_line(&file), Some(&b64.encode(piece)), 60, how.quiet(Duration::from_secs(75)))?;
            if done.get("exitCode").and_then(Value::as_i64) != Some(0) {
                let said: String = done.get("stderr").and_then(Value::as_str).unwrap_or("").chars().take(300).collect();
                return Err(Fail::new(1, codes::BAD_STDIN, format!("stdin could not be passed to the sandbox: {}", said.trim())));
            }
        }
        run(&exec_line(cmd, Some(&file)), None)
    };
    let ran = go();
    if ran.is_err() {
        tidy(api, id, &file, how);
    }
    ran
}

/// Removes a scratch file of a call's, whatever became of it, within the
/// call's time. One that was let go of, or has none left, has [`TIDY_LEAST`]
/// for it, so it is still answered soon.
fn tidy(api: &Api, id: &str, file: &str, how: Asking) {
    let most = Duration::from_secs(30);
    let how = match api.ticket().answer_left() {
        _ if api.ticket().is_cancelled() => Asking { retry_for: Duration::ZERO, ..how.quiet(TIDY_LEAST) },
        Some(left) => how.quiet(most.min(left).max(TIDY_LEAST)),
        None => how.quiet(most),
    };
    let _ = command(&api.detached(), id, &format!("rm -f {file}"), None, 15, how);
}

/// The flag the sandbox's `base64` decodes with, tried on a known value:
/// `-d` (GNU, busybox, macOS 13 and later), else `-D` (a Mac's older
/// `base64`, whose `-d` is not decode).
pub const B64_DECODE: &str = "b=-d; [ \"$(printf eA== | base64 -d 2>/dev/null)\" = x ] || b=-D; base64 $b";

/// The line that appends one staged piece of stdin (its base64 on the
/// line's stdin) to `file`, the file its owner's alone.
pub fn stage_line(file: &str) -> String {
    format!("umask 077 && {B64_DECODE} >> {file}")
}

/// An exec's answer as the spec passes it on: its output read back from
/// its files, byte for byte, the first 1 MiB of each stream (as instabox.sh
/// itself would), and the files removed. A command stopped for running too
/// long has what it wrote read back too, while the call has time for it.
fn read_back(api: &Api, env: &Env, id: &str, tag: &str, done: &Value, how: Asking) -> Result<Done, Fail> {
    let left = || env.exec_within.saturating_sub(env.started.elapsed());
    let text = |key: &str| done.get(key).and_then(Value::as_str).unwrap_or("");
    let timed_out = done.get("timedOut").and_then(Value::as_bool) == Some(true);
    let (o, e) = out_files(tag);
    let mut framed = if timed_out { None } else { unframe(tag, text("stdout"), text("stderr")) };
    if timed_out && left() >= READ_BACK_LEAST {
        let said = command(api, id, &timed_out_report_line(tag), None, 15, how.quiet(left().saturating_sub(Duration::from_secs(1))));
        framed = said.ok().and_then(|d| unframe(tag, d.get("stdout").and_then(Value::as_str).unwrap_or(""), d.get("stderr").and_then(Value::as_str).unwrap_or("")));
    }
    let Some(mut f) = framed else {
        // Not framed (the command's shell could not make its files, or the
        // answer came cut): the files removed if there is time, and never
        // the frame's text passed off as the command's output. A command
        // stopped for its time with nothing to read back ran past it, empty.
        if left() >= READ_BACK_LEAST {
            let _ = command(api, id, &format!("rm -f {o} {e}"), None, 15, how.quiet(left().saturating_sub(Duration::from_secs(1))));
        }
        if !timed_out {
            let said: String = before_frame(tag, text("stderr")).chars().take(300).collect();
            return Err(Fail::bad_answer(format!("instabox.sh answered the command's output without its frame (cut, or its files could not be made): {}", said.trim())));
        }
        let mut stderr = Vec::new();
        if done.get("truncated").and_then(Value::as_bool) == Some(true) {
            stderr.extend_from_slice(CUT_NOTE.as_bytes());
        }
        stderr.extend_from_slice(timed_out_note().as_bytes());
        return Ok(Done::Passed { stdout: Vec::new(), stderr, exit: TIMED_OUT_EXIT });
    };
    // The rest of a stream past the first piece, in pieces of its own.
    let mut whole = true;
    let rest = |file: &str, have: &mut Vec<u8>, size: u64| {
        let want = size.min(OUTPUT_MOST as u64) as usize;
        while have.len() < want {
            if left() < READ_BACK_LEAST {
                return false;
            }
            let len = (want - have.len()).min(SYNC_PIECE);
            let piece = command(api, id, &piece_line(file, have.len(), len), None, 30, how.quiet(left().saturating_sub(Duration::from_secs(1))))
                .ok()
                .filter(|d| d.get("exitCode").and_then(Value::as_i64) == Some(0))
                .and_then(|d| d.get("stdout").and_then(Value::as_str).and_then(read_piece))
                .and_then(|t| base64::engine::general_purpose::STANDARD.decode(t).ok())
                .filter(|p| !p.is_empty() && p.len() <= len);
            match piece {
                Some(p) => have.extend_from_slice(&p),
                None => return false,
            }
        }
        true
    };
    whole &= rest(&o, &mut f.out, f.out_size);
    whole &= rest(&e, &mut f.err, f.err_size);
    if (f.out_size > EXEC_PIECE as u64 || f.err_size > EXEC_PIECE as u64) && left() >= READ_BACK_LEAST {
        let _ = command(api, id, &format!("rm -f {o} {e}"), None, 15, how.quiet(left().saturating_sub(Duration::from_secs(1))));
    }
    let mut stderr = f.err;
    if f.out_size > OUTPUT_MOST as u64 || f.err_size > OUTPUT_MOST as u64 {
        stderr.extend_from_slice(CUT_NOTE.as_bytes());
    }
    if !whole {
        stderr.extend_from_slice(b"\npill-sandbox-instabox: the command's output could not all be read back in time\n");
    }
    let exit = if timed_out {
        stderr.extend_from_slice(timed_out_note().as_bytes());
        TIMED_OUT_EXIT
    } else {
        f.exit
    };
    Ok(Done::Passed { stdout: f.out, stderr, exit })
}

const CUT_NOTE: &str = "\npill-sandbox-instabox: the command's output was cut at instabox.sh's 1 MiB limit\n";

fn timed_out_note() -> String {
    format!("\npill-sandbox-instabox: the command ran past {EXEC_S} s and was stopped\n")
}

/// What the pack line prints its size after, and the read line its piece
/// between: a login profile that prints something never passes for them.
const SIZE_MARK: &str = "pill-sync-size:";
const PIECE_BEGIN: &str = "pill-sync-begin";
const PIECE_END: &str = "pill-sync-end";

/// The line that packs the work folder into `file` (its owner's alone) and
/// prints its size in bytes after [`SIZE_MARK`], or `none` when there is
/// no work folder. Packing that fails exits non-zero with tar's reason,
/// never leaving a short archive.
pub fn sync_pack_line(file: &str) -> String {
    format!("d={WORK_DIR}; if [ ! -d \"$d\" ]; then echo {SIZE_MARK}none; exit 0; fi; umask 077; f={file}; err=$(COPYFILE_DISABLE=1 tar -C \"$d\" -czf \"$f\" . 2>&1) || {{ rm -f \"$f\"; printf '%s\\n' \"$err\" >&2; exit 1; }}; printf '{SIZE_MARK}%s\\n' \"$(wc -c < \"$f\" | tr -d ' ')\"")
}

/// The line that prints `SYNC_PIECE` bytes of `file` from `offset` in
/// base64, between [`PIECE_BEGIN`] and [`PIECE_END`].
pub fn sync_read_line(file: &str, offset: usize) -> String {
    piece_line(file, offset, SYNC_PIECE)
}

/// The line that prints `len` bytes of `file` from `offset` in base64,
/// between [`PIECE_BEGIN`] and [`PIECE_END`].
pub fn piece_line(file: &str, offset: usize, len: usize) -> String {
    format!("echo {PIECE_BEGIN}; tail -c +{} {file} | head -c {len} | base64 && echo {PIECE_END}", offset + 1)
}

/// The size the pack line said: `Some(None)` for no work folder.
pub fn packed_size(out: &str) -> Option<Option<u64>> {
    let said = out.lines().rev().find_map(|l| l.trim().strip_prefix(SIZE_MARK))?;
    if said == "none" {
        return Some(None);
    }
    said.parse().ok().map(Some)
}

/// The base64 the read line printed between its marks, whitespace dropped.
pub fn read_piece(out: &str) -> Option<String> {
    let begin = out.find(&format!("{PIECE_BEGIN}\n"))? + PIECE_BEGIN.len() + 1;
    let end = begin + out[begin..].find(PIECE_END)?;
    Some(out[begin..end].chars().filter(|c| !c.is_ascii_whitespace()).collect())
}

/// `sync`: the work folder packed in the sandbox, read back in pieces
/// (instabox.sh cuts an exec's output at 1 MiB), checked by its size, and
/// unpacked under `to` and nowhere else. The packed file is removed
/// however it ends.
pub fn sync(api: &Api, env: &Env, id: &str, to: &Path) -> Result<Value, Fail> {
    let how = Asking { retry_for: Duration::from_secs(10), poll: env.poll, most: Duration::from_secs(COMMAND_S + 15), quiet: true };
    let file = scratch_file("sync");
    let fetched = fetch(api, id, &file, how);
    tidy(api, id, &file, how);
    let Some(gz) = fetched? else {
        return Ok(json!({ "bytes": 0, "files": 0, "skipped": 0 }));
    };
    let sync_failed = |why: String| Fail::new(1, codes::SYNC_FAILED, why);
    std::fs::create_dir_all(to).map_err(|err| sync_failed(format!("could not make {}: {err}", to.display())))?;
    let root = to.canonicalize().map_err(|err| sync_failed(format!("{}: {err}", to.display())))?;
    let unpacked = pill_sandbox_sdk::untar::unpack_gz(&gz, &root).map_err(|err| sync_failed(err.to_string()))?;
    Ok(json!({ "bytes": unpacked.bytes, "files": unpacked.files, "skipped": unpacked.skipped }))
}

/// The packed work, whole, or `None` when there is no work folder.
fn fetch(api: &Api, id: &str, file: &str, how: Asking) -> Result<Option<Vec<u8>>, Fail> {
    let started = Instant::now();
    let sync_failed = |why: String| Fail::new(1, codes::SYNC_FAILED, why);
    let done = command(api, id, &sync_pack_line(file), None, COMMAND_S, how)?;
    if done.get("timedOut").and_then(Value::as_bool) == Some(true) {
        return Err(sync_failed("packing the sandbox's work took too long".into()));
    }
    if let Some(code) = done.get("exitCode").and_then(Value::as_i64).filter(|c| *c != 0) {
        let said: String = done.get("stderr").and_then(Value::as_str).unwrap_or("").chars().take(400).collect();
        return Err(sync_failed(format!("packing the sandbox's work exited {code}: {}", said.trim())));
    }
    let Some(size) = packed_size(done.get("stdout").and_then(Value::as_str).unwrap_or("")).ok_or_else(|| sync_failed("the sandbox did not say how large its packed work is".into()))? else {
        return Ok(None);
    };
    if size > SYNC_MOST {
        return Err(sync_failed(format!("the sandbox's packed work is {} MiB, past the {} MiB `sync` brings back", size / (1024 * 1024), SYNC_MOST / (1024 * 1024))));
    }
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut gz: Vec<u8> = Vec::with_capacity(size as usize);
    while (gz.len() as u64) < size {
        if started.elapsed() > SYNC_WITHIN {
            return Err(sync_failed(format!("bringing the sandbox's work back took more than {} s", SYNC_WITHIN.as_secs())));
        }
        let done = command(api, id, &sync_read_line(file, gz.len()), None, 60, how.quiet(Duration::from_secs(75)))?;
        let text = done.get("stdout").and_then(Value::as_str).and_then(read_piece);
        let (Some(0), Some(false) | None, Some(text)) = (done.get("exitCode").and_then(Value::as_i64), done.get("truncated").and_then(Value::as_bool), text) else {
            return Err(sync_failed("a piece of the sandbox's work could not be read back".into()));
        };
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

/// A private port's token: the answer's `token`, or the `_token=` of its
/// `tokenUrl`. Only the publish that made or rotated it gives one.
pub fn port_token(published: &Value) -> Option<String> {
    let from_url = |url: &str| {
        let lower = url.to_ascii_lowercase();
        let at = lower.find("_token=")? + "_token=".len();
        Some(url[at..].split(['&', '#']).next().unwrap_or("").to_owned())
    };
    published
        .get("token")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .or_else(|| published.get("tokenUrl").and_then(Value::as_str).and_then(from_url))
        .filter(|t| t.len() >= 8 && t.bytes().all(|b| b.is_ascii_graphic()))
}

/// `url` without its query or fragment: a private port's key never rides in
/// the URL pill keeps.
pub fn clean_url(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or("")
}

/// `text` with every instabox.sh port token (`ibp_...`, `ibpv_...`) hidden,
/// besides the ones `held` names.
pub fn redact_port_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("ibp") {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let tail = from.strip_prefix("ibpv_").or_else(|| from.strip_prefix("ibp_"));
        match tail {
            Some(tail) => {
                let len = tail.bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')).count();
                if len > 0 {
                    out.push_str(&from[..from.len() - tail.len()]);
                    out.push_str("[redacted]");
                    rest = &tail[len..];
                } else {
                    out.push_str(&from[..from.len() - tail.len()]);
                    rest = tail;
                }
            }
            None => {
                out.push_str("ibp");
                rest = &from[3..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn scrubbed(mut fail: Fail, held: &[&str]) -> Fail {
    fail.scrub(held);
    fail.message = redact_port_tokens(&pill_sandbox_sdk::redact_url_tokens(&fail.message));
    fail
}

/// `endpoint`: a sandbox's port on an HTTPS URL (`POST /ports`), within
/// one call's time ([`Env::overall`]). Private
/// unless `public`: the answer is the clean URL and, v1.2, its token as
/// `Authorization: Bearer ibp_...` in `headers`, on stdout alone; every
/// failure is scrubbed of it. A port published before gives no token
/// again, so it is rotated (closing the old token's connections). An
/// answer that is not private for a port asked private is `not_private`,
/// and no URL is printed.
pub fn endpoint(api: &Api, env: &Env, id: &str, port: u16, public: bool) -> Result<Value, Fail> {
    // Both asks within the one call's time pill gives a read.
    endpoint_by(api, id, port, public, &env.deadline(env.overall, "endpoint"))
}

/// [`endpoint`] within `deadline`: `create` gives it what is left of its own.
fn endpoint_by(api: &Api, id: &str, port: u16, public: bool, deadline: &Deadline) -> Result<Value, Fail> {
    let path = format!("/v1/machines/{}/ports", segment(id));
    let mut body = json!({ "port": port, "access": if public { "public" } else { "private" } });
    let mut got = api.call(Method::POST, &path, Some(&body), &[], deadline.request()?).map_err(|err| scrubbed(fail(err), &[]))?;
    let access = |v: &Value| v.get("access").and_then(Value::as_str).unwrap_or("").to_owned();
    // A token instabox.sh just gave (a new publication, or a rotation) is
    // kept in the sandbox for the next call.
    let mut fresh = port_token(&got).is_some();
    if !public && access(&got) == "private" && !fresh {
        // Published before: its token, kept by the call that got it, while
        // the publication is still the one it was given for. Rotating it
        // instead would cut every connection that uses it (a WebSocket the
        // hub holds open) and refuse the token pill already has.
        match publication(&got).and_then(|p| kept_token(api, id, port, p, deadline)) {
            Some(kept) => got["token"] = json!(kept),
            None => {
                body["rotateToken"] = json!(true);
                got = api.call(Method::POST, &path, Some(&body), &[], deadline.request()?).map_err(|err| scrubbed(fail(err), &[]))?;
                fresh = true;
            }
        }
    }
    let token = port_token(&got);
    let held: Vec<&str> = token.iter().map(String::as_str).collect();
    let raw = got.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()).or_else(|| got.get("tokenUrl").and_then(Value::as_str)).unwrap_or("");
    let url = clean_url(raw);
    if !url.starts_with("https://") || url.len() <= "https://".len() || url.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return Err(scrubbed(Fail::bad_answer(format!("instabox.sh published port {port} of {id} and gave no https:// URL for it")), &held));
    }
    let private = access(&got) == "private" && token.is_some();
    if !private && !(public && access(&got) == "public") {
        return Err(scrubbed(Fail::new(1, codes::NOT_PRIVATE, format!("instabox.sh did not publish port {port} of {id} privately with a token; publish it private again before using it")), &held));
    }
    if private && fresh {
        if let (Some(publication), Some(token)) = (publication(&got), token.as_deref()) {
            keep_token(api, id, port, publication, token, deadline);
        }
    }
    // `Authorization: Bearer` is what instabox.sh's proxy takes on every
    // request, a WebSocket's upgrade too; a `?_token=` URL would be
    // answered 303 to set a cookie, which neither the hub nor a WebSocket
    // client follows.
    let headers: BTreeMap<String, String> = token.as_ref().filter(|_| private).map(|t| [("Authorization".to_owned(), format!("Bearer {t}"))].into()).unwrap_or_default();
    let answer = EndpointAnswer { url: url.to_owned(), port: Some(port), public: !private, headers, expires_at: None, lifetime: None };
    serde_json::to_value(answer).map_err(|err| scrubbed(Fail::new(1, codes::INTERNAL, err.to_string()), &held))
}

/// A publication's id: a new one after every unpublish, access change or
/// token rotation, so a token kept for it is the port's token still.
fn publication(published: &Value) -> Option<&str> {
    published.get("id").and_then(Value::as_str).filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
}

/// Where a private port's token is kept in its sandbox (its owner's alone):
/// the sandbox can publish and rotate its own ports, so it holds nothing
/// there it could not get anyway.
fn port_file(port: u16) -> String {
    format!("\"${{HOME:-/tmp}}/.pill/ports/{port}\"")
}

/// The mark a kept token's line starts with.
const PORT_MARK: &str = "pill-port";

/// The line that prints a port's kept token.
pub fn kept_line(port: u16) -> String {
    format!("cat {} 2>/dev/null; true", port_file(port))
}

/// The line that keeps a port's token, from stdin, replacing the last.
pub fn keep_line(port: u16) -> String {
    let file = port_file(port);
    format!("umask 077 && mkdir -p \"${{HOME:-/tmp}}/.pill/ports\" && cat >| {file}.tmp && mv -f {file}.tmp {file}")
}

/// The token a kept line holds for `publication`, if it holds one.
pub fn kept_for(out: &str, publication: &str) -> Option<String> {
    out.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        match (words.next(), words.next(), words.next(), words.next()) {
            (Some(PORT_MARK), Some(p), Some(token), None) if p == publication => Some(token.to_owned()),
            _ => None,
        }
    })
    .filter(|t| t.len() >= 8 && t.bytes().all(|b| b.is_ascii_graphic()))
}

/// The token kept in the sandbox for `publication` of `port`. Any trouble
/// reading it is no token: the caller rotates it.
fn kept_token(api: &Api, id: &str, port: u16, publication: &str, deadline: &Deadline) -> Option<String> {
    let how = Asking { retry_for: Duration::ZERO, poll: Duration::from_secs(1), most: deadline.request().ok()?.saturating_sub(Duration::from_secs(1)), quiet: true };
    let done = command(api, id, &kept_line(port), None, 15, how).ok()?;
    kept_for(done.get("stdout").and_then(Value::as_str)?, publication)
}

/// Keeps `token` of `publication` in the sandbox, as well as it can: a
/// token not kept is rotated by the next call.
fn keep_token(api: &Api, id: &str, port: u16, publication: &str, token: &str, deadline: &Deadline) {
    let Ok(within) = deadline.request() else { return };
    let how = Asking { retry_for: Duration::ZERO, poll: Duration::from_secs(1), most: within.saturating_sub(Duration::from_secs(1)), quiet: true };
    let _ = command(api, id, &keep_line(port), Some(&format!("{PORT_MARK} {publication} {token}\n")), 15, how);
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
    let secrets: Vec<&str> = env.key.as_deref().into_iter().collect();
    let result = run(args, env, &mut read_stdin);
    pill_sandbox_sdk::finish(result, &secrets, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_named_once_and_described() {
        assert_eq!(SIZE_NAMES, ["small", "default", "large", "xlarge"]);
        let r = describe_resources();
        assert_eq!((r.default_vcpu, r.default_ram_gb, r.max_vcpu, r.max_ram_gb), (Some(4), Some(pill_sandbox_sdk::RamGb::gib(8)), Some(16), Some(32)));
        assert_eq!(r.size("small").map(|s| (s.vcpu, s.ram_gb)), Some((2, pill_sandbox_sdk::RamGb::gib(4))));
        assert_eq!(r.gpus, ["T4", "RTX4090", "L4", "RTX5090", "A100", "PRO6000", "H100"], "cheapest first");
        assert!(size("medium").is_err() && size("large").is_ok());
        assert_eq!((gpu("H100").unwrap(), gpu("rtx4090").unwrap()), ("h100", "rtx4090"));
        assert_eq!((gpu("T4").unwrap(), gpu("pro6000").unwrap(), gpu("PRO6000").unwrap()), ("t4", "pro6000", "pro6000"));
        assert_eq!(gpu("a10g").unwrap_err().code, "invalid_input");
    }

    #[test]
    fn a_create_body_says_what_instabox_takes_and_nothing_else() {
        let create_body = |image: &str, thread: &str, opts: &CreateOpts, suffix: &str| super::create_body(image, chosen_template(image, None, opts).unwrap().as_deref(), thread, opts, suffix);
        let body = create_body("default", "thr_01ABC", &CreateOpts { project: Some("prj_1"), ..Default::default() }, "0a1b2c3d");
        assert_eq!(body, json!({ "name": "pill-thr-01abc-0a1b2c3d", "metadata": { "pill": "1", "pill.thread": "thr_01ABC", "pill.project": "prj_1" } }));
        let large = create_body("large", "t", &CreateOpts::default(), "x");
        assert_eq!((large["vcpus"].clone(), large["memMiB"].clone()), (json!(8), json!(16384)));
        // `--size` wins over the image; `default` asks no size at all.
        assert!(create_body("large", "t", &CreateOpts { size: Some("default"), ..Default::default() }, "x").get("vcpus").is_none());
        let asked = create_body("default", "t", &CreateOpts { vcpu: Some(2), ttl_s: Some(30), isolated: true, ..Default::default() }, "x");
        assert_eq!((asked["vcpus"].clone(), asked["memMiB"].clone(), asked["archiveSeconds"].clone()), (json!(2), json!(4096), json!(600)));
        assert_eq!((asked["secrets"].clone(), asked["envSecrets"].clone(), asked["vault"].clone()), (json!([]), json!([]), json!(false)));
        let ram = CreateOpts { ram_gb: Some(16), ..Default::default() };
        assert_eq!(ram.sized("default"), (Some((8, 16)), Some("large")));
        assert_eq!(CreateOpts { vcpu: Some(3), ..Default::default() }.sized("x"), (Some((3, 6)), None));
        assert_eq!(CreateOpts::default().sized("ubuntu:24.04"), (None, Some("default")));
    }

    #[test]
    fn a_macos_body_takes_the_macos_template_and_its_lease_never_a_size() {
        let mac = CreateOpts { os: Os::Macos, project: Some("prj_1"), ..Default::default() };
        // An image that names a Linux size sizes nothing on a Mac.
        let template = chosen_template("large", Some("t3os"), &mac).unwrap();
        let body = create_body("large", template.as_deref(), "thr_01ABC", &mac, "0a1b2c3d");
        assert_eq!(
            body,
            json!({ "name": "pill-thr-01abc-0a1b2c3d", "templateId": "macos", "acceptMinimumLease": true, "metadata": { "pill": "1", "pill.thread": "thr_01ABC", "pill.project": "prj_1", "pill.os": "macos" } })
        );
        let r = describe_resources();
        assert_eq!(r.macos, Some(DescribeMacos { min_lease_hours: Some(24), vcpu: Some(12), ram_gb: Some(24), xcode_preinstalled: false }));
        assert!(describe()["create"].as_array().unwrap().contains(&json!("os")));
    }

    /// Windows and Android are each made from their own template, in a size
    /// each comes in: any other is refused before anything is asked.
    #[test]
    fn a_windows_or_android_body_takes_its_own_template_and_sizes() {
        let body = |opts: &CreateOpts| {
            opts.check_os()?;
            let template = chosen_template("default", Some("t3os"), opts)?;
            Ok::<_, Fail>(create_body("large", template.as_deref(), "t", opts, "x"))
        };
        let of = |os: Os| CreateOpts { os, ..Default::default() };
        for (os, word) in [(Os::Windows, "windows"), (Os::Android, "android")] {
            let plain = body(&of(os)).unwrap();
            assert_eq!(plain, json!({ "name": "pill-t-x", "templateId": word, "metadata": { "pill": "1", "pill.thread": "t", "pill.os": word } }), "its default size is never said, nor one the image names");
            let large = body(&CreateOpts { size: Some("large"), ..of(os) }).unwrap();
            assert_eq!((&large["vcpus"], &large["memMiB"]), (&json!(8), &json!(16384)));
            let numbers = body(&CreateOpts { vcpu: Some(16), ram_gb: Some(32), ..of(os) }).unwrap();
            assert_eq!((&numbers["vcpus"], &numbers["memMiB"]), (&json!(16), &json!(32768)));
            for bad in [CreateOpts { size: Some("small"), ..of(os) }, CreateOpts { vcpu: Some(2), ..of(os) }, CreateOpts { gpu: Some("l4"), ..of(os) }] {
                assert_eq!(body(&bad).unwrap_err().code, "invalid_input", "{bad:?}");
            }
            assert_eq!(chosen_template(word, None, &of(os)).unwrap(), None);
            assert!(chosen_template("t3os", None, &of(os)).unwrap_err().message.contains(word));
        }
        // Between Windows's sizes is none of them; Android runs in it.
        let odd = |os| CreateOpts { vcpu: Some(6), ram_gb: Some(12), ..of(os) };
        assert!(body(&odd(Os::Windows)).unwrap_err().message.contains("default (4c/8G), large (8c/16G), xlarge (16c/32G)"));
        assert!(body(&odd(Os::Android)).is_ok());
        assert_eq!((Os::asked("windows").unwrap(), Os::asked("Windows").unwrap_err().code), (Os::Windows, "invalid_input".to_owned()));
        let r = describe_resources();
        let windows = r.windows.unwrap();
        assert_eq!(windows.sizes.iter().map(|s| (s.name.as_str(), s.vcpu, s.ram_gb.whole_gib().unwrap())).collect::<Vec<_>>(), [("default", 4, 8), ("large", 8, 16), ("xlarge", 16, 32)]);
        assert!(windows.license_surcharge);
        assert_eq!(r.android.unwrap().template.as_deref(), Some("android"));
    }

    #[test]
    fn a_linux_sandbox_starts_from_the_template_asked_else_the_accounts() {
        let linux = CreateOpts::default();
        let of = |image: &str, env: Option<&str>| chosen_template(image, env, &linux).unwrap();
        for (image, is) in [("t3os", "t3os"), (" T3OS ", "t3os"), ("t3os@v1", "t3os@v1"), ("Agent-Browser@2026-10-15.4", "agent-browser@2026-10-15.4"), ("my_own-1", "my_own-1")] {
            assert_eq!(of(image, None).as_deref(), Some(is), "{image}");
            assert_eq!(of(image, Some("minimal")).as_deref(), Some(is), "the one asked wins: {image}");
        }
        // None asked, or a size: the environment's, else instabox.sh's own.
        for none in ["", " ", "default", "Default", "small", "large", "xlarge"] {
            assert_eq!(of(none, None), None, "{none:?}");
            assert_eq!(of(none, Some(" t3os ")).as_deref(), Some("t3os"), "{none:?}");
            assert_eq!(of(none, Some("default")), None, "{none:?}");
        }
        let body = create_body("large", Some("t3os"), "t", &linux, "x");
        assert_eq!((body["templateId"].clone(), body["metadata"]["pill.template"].clone(), body["vcpus"].clone()), (json!("t3os"), json!("t3os"), json!(8)), "a size and a template");
        assert_eq!(create_body("LARGE", None, "t", &linux, "x")["vcpus"], 8, "a size in any case");
        // Never dropped in silence: what is no template is refused, the environment's too.
        let long = "x".repeat(65);
        for bad in ["macos", "MacOS@15", "windows", "windows@11", "gpu", "gpu@v1", "GPU-l4", "ubuntu:24.04", "pytorch/pytorch", "-rf", "a b", "t3os@", "t3os@a/b", "@v1", &long] {
            assert_eq!(chosen_template(bad, None, &linux).unwrap_err().code, "invalid_input", "{bad}");
            assert_eq!(chosen_template("default", Some(bad), &linux).unwrap_err().code, "invalid_input", "{bad}");
        }
    }

    #[test]
    fn a_gpu_sandbox_and_a_mac_take_no_linux_template() {
        let gpu = CreateOpts { gpu: Some("l4"), ..Default::default() };
        let mac = CreateOpts { os: Os::Macos, ..Default::default() };
        for opts in [&gpu, &mac] {
            assert_eq!(chosen_template("t3os", None, opts).unwrap_err().code, "invalid_input");
            assert_eq!(chosen_template("default", Some("t3os"), opts).unwrap(), None, "the environment's is not theirs");
        }
        assert_eq!(chosen_template("MacOS", None, &mac).unwrap(), None);
        assert!(chosen_template("macos", None, &gpu).is_err());
        assert!(create_body("default", None, "t", &gpu, "x").get("templateId").is_none());
    }

    /// A GPU type is its sandbox's size: one asked beside it is refused, and
    /// none is ever sent, whatever the options hold.
    #[test]
    fn a_gpu_sandbox_is_never_sized() {
        let gpu = || CreateOpts { gpu: Some("l4"), ..Default::default() };
        for image in ["default", " Default ", ""] {
            assert!(gpu().check_gpu(image).is_ok(), "{image:?} names no size");
        }
        let sized = [CreateOpts { size: Some("large"), ..gpu() }, CreateOpts { size: Some("default"), ..gpu() }, CreateOpts { vcpu: Some(2), ..gpu() }, CreateOpts { ram_gb: Some(4), ..gpu() }];
        for (opts, image) in sized.iter().map(|opts| (opts, "default")).chain([(&gpu(), "large"), (&gpu(), " XLarge ")]) {
            let refused = opts.check_gpu(image).unwrap_err();
            assert_eq!(refused.code, "invalid_input", "{opts:?} {image}");
            assert!(refused.message.contains("GPU type's own size"), "{}", refused.message);
            let body = create_body(image.trim(), None, "t", opts, "x");
            assert_eq!(body, json!({ "name": "pill-t-x", "metadata": { "pill": "1", "pill.thread": "t" }, "gpu": "l4" }), "{opts:?} {image}");
        }
        assert!(CreateOpts { vcpu: Some(2), ..Default::default() }.check_gpu("large").is_ok(), "no GPU: sized as ever");
    }

    #[test]
    fn a_listed_sandbox_says_its_template() {
        let of = |machine: Value| list_item(&machine, 0).unwrap().get("image").cloned();
        let meta = json!({ "pill.template": "t3os@v1" });
        assert_eq!(of(json!({ "id": "m", "template": { "id": "t3os", "version": "v2" }, "metadata": meta })), Some(json!("t3os")));
        assert_eq!(of(json!({ "id": "m", "metadata": meta })), Some(json!("t3os@v1")));
        assert_eq!(of(json!({ "id": "m", "metadata": { "pill.os": "macos" } })), Some(json!("macos")));
        assert_eq!(of(json!({ "id": "m", "template": {} })), None);
    }

    /// Every line run in a sandbox is POSIX, so a Mac's BSD tools run it as
    /// GNU's do: staged stdin decodes whichever flag its `base64` takes,
    /// sizes are read with `wc -c` (BSD pads it), pieces with `tail -c +N |
    /// head -c`, and a pack carries no `._` files of a Mac's attributes.
    #[test]
    fn the_lines_run_with_a_macs_tools() {
        let dir = std::env::temp_dir().join(format!("pill-instabox-bsd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A Mac's `base64` before macOS 13: `-D` decodes, `-d` does not.
        let old_mac = "base64() { case \"$1\" in -D) command base64 -d;; -d) command base64;; *) command base64 \"$@\";; esac; }; ";
        let bytes = [0u8, 0xff, b'\n', b'x', 0x80];
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        for prelude in ["", old_mac] {
            let file = dir.join(format!("stdin{}", prelude.len()));
            let _ = std::fs::remove_file(&file);
            for _ in 0..2 {
                let line = format!("{prelude}{}", stage_line(&file.to_string_lossy()));
                let mut child = std::process::Command::new("sh").arg("-c").arg(line).stdin(std::process::Stdio::piped()).spawn().unwrap();
                std::io::Write::write_all(child.stdin.as_mut().unwrap(), b64.as_bytes()).unwrap();
                drop(child.stdin.take());
                assert!(child.wait().unwrap().success(), "{prelude:?}");
            }
            assert_eq!(std::fs::read(&file).unwrap(), [bytes, bytes].concat(), "{prelude:?}: appended, byte for byte");
        }
        // A piece read back, from an offset, as `sync` reads it.
        let file = dir.join("packed");
        std::fs::write(&file, b"0123456789").unwrap();
        let out = std::process::Command::new("sh").arg("-c").arg(piece_line(&file.to_string_lossy(), 3, 4)).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(read_piece(&text).unwrap()).unwrap(), b"3456");
        assert!(sync_pack_line("/tmp/f").contains("COPYFILE_DISABLE=1 tar -C"), "no `._` files from a Mac's tar");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Mac's `head -c 0` exits 1 with `illegal byte count -- 0` on
    /// stderr: an empty stdout or stderr never runs it, so its frame stays
    /// whole and its stderr holds nothing but the frame.
    #[test]
    fn an_empty_stdout_or_stderr_never_runs_head_c_0() {
        let dir = std::env::temp_dir().join(format!("pill-instabox-head0-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // BSD `head`: `-c 0` refused, as macOS refuses it.
        let bsd_head = "head() { if [ \"$1\" = -c ] && [ \"$2\" = 0 ]; then echo 'head: illegal byte count -- 0' >&2; return 1; fi; command head \"$@\"; }; ";
        let shim = std::process::Command::new("sh").arg("-c").arg(format!("{bsd_head}head -c 0 /dev/null")).output().unwrap();
        assert!(!shim.status.success() && String::from_utf8_lossy(&shim.stderr).contains("illegal byte count"), "the shim is a Mac's head");
        for (n, (out, err)) in [(&b""[..], &b""[..]), (b"", b"warn\n"), (b"hi_mac\n", b""), (b"hi\n", b"warn\n")].into_iter().enumerate() {
            let (o, e) = (dir.join(format!("out{n}")), dir.join(format!("err{n}")));
            std::fs::write(&o, out).unwrap();
            std::fs::write(&e, err).unwrap();
            let line = format!("{bsd_head}o={}; e={}; x=7; {}", o.display(), e.display(), report_line("t"));
            let ran = std::process::Command::new("sh").arg("-c").arg(line).output().unwrap();
            let (stdout, stderr) = (String::from_utf8(ran.stdout).unwrap(), String::from_utf8(ran.stderr).unwrap());
            assert!(ran.status.success(), "{n}: {stderr}");
            assert!(!stderr.contains("illegal byte count"), "{n}: {stderr}");
            assert!(stderr.starts_with("\npill-exec-t-err\n"), "{n}: nothing but the frame on stderr: {stderr:?}");
            let framed = unframe("t", &stdout, &stderr);
            assert_eq!(framed, Some(Framed { exit: 7, out_size: out.len() as u64, err_size: err.len() as u64, out: out.to_vec(), err: err.to_vec() }), "{n}: {stdout:?} {stderr:?}");
            assert!(!o.exists() && !e.exists(), "{n}: files read whole are removed");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_are_instabox_s() {
        assert_eq!(machine_name("thr_01M9--X", "ab12cd34"), "pill-thr-01m9-x-ab12cd34");
        assert_eq!(machine_name("___", "ab12cd34"), "pill-ab12cd34");
        let long = machine_name(&"a".repeat(200), "ab12cd34");
        assert!(long.len() <= 63, "{long}");
        assert!(label("--thread", &"x".repeat(513)).is_err() && label("--thread", "a\nb").is_err() && label("--thread", "thr_1").is_ok());
    }

    #[test]
    fn states_are_the_spec_s() {
        let m = |state: &str, ready: bool| json!({ "state": state, "runtime": { "ready": ready } });
        assert_eq!(spec_state(&m("running", true)), "running");
        assert_eq!(spec_state(&m("running", false)), "starting");
        assert_eq!(spec_state(&json!({ "state": "running", "runtime": { "ready": true, "hostUnreachable": true } })), "starting");
        for s in ["creating", "starting", "resuming"] {
            assert_eq!(spec_state(&m(s, false)), "starting", "{s}");
        }
        for s in ["stopping", "stopped", "suspending", "suspended", "deleting", "deleted", "error", ""] {
            assert_eq!(spec_state(&m(s, false)), "stopped", "{s}");
        }
    }

    #[test]
    fn list_items_carry_the_declared_fields() {
        let item = list_item(&json!({ "id": "m_1", "name": "pill-x\u{202E}", "createdAt": "1970-01-01T00:00:10Z", "metadata": { "pill.thread": "thr_1", "pill.project": "" }, "spec": { "vcpus": 4, "memMiB": 6144 } }), 70).unwrap();
        assert_eq!(item, json!({ "id": "m_1", "name": "pill-x", "up_s": 60, "thread": "thr_1", "vcpu": 4, "mem_gb": 6 }));
        assert!(list_item(&json!({ "name": "x" }), 0).is_none());
    }

    #[test]
    fn a_port_s_token_is_found_and_never_kept_in_its_url() {
        assert_eq!(port_token(&json!({ "token": "ibp_abcdefgh" })).as_deref(), Some("ibp_abcdefgh"));
        assert_eq!(port_token(&json!({ "tokenUrl": "https://8080-x.instabox.dev/?_token=ibp_12345678&y=1" })).as_deref(), Some("ibp_12345678"));
        assert_eq!(port_token(&json!({ "token": "" })), None);
        assert_eq!(port_token(&json!({ "token": "ibp_ab cd" })), None);
        assert_eq!(clean_url("https://8080-x.instabox.dev/?_token=ibp_1#f"), "https://8080-x.instabox.dev/");
        assert_eq!(redact_port_tokens("bad ibp_s3cr3t-x, ibpv_agent9 and ibpx ibp_"), "bad ibp_[redacted], ibpv_[redacted] and ibpx ibp_");
    }

    #[test]
    fn lines_quote_every_argument_and_keep_to_the_work_folder() {
        let cmd: Vec<String> = ["sh", "-c", "echo 'x'; exit 3"].iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(exec_line(&cmd, None), r#"mkdir -p "${HOME:-/tmp}/work" && cd "${HOME:-/tmp}/work" && sh -c 'echo '\''x'\''; exit 3'"#);
        // Staged stdin is opened, then removed, before the command runs.
        assert!(exec_line(&cmd, Some("/tmp/pill-stdin-1")).starts_with("exec < /tmp/pill-stdin-1 && rm -f /tmp/pill-stdin-1 && mkdir -p "));
        assert!(sync_pack_line("/tmp/f").contains("tar -C \"$d\" -czf \"$f\" ."));
        // A login profile's chatter never passes for the size or a piece.
        assert_eq!(packed_size("Welcome!\npill-sync-size:1234\n"), Some(Some(1234)));
        assert_eq!(packed_size("pill-sync-size:none\n"), Some(None));
        assert_eq!((packed_size("1234\n"), packed_size("pill-sync-size:12x")), (None, None));
        assert_eq!(read_piece("motd 4\npill-sync-begin\naGVs\nbG8=\npill-sync-end\n").as_deref(), Some("aGVsbG8="));
        assert_eq!(read_piece("aGVsbG8=\n"), None);
        assert_eq!(sync_read_line("/tmp/f", 0), format!("echo pill-sync-begin; tail -c +1 /tmp/f | head -c {SYNC_PIECE} | base64 && echo pill-sync-end"));
    }

    #[test]
    fn operations_and_their_failures() {
        assert!(is_operation(&json!({ "id": "op_1", "machineId": "m_1", "state": "queued" })));
        assert!(!is_operation(&json!({ "id": "m_1", "state": "running" })));
        let no_room = op_failed(&json!({ "id": "op_1", "type": "create", "machineId": "m_1", "error": { "code": "no_capacity", "message": "no host" } }), codes::CREATE_FAILED);
        assert_eq!((no_room.code.as_str(), no_room.message.as_str()), ("capacity_exhausted", "instabox.sh's create of m_1 failed (no_capacity): no host"));
        assert_eq!(op_failed(&json!({ "state": "failed" }), codes::RESUME_FAILED).code, "resume_failed");
    }

    fn refused(status: u16, code: &str, message: &str, extra: Value) -> ApiError {
        let mut error = json!({ "code": code, "message": message });
        if let (Some(e), Some(more)) = (error.as_object_mut(), extra.as_object()) {
            e.extend(more.clone());
        }
        ApiError::Status { provider: &INSTABOX, status, code: code.into(), message: message.into(), body: json!({ "error": error }) }
    }

    #[test]
    fn plan_limits_are_the_spec_s_codes() {
        // The Free plan's one sandbox in use: the next provider is tried.
        let full = fail(refused(429, "quota_exceeded", "sandbox limit reached (1 of 1) in org x on the free plan", json!({})));
        assert_eq!(full.code, codes::CAPACITY_EXHAUSTED);
        assert!(full.message.contains("sandbox limit reached (1 of 1)"), "{}", full.message);
        // Too many starts a minute is a wait, not a full plan.
        assert_eq!(fail(refused(429, "rate_limited", "3 starts in the last minute", json!({}))).code, codes::RATE_LIMITED);
        // A template (a GPU) the plan lacks: `payment_required`, its reason kept.
        let gpu = fail(refused(403, "template_not_allowed", "the free plan creates sandboxes from agent-browser only: template gpu is not on it", json!({})));
        assert_eq!(gpu.code, codes::PAYMENT_REQUIRED);
        assert!(gpu.message.contains("template gpu is not on it"), "{}", gpu.message);
        assert_eq!(fail(refused(403, "e_403", "no", json!({}))).code, codes::UNAUTHORIZED);
        assert_eq!(fail(refused(503, "no_capacity", "no host", json!({}))).code, codes::CAPACITY_EXHAUSTED);
    }

    #[test]
    fn a_wait_asked_is_read_from_the_body_or_the_message() {
        let said = |message: &str, extra: Value| retry_after(&refused(429, "rate_limited", message, extra));
        assert_eq!(said("x", json!({ "retryAfterSeconds": 7 })), Some(Duration::from_secs(7)));
        assert_eq!(said("sandbox start limit reached: 3 starts in the last minute (the free plan allows 3 a minute); try again in 6 seconds", json!({})), Some(Duration::from_secs(6)));
        assert_eq!(said("Try again in 2 minutes", json!({})), Some(Duration::from_secs(120)));
        assert_eq!(said("slow down", json!({})), None);
        assert_eq!(said("try again in 0 seconds", json!({})), None);
        assert_eq!(retry_after(&ApiError::Network { provider: &INSTABOX, why: "x".into() }), None);
    }

    #[test]
    fn a_command_s_output_goes_to_its_own_files_and_comes_back_whole() {
        let cmd: Vec<String> = ["sh", "-c", "setsid sleep 60 & echo hi"].iter().map(|s| (*s).to_owned()).collect();
        let inner = exec_line(&cmd, None);
        let line = exec_wrapped(&inner, "0123abcd0123abcd");
        // The command in a subshell whose stdout and stderr are files: a job
        // it leaves in the background never holds the exec open or dies of a
        // broken pipe once it answers. Its exit code is the exec's.
        assert!(line.starts_with("o=/tmp/pill-out-0123abcd0123abcd; e=/tmp/pill-err-0123abcd0123abcd; (umask 077 && : > \"$o\" && : > \"$e\") || exit 1; "), "{line}");
        // `>|`: a login shell with `set -C` (noclobber) still writes the files made for it.
        assert!(line.contains(&format!("( {inner} ) >| \"$o\" 2>| \"$e\"; x=$?; ")), "{line}");
        assert!(line.ends_with("; exit $x"), "{line}");
        // Each piece is cut at the size told, at most a piece: a writer racing the two never lengthens it.
        assert!(report_line("t").contains(&format!("po=$so; [ \"$po\" -le {EXEC_PIECE} ] || po={EXEC_PIECE}; ")), "{}", report_line("t"));
        assert!(report_line("t").contains("[ \"$po\" -gt 0 ] && head -c \"$po\" \"$o\" | base64; echo pill-exec-t-end; "), "{}", report_line("t"));
        assert!(report_line("t").contains("[ \"$pe\" -gt 0 ] && head -c \"$pe\" \"$e\" | base64 >&2; "), "{}", report_line("t"));
        assert!(timed_out_report_line("t").starts_with("o=/tmp/pill-out-t; e=/tmp/pill-err-t; x=124; "));
        // Every byte value, framed as the report prints it, a login
        // profile's chatter around it: back byte for byte, stdout apart from stderr.
        let b64 = base64::engine::general_purpose::STANDARD;
        let every: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
        let wrapped = |bytes: &[u8]| b64.encode(bytes).as_bytes().chunks(76).map(|c| String::from_utf8_lossy(c).into_owned() + "\n").collect::<String>();
        let stdout = format!("motd\npill-exec-t 3 4096 2\n{}pill-exec-t-end\n", wrapped(&every));
        let stderr = format!("profile says\n\npill-exec-t-err\n{}pill-exec-t-end\n", wrapped(&[0xff, 0]));
        assert_eq!(unframe("t", &stdout, &stderr), Some(Framed { exit: 3, out_size: 4096, err_size: 2, out: every.clone(), err: vec![0xff, 0] }));
        // Another tag, or a piece cut short: not taken.
        assert_eq!(unframe("u", &stdout, &stderr), None);
        assert_eq!(unframe("t", &stdout.replace("4096", "4097"), &stderr), None);
        assert_eq!(unframe("t", &stdout.replace("pill-exec-t-end", ""), &stderr), None);
        // A size past the first piece: only the piece is in the answer.
        let big = format!("pill-exec-t 0 {} 0\n{}pill-exec-t-end\n", EXEC_PIECE + 10, wrapped(&vec![7u8; EXEC_PIECE]));
        assert_eq!(unframe("t", &big, "pill-exec-t-err\npill-exec-t-end\n").map(|f| (f.out.len(), f.out_size)), Some((EXEC_PIECE, EXEC_PIECE as u64 + 10)));
        assert_eq!(piece_line("/tmp/pill-out-t", 10, 5), "echo pill-sync-begin; tail -c +11 /tmp/pill-out-t | head -c 5 | base64 && echo pill-sync-end");
    }

    #[test]
    fn a_broken_frame_s_stderr_is_cut_at_its_mark() {
        // A frame broken after its stderr mark: what came before is said,
        // never the base64 of the command's own stderr after it.
        let secret = base64::engine::general_purpose::STANDARD.encode("sk_live_abcdef");
        let stderr = format!("profile says\npill-exec-t-err\n{secret}\n");
        assert_eq!(before_frame("t", &stderr), "profile says\n");
        assert!(!before_frame("t", &stderr).contains(&secret));
        assert_eq!(before_frame("t", "pill-exec-t-err\nAAAA"), "");
        // No frame at all: all of it (cut to 300 characters by its caller).
        assert_eq!(before_frame("t", "sh: cannot create /tmp/x"), "sh: cannot create /tmp/x");
        // Another exec's tag is not this one's frame.
        assert_eq!(before_frame("t", "pill-exec-u-err\n"), "pill-exec-u-err\n");
    }

    #[test]
    fn a_kept_port_token_is_answered_for_its_own_publication_alone() {
        assert_eq!(kept_line(9487), r#"cat "${HOME:-/tmp}/.pill/ports/9487" 2>/dev/null; true"#);
        assert!(keep_line(9487).starts_with("umask 077 && "), "{}", keep_line(9487));
        // `>|`: a `.tmp` left by a write cut short never stops the next under `set -C` (noclobber).
        assert!(keep_line(9487).contains("cat >| "), "{}", keep_line(9487));
        let out = "Welcome\npill-port pp_2 ibp_abcdefgh123\n";
        assert_eq!(kept_for(out, "pp_2").as_deref(), Some("ibp_abcdefgh123"));
        assert_eq!(kept_for(out, "pp_1"), None);
        assert_eq!(kept_for("pill-port pp_2 short\n", "pp_2"), None);
        assert_eq!(kept_for("pill-port pp_2 ibp_abcdefgh123 more\n", "pp_2"), None);
        assert_eq!(publication(&json!({ "id": "pp_1" })), Some("pp_1"));
        assert_eq!(publication(&json!({ "id": "a b" })), None);
        assert_eq!(publication(&json!({})), None);
    }

    #[test]
    fn describe_is_v1_7_and_the_hub_reads_it() {
        let d: Describe = serde_json::from_value(describe()).unwrap();
        assert_eq!((d.api, d.name.as_str(), d.secrets.clone()), (1, "instabox.sh", vec![KEY_VAR.to_owned()]));
        assert!(!d.fields.warm_bases && d.fields.live_sandboxes && d.fields.stop_action);
        assert_eq!(d.capabilities, Some(Capabilities { endpoint: true, resume: true, screen: true, screen_stream: true, screen_vnc: true, daemon: true, ..Capabilities::default() }));
        assert!(d.create.iter().any(|c| c == "endpoint_port"));
        assert!(!d.create.iter().any(|c| c == "inbound" || c == "from"));
    }
}
