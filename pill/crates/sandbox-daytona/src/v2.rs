//! Daytona v2 (`https://api.daytona.com`): Linux and Apple Silicon macOS
//! sandboxes, over its v2 Platform API and its v2 Toolbox API
//! (`https://www.daytona.com/docs/api/`).
//!
//! - Regions: `GET /regions` names each leaf region's own API
//!   (`api_base_url`, e.g. `https://api.eu-central.daytona.com`); the
//!   credential's `target` keeps those that are it or under it. A sandbox
//!   is looked for at the API asked, then at each region's.
//! - Sandboxes are `POST /sandboxes` (Linux) and `POST /sandboxes/macos`,
//!   always persistent (stopped once idle, never deleted), labelled `pill`,
//!   `pill_thread`, `pill_project` and `pill_create`, with an idempotency
//!   key so an answer lost on the way is asked again, never made twice.
//!   `count` and `list` read `GET /sandboxes/search` (`GET /sandboxes`
//!   answers `410 GONE` on v2), each sandbox once across regions.
//! - A Mac goes under a reservation (a whole Apple Silicon Mac, leased 24
//!   hours at least): an active one of the organization with room is used
//!   first (no new charge); else a new one in the region whose cheapest
//!   available model is cheapest (`GET /mac-catalog`), never renewed
//!   (`auto_renew: false`).
//! - Commands are toolbox processes (`POST <toolbox>/{id}/processes`, `sh
//!   -c` with every argument quoted): stdout and stderr come back apart and
//!   byte for byte as base64 log frames, so no framing is needed. stdin goes
//!   up through the Files API, as on v0.

use crate::{
    exec_script, fetch_with, label_map, scratch, sync_unpack, toolbox_base, Asking, CreateOpts, Credential, Env, Ran, Toolbox, COMMAND_S, DAYTONA, DEFAULT_SIZE, GONE_WAIT, MKDIR_LEAST, RECOVER_MOST,
    SYNC_WITHIN, TIMED_OUT_EXIT, TTL_LEAST_S, TTL_MOST_S, WORK_DIR,
};
use base64::Engine;
use pill_sandbox_sdk::deadline::REQUEST;
use pill_sandbox_sdk::http::{check_base, query};
use pill_sandbox_sdk::protocol::EndpointAnswer;
use pill_sandbox_sdk::util::{clean_name, epoch_s, idempotency_key, now_s};
use pill_sandbox_sdk::{codes, exit_code, failed_create, sandbox_id, segment, shell_line, Api, ApiError, Deadline, Done, Fail, Method};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Ports v2 keeps for its daemon and toolbox (2280, 2281, 22220), and v0's.
pub const RESERVED_PORTS: &[u16] = &[2280, 2281, 22220, 22222, 33333];
/// The platform's macOS image: Xcode and the iOS Simulator.
pub const MACOS_IMAGE: &str = "base-macos";
/// The least a Mac sandbox takes: 4 cores, 4 GiB, 80 GiB of disk.
pub const MAC_CORES_LEAST: u32 = 4;
pub const MAC_MEMORY_LEAST_MIB: u64 = 4096;
pub const MAC_DISK_LEAST_MIB: u64 = 81_920;
/// What `--image` says when it names no macOS image of its own: the
/// hub's default base, a Linux size, or macOS itself.
const NOT_A_MAC_IMAGE: &[&str] = &["", "default", "macos", "base-macos", "pill-rust", "small", "large", "xlarge"];

/// v2's sandbox states (`status`): running, on its way (queued to
/// booting), stopping or pausing, stopped or paused, failed or lost, and
/// gone.
const STARTING: &[&str] = &["queued", "pending", "assigned", "booting"];
const STOPPING: &[&str] = &["stopping", "pausing"];
const STOPPED: &[&str] = &["stopped", "paused"];
const FAILED: &[&str] = &["failed", "lost"];
const GONE: &[&str] = &["deleted", "deleting"];

/// How long one wait for a process is, at most.
const WAIT_CHUNK_MS: u64 = 30_000;
/// The most of a command's stdout and of its stderr read back.
const LOG_MOST: usize = 64 * 1024 * 1024;
/// How many pages of a search, a reservation list or a log are read at most.
const PAGES_MOST: usize = 500;

/// A v2 sandbox's status.
pub fn status_of(sandbox: &Value) -> &str {
    sandbox.get("status").and_then(Value::as_str).unwrap_or("")
}

/// Deleted, or being deleted.
pub fn is_gone(sandbox: &Value) -> bool {
    GONE.contains(&status_of(sandbox))
}

/// The spec's state for a v2 sandbox.
pub fn spec_state(sandbox: &Value) -> &'static str {
    match status_of(sandbox) {
        "running" => "running",
        s if STARTING.contains(&s) => "starting",
        _ => "stopped",
    }
}

/// Active (running or on its way), and pill's own (`pill=1`): checked here
/// too, so a server that ignored the label filter never shows another's.
pub fn active(sandbox: &Value) -> bool {
    let s = status_of(sandbox);
    let pill = sandbox.get("labels").and_then(|l| l.get("pill")).and_then(Value::as_str) == Some("1");
    pill && (s == "running" || STARTING.contains(&s))
}

fn reason(sandbox: &Value) -> String {
    sandbox.get("error").and_then(Value::as_str).filter(|e| !e.is_empty()).map(|e| format!(": {}", e.chars().take(300).collect::<String>())).unwrap_or_default()
}

/// A v2 refusal as the spec says it, with what to do: a feature the
/// organization lacks is `unsupported` (pill passes the provider over for
/// the job, never counting it failing), money is `payment_required`, and
/// no Mac or slot free is `capacity_exhausted` (pill tries the next).
/// Every other is as v0's.
pub fn fail(err: ApiError) -> Fail {
    // A key v2 does not know: most likely a v0 key told v2 (by its address).
    if err.status() == Some(401) {
        let mut fail = crate::fail(err);
        fail.message = format!("{}; Daytona v2 takes a project API key from app.daytona.com (a v0 key from app.daytona.io is refused here)", fail.message);
        return fail;
    }
    let (code, hint) = match err.code() {
        "FEATURE_NOT_ENABLED" | "ENTITLEMENT_REQUIRED" => (codes::UNSUPPORTED, "this Daytona organization does not have it enabled (macOS sandboxes are turned on by Daytona, per organization)"),
        "INSUFFICIENT_BALANCE" | "PAYMENT_METHOD_REQUIRED" | "PROJECT_BUDGET_EXCEEDED" | "CHARGE_FAILED" | "BILLING_DISABLED" => {
            (codes::PAYMENT_REQUIRED, "add credit or a payment method, or raise the project's budget, at app.daytona.com")
        }
        "NO_MAC_AVAILABLE" | "NO_FREE_SLOT" | "NO_ACTIVE_RESERVATION" | "AUTO_RESERVE_LIMIT_REACHED" | "MAC_DISK_FULL" => (codes::CAPACITY_EXHAUSTED, "no Daytona Mac has room for it now"),
        "REGION_UNAVAILABLE" | "PLACEMENT_UNAVAILABLE" | "OVERLOADED" | "LIMIT_EXCEEDED" => (codes::CAPACITY_EXHAUSTED, "Daytona has no room for it now"),
        "RATE_LIMITED" => (codes::RATE_LIMITED, "asked too often"),
        _ => return crate::fail(err),
    };
    let mut fail = crate::fail(err);
    fail.code = code.to_owned();
    fail.message = format!("{}; {hint}", fail.message);
    fail
}

/// Whether a refusal says the sandbox is not here (404) or is served by
/// another region's API.
fn elsewhere(err: &ApiError) -> bool {
    crate::gone(err) || matches!(err.code(), "WORKLOAD_PLANE_ELSEWHERE" | "MANAGEMENT_PLANE_ELSEWHERE")
}

/// A leaf region and its own API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    pub id: String,
    pub base: String,
}

/// Daytona v2 as one credential reaches it: the API asked, the regions'
/// own APIs (read once, when first needed), and a client for each.
pub struct V2 {
    base: String,
    key: String,
    target: Option<String>,
    apis: RefCell<Vec<(String, Rc<Api>)>>,
    regions: RefCell<Option<Vec<Region>>>,
}

impl V2 {
    pub fn new(api: Api, env: &Env, cred: &Credential) -> Result<V2, Fail> {
        let base = env.base_for(cred, crate::ApiMode::V2);
        Ok(V2 { base: base.clone(), key: cred.key.clone(), target: cred.target.clone(), apis: RefCell::new(vec![(base, Rc::new(api))]), regions: RefCell::new(None) })
    }

    /// The client of `base`, made once.
    fn at(&self, base: &str) -> Result<Rc<Api>, Fail> {
        if let Some((_, api)) = self.apis.borrow().iter().find(|(b, _)| b == base) {
            return Ok(api.clone());
        }
        let api = Rc::new(crate::client(base, &self.key).map_err(|why| Fail::new(1, codes::INTERNAL, why))?);
        self.apis.borrow_mut().push((base.to_owned(), api.clone()));
        Ok(api)
    }

    fn home(&self) -> Rc<Api> {
        self.apis.borrow()[0].1.clone()
    }

    /// The leaf regions with an API of their own, under the credential's
    /// `target` when it names one. None when the API asked is already a
    /// region's (`api.<region>.daytona.com`), or `/regions` says none.
    pub fn regions(&self, within: Duration) -> Vec<Region> {
        if let Some(known) = self.regions.borrow().as_ref() {
            return known.clone();
        }
        let found = if matches!(crate::v2_host_region(&self.base), Some(Some(_))) {
            Vec::new()
        } else {
            self.home().call(Method::GET, "/regions", None, &[], within).map(|got| regions_in(&got, &self.base, self.target.as_deref())).unwrap_or_default()
        };
        *self.regions.borrow_mut() = Some(found.clone());
        found
    }

    /// Every API a sandbox may be at: the one asked, then each region's
    /// (what two of them both answer is told once by its id).
    pub fn bases(&self, within: Duration) -> Vec<String> {
        let mut bases: Vec<String> = vec![self.base.clone()];
        for r in self.regions(within) {
            if !bases.contains(&r.base) {
                bases.push(r.base);
            }
        }
        bases
    }

    /// Sandbox `id`, where it is: the API asked, else each region's.
    pub fn locate(&self, id: &str, deadline: &Deadline) -> Result<(Rc<Api>, Value), Fail> {
        let path = format!("/sandboxes/{}", segment(id));
        let home = self.home();
        let first = match home.call(Method::GET, &path, None, &[], deadline.request()?) {
            Ok(found) => return Ok((home, found)),
            Err(err) if elsewhere(&err) => err,
            Err(err) => return Err(fail(err)),
        };
        for base in self.bases(deadline.request()?) {
            if base == self.base {
                continue;
            }
            let api = self.at(&base)?;
            match api.call(Method::GET, &path, None, &[], deadline.request()?) {
                Ok(found) => return Ok((api, found)),
                Err(err) if elsewhere(&err) => {}
                Err(err) => return Err(fail(err)),
            }
        }
        let mut not_found = fail(first);
        not_found.code = codes::NOT_FOUND.to_owned();
        Err(not_found)
    }

    /// Every sandbox with `labels`, each once, across every API it may be
    /// at (a global answer and a region's may both hold it).
    pub fn search(&self, labels: &[(&str, &str)], deadline: &Deadline) -> Result<Vec<Value>, Fail> {
        let mut seen: BTreeMap<String, Value> = BTreeMap::new();
        for (i, base) in self.bases(deadline.request()?).into_iter().enumerate() {
            match self.search_at(&base, labels, deadline, &mut seen) {
                Ok(()) => {}
                // The API asked answered: a region's that fails is passed
                // over (what it holds the global answer has too, or a later
                // look will), never the whole count.
                Err(failed) if i > 0 && failed.code != codes::TIMEOUT => {}
                Err(failed) => return Err(failed),
            }
        }
        Ok(seen.into_values().collect())
    }

    /// One API's search, page by page, each sandbox once in `seen`.
    fn search_at(&self, base: &str, labels: &[(&str, &str)], deadline: &Deadline, seen: &mut BTreeMap<String, Value>) -> Result<(), Fail> {
        let api = self.at(base)?;
        let mut cursor: Option<String> = None;
        for page in 0.. {
            if page >= PAGES_MOST {
                return Err(Fail::timeout(format!("Daytona's search of sandboxes did not end within {PAGES_MOST} pages")));
            }
            let mut path = format!("/sandboxes/search?labels={}&limit=100", crate::labels_query(labels));
            if let Some(c) = &cursor {
                path.push_str(&format!("&cursor={}", query(c)));
            }
            let got = api.call(Method::GET, &path, None, &[], deadline.request()?).map_err(fail)?;
            let Some(Value::Array(items)) = got.get("sandboxes") else {
                return Err(Fail::bad_answer("Daytona's search of sandboxes is not a list"));
            };
            for s in items {
                if let Some(id) = s.get("id").and_then(Value::as_str) {
                    seen.entry(id.to_owned()).or_insert_with(|| s.clone());
                }
            }
            match got.get("next_cursor").and_then(Value::as_str).filter(|c| !c.is_empty()) {
                Some(next) if cursor.as_deref() != Some(next) && !items.is_empty() => cursor = Some(next.to_owned()),
                _ => break,
            }
        }
        Ok(())
    }
}

/// The leaf regions `/regions` names with an API (`api_base_url`) a key may
/// go to: `https://` (plain `http://` only beside a plain `http://` API, a
/// test's), and a Daytona host when the API asked is one. Under `target`
/// alone when it is set: the region itself, one whose id starts with it
/// (`eu-central` holds `eu-central-fra-1`), or one under it.
pub fn regions_in(got: &Value, base: &str, target: Option<&str>) -> Vec<Region> {
    let Some(Value::Array(all)) = got.get("regions") else { return Vec::new() };
    let daytona = crate::is_v2_host(base);
    let mut out: Vec<Region> = Vec::new();
    for r in all {
        let (Some(id), Some(url)) = (r.get("id").and_then(Value::as_str), r.get("api_base_url").and_then(Value::as_str)) else { continue };
        let url = url.trim().trim_end_matches('/');
        if check_base(url).is_err() || (url.starts_with("http://") && !base.starts_with("http://")) || (daytona && !crate::is_v2_host(url)) {
            continue;
        }
        if let Some(t) = target {
            let under = r.get("parent_region_ids").and_then(Value::as_array).is_some_and(|p| p.iter().any(|p| p.as_str() == Some(t)));
            if !(id == t || id.starts_with(&format!("{t}-")) || under) {
                continue;
            }
        }
        if !out.iter().any(|o| o.id == id) {
            out.push(Region { id: id.to_owned(), base: url.to_owned() });
        }
    }
    out
}

/// One sandbox as `list` shows it. A Mac's `cpu` is its cores; a Linux
/// sandbox's is cores of 2 vCPUs each.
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
    if let Some(created) = sandbox.get("created_at").and_then(epoch_s) {
        item.insert("up_s".into(), json!((now - created).max(0)));
    }
    if let Some(name) = sandbox.get("name").and_then(Value::as_str).map(clean_name).filter(|n| !n.is_empty() && n.as_str() != id) {
        item.insert("name".into(), json!(name));
    }
    if let Some(cpu) = sandbox.get("cpu").and_then(Value::as_f64).filter(|c| c.is_finite() && *c > 0.0) {
        let mac = sandbox.get("class").and_then(Value::as_str) == Some("macos");
        let vcpu = if mac { cpu.round() } else { (cpu * 2.0).round() };
        if vcpu >= 1.0 {
            item.insert("vcpu".into(), json!(vcpu as u64));
        }
    }
    if let Some(mib) = sandbox.get("memory_mib").and_then(Value::as_u64).filter(|m| *m >= 1024) {
        item.insert("mem_gb".into(), json!((mib as f64 / 1024.0).round() as u64));
    }
    Some(Value::Object(item))
}

pub fn count(d: &V2, env: &Env) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, "count");
    let n = d.search(&[("pill", "1")], &deadline)?.iter().filter(|s| active(s)).count();
    Ok(json!({ "active": n }))
}

/// `list`: every active pill sandbox in one answer (each once across
/// regions, which a cursor per region could not promise), so no `next`.
pub fn list(d: &V2, env: &Env, project: Option<&str>) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, "list");
    let mut labels = vec![("pill", "1")];
    if let Some(project) = project {
        labels.push(("pill_project", project));
    }
    let now = now_s();
    let sandboxes: Vec<Value> = d.search(&labels, &deadline)?.iter().filter(|s| active(s)).filter_map(|s| list_item(s, now)).collect();
    Ok(json!({ "sandboxes": sandboxes, "next": null }))
}

/// What every v2 create sends: its labels, persistent (stopped once idle,
/// its files kept, never deleted), idle for `--ttl` (a day without one),
/// and the key a lost answer is asked again with.
fn common(body: &mut Map<String, Value>, thread: &str, opts: &CreateOpts, tag: &str) {
    body.insert("labels".into(), Value::Object(label_map(thread, opts.project, tag)));
    body.insert("persistent".into(), json!(true));
    body.insert("idempotency_key".into(), json!(tag));
    let ttl = opts.ttl_s.unwrap_or(TTL_MOST_S).clamp(TTL_LEAST_S, TTL_MOST_S);
    body.insert("lifecycle_policy".into(), json!({ "idle_expiry_seconds": ttl, "on_idle_timeout": "stop" }));
}

/// The body of a v2 Linux create (`POST /sandboxes`). Asked no size: the
/// platform's default. Sized: `cpu` in cores (2 vCPUs each), the same as
/// its most, and its memory and disk in MiB.
pub fn linux_body(image: &str, thread: &str, opts: &CreateOpts, cred: &Credential, tag: &str) -> Value {
    let mut body = Map::new();
    common(&mut body, thread, opts, tag);
    if let Some(target) = &cred.target {
        body.insert("region_id".into(), json!(target));
    }
    if let Some(snapshot) = &cred.snapshot {
        body.insert("image".into(), json!(snapshot));
    }
    if let Some(((vcpu, ram_gb), _)) = opts.sized(image) {
        let cores = f64::from(vcpu) / 2.0;
        body.insert("cpu".into(), json!(cores));
        body.insert("cores_max".into(), json!(cores));
        body.insert("memory_mib".into(), json!(ram_gb * 1024));
        body.insert("memory_max_mib".into(), json!(ram_gb * 1024));
        body.insert("disk_mib".into(), json!(crate::disk_gb(vcpu, ram_gb) * 1024));
    }
    Value::Object(body)
}

/// The macOS image a create asks: the credential's snapshot, else an
/// `--image` that names one of its own, else `base-macos`.
pub fn macos_image<'a>(image: &'a str, cred: &'a Credential) -> &'a str {
    if let Some(snapshot) = &cred.snapshot {
        return snapshot;
    }
    let image = image.trim();
    if NOT_A_MAC_IMAGE.contains(&image.to_ascii_lowercase().as_str()) {
        MACOS_IMAGE
    } else {
        image
    }
}

/// The cores and MiB a macOS create asks, when `--vcpu`/`--ram-gb` asked
/// any (raised to a Mac sandbox's least); else its model's default.
pub fn macos_share(opts: &CreateOpts) -> (Option<u32>, Option<u64>) {
    (opts.vcpu.map(|c| c.max(MAC_CORES_LEAST)), opts.ram_gb.map(|g| (u64::from(g) * 1024).max(MAC_MEMORY_LEAST_MIB)))
}

/// The body of a macOS create (`POST /sandboxes/macos`): under
/// `reservation` (an active one's id, or `"new"`, which is never renewed).
pub fn macos_body(image: &str, thread: &str, opts: &CreateOpts, cred: &Credential, tag: &str, region: Option<&str>, reservation: &str) -> Value {
    let mut body = Map::new();
    body.insert("image".into(), json!(macos_image(image, cred)));
    common(&mut body, thread, opts, tag);
    if let Some(region) = region {
        body.insert("region_id".into(), json!(region));
    }
    body.insert("reservation".into(), json!(reservation));
    if reservation == "new" {
        // A Mac leased for this create is never renewed by itself: a day's
        // lease, then gone, unless the member renews it.
        body.insert("auto_renew".into(), json!(false));
    }
    let (cores, memory) = macos_share(opts);
    if let Some(cores) = cores {
        body.insert("cores".into(), json!(cores));
    }
    if let Some(memory) = memory {
        body.insert("memory_mib".into(), json!(memory));
    }
    Value::Object(body)
}

/// A Mac model's cores and memory, and the share a sandbox gets on it by
/// default (`GET /mac-models`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MacModel {
    pub cores: u64,
    pub memory_mib: u64,
    pub default_cores: u64,
    pub default_memory_mib: u64,
    pub default_disk_mib: u64,
}

impl MacModel {
    /// A model as `/mac-models` lists it, or as `/mac-catalog` gives it
    /// inline: `{"id", "cores", "memory_mib", "default_size": {...}}`.
    fn read(m: &Value) -> MacModel {
        let n = |v: Option<&Value>, k: &str| v.and_then(|v| v.get(k)).and_then(Value::as_u64).unwrap_or(0);
        let d = m.get("default_size");
        MacModel {
            cores: n(Some(m), "cores"),
            memory_mib: n(Some(m), "memory_mib"),
            default_cores: n(d, "cores"),
            default_memory_mib: n(d, "memory_mib"),
            default_disk_mib: n(d, "disk_mib"),
        }
    }
}

pub fn mac_models(got: &Value) -> BTreeMap<String, MacModel> {
    let mut out = BTreeMap::new();
    for m in got.get("mac_models").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = m.get("id").and_then(Value::as_str) else { continue };
        out.insert(id.to_owned(), MacModel::read(m));
    }
    out
}

/// An offer's model (`/mac-catalog`): its id, and the model itself when
/// it comes inline. Daytona gives either `"model": "<id>"` or the whole
/// model, `"model": {"id": "<id>", "cores": .., "memory_mib": .., "default_size": {..}}`.
fn offered_model(m: &Value) -> Option<(&str, Option<MacModel>)> {
    let model = m.get("model")?;
    if let Some(id) = model.as_str() {
        return Some((id, None));
    }
    let id = model.as_object()?.get("id").and_then(Value::as_str)?;
    Some((id, Some(MacModel::read(model))))
}

/// Whether a model may hold what was asked: unknown models may.
fn model_fits(model: Option<&MacModel>, cores: Option<u32>, memory: Option<u64>) -> bool {
    let Some(m) = model else { return true };
    cores.is_none_or(|c| m.cores == 0 || u64::from(c) <= m.cores) && memory.is_none_or(|mem| m.memory_mib == 0 || mem <= m.memory_mib)
}

/// The least a reservation that does not renew must have left of its
/// lease to be made under: a sandbox in its last minutes would stop at once.
pub const LEASE_LEFT_LEAST_S: i64 = 900;
/// The most sandboxes one Apple Silicon Mac runs at once (Apple's licence).
pub const MAC_SLOTS_MOST: u64 = 2;

/// An active reservation with room for one more sandbox of what was asked
/// (or of its model's default share): one Mac holds two sandboxes at most,
/// and one that does not renew must have 15 minutes of its lease left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Room {
    pub id: String,
    pub region: Option<String>,
    /// It renews itself (`auto_renew`): one that does not is used first.
    pub renews: bool,
}

pub fn reservation_with_room(r: &Value, models: &BTreeMap<String, MacModel>, cores: Option<u32>, memory: Option<u64>, now: i64) -> Option<Room> {
    if r.get("status").and_then(Value::as_str) != Some("active") {
        return None;
    }
    if r.get("slots_used").and_then(Value::as_u64).unwrap_or(0) >= MAC_SLOTS_MOST {
        return None;
    }
    let renews = r.get("auto_renew").and_then(Value::as_bool) != Some(false);
    if !renews && r.get("period_end").and_then(epoch_s).is_some_and(|end| end < now + LEASE_LEFT_LEAST_S) {
        return None;
    }
    let id = r.get("id").and_then(Value::as_str)?;
    let model = r.get("model").and_then(Value::as_str)?;
    let cap = r.get("capacity").filter(|c| c.is_object())?;
    let used = r.get("resources_used");
    let n = |v: Option<&Value>, k: &str| v.and_then(|v| v.get(k)).and_then(Value::as_u64).unwrap_or(0);
    let known = models.get(model);
    let need_cores = cores.map(u64::from).or_else(|| known.map(|m| m.default_cores).filter(|c| *c > 0));
    let need_memory = memory.or_else(|| known.map(|m| m.default_memory_mib).filter(|m| *m > 0));
    let need_disk = known.map(|m| m.default_disk_mib).filter(|d| *d > 0).unwrap_or(MAC_DISK_LEAST_MIB).max(MAC_DISK_LEAST_MIB);
    let fits = match (need_cores, need_memory) {
        (Some(c), Some(m)) => {
            n(Some(cap), "cores").saturating_sub(n(used, "cores")) >= c
                && n(Some(cap), "memory_mib").saturating_sub(n(used, "memory_mib")) >= m
                && n(Some(cap), "disk_mib").saturating_sub(n(used, "disk_mib")) >= need_disk
        }
        // Its model's share unknown: only an empty Mac is sure to have room.
        _ => r.get("slots_used").and_then(Value::as_u64).unwrap_or(0) == 0 && n(used, "cores") == 0,
    };
    fits.then(|| Room { id: id.to_owned(), region: r.get("region_id").and_then(Value::as_str).map(str::to_owned), renews })
}

/// Whether region `rid` is under `target`: one of the regions `/regions`
/// found under it (its parents read there: `earth`, `eu`), else by its
/// name (`eu-central` holds `eu-central-fra-1`). No target: any.
pub fn in_target(rid: &str, target: Option<&str>, regions: &[Region]) -> bool {
    match target {
        None => true,
        Some(_) if !regions.is_empty() => regions.iter().any(|r| r.id == rid),
        Some(t) => rid == t || rid.starts_with(&format!("{t}-")),
    }
}

/// The cheapest Mac on offer (`GET /mac-catalog`) that may hold what was
/// asked: its price per lease, region, and model.
pub fn cheapest_offer(got: &Value, models: &BTreeMap<String, MacModel>, in_target: &dyn Fn(&str) -> bool, cores: Option<u32>, memory: Option<u64>) -> Option<(u64, String, String)> {
    let mut best: Option<(u64, String, String)> = None;
    for region in got.get("regions").and_then(Value::as_array).into_iter().flatten() {
        let Some(rid) = region.get("id").and_then(Value::as_str) else { continue };
        if !in_target(rid) {
            continue;
        }
        for m in region.get("models").and_then(Value::as_array).into_iter().flatten() {
            let Some((model, inline)) = offered_model(m) else { continue };
            let available = m.get("available").and_then(Value::as_u64).unwrap_or(0);
            let Some(cents) = m.get("price").and_then(|p| p.get("period_cents")).and_then(Value::as_f64).filter(|c| c.is_finite() && *c >= 0.0) else { continue };
            if available == 0 || !model_fits(models.get(model).or(inline.as_ref()), cores, memory) {
                continue;
            }
            let cents = cents.round() as u64;
            if best.as_ref().is_none_or(|(b, _, _)| cents < *b) {
                best = Some((cents, rid.to_owned(), model.to_owned()));
            }
        }
    }
    best
}

/// `create`: a Linux sandbox, or a Mac (`--os macos`), waited for until it
/// runs and its work folder is made. Still on its way when the time is
/// up: `starting`. One that failed is deleted (a Mac's reservation stays
/// the organization's, for the next create), and one that could not be
/// deleted is `starting` too, for pill to destroy.
pub fn create(d: &V2, env: &Env, cred: &Credential, image: &str, thread: &str, opts: &CreateOpts) -> Result<Value, Fail> {
    let deadline = env.deadline(env.create_wait, "create");
    let tag: String = idempotency_key("").chars().take(24).collect();
    let (mut api, made) = if opts.macos {
        let (base, region, reservation) = place_mac(d, &deadline, cred.target.as_deref(), opts)?;
        let api = d.at(&base)?;
        let body = macos_body(image, thread, opts, cred, &tag, region.as_deref(), &reservation);
        let made = post_once(&api, env, "/sandboxes/macos", &body, &tag, &deadline)?;
        (api, made)
    } else {
        let api = d.home();
        let body = linux_body(image, thread, opts, cred, &tag);
        let made = post_once(&api, env, "/sandboxes", &body, &tag, &deadline)?;
        (api, made)
    };
    // The size it started at, for a Linux sandbox: a named one, or the
    // platform's default (as v0 says it).
    let started_as = if opts.macos || cred.snapshot.is_some() {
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
    let id = made.get("id").and_then(Value::as_str).ok_or_else(|| Fail::bad_answer("Daytona made a sandbox and gave no id"))?.to_owned();
    sandbox_id(&id).map_err(|_| Fail::bad_answer("Daytona gave a sandbox id pill cannot pass on"))?;
    // Deleted where it was last found. Not deleted, it is `starting`, so
    // pill knows of it and destroys it.
    let failed = |api: &Api, fail: Fail| {
        let deleted = destroy_by(api, env, &id, &Deadline::within(deadline.cleanup(), "destroy"));
        let held = env.secrets();
        failed_create(said(json!({ "id": id, "state": "starting" })), fail, deleted, &held.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let path = format!("/sandboxes/{}", segment(&id));
    let mut sandbox = made;
    while status_of(&sandbox) != "running" {
        let status = status_of(&sandbox).to_owned();
        if FAILED.contains(&status.as_str()) || GONE.contains(&status.as_str()) || STOPPED.contains(&status.as_str()) || STOPPING.contains(&status.as_str()) {
            let kept = if opts.macos { " (its Mac's reservation stays the organization's, for the next create)" } else { "" };
            return failed(&api, Fail::new(1, codes::CREATE_FAILED, format!("Daytona's sandbox {id} did not start (it is {status}){}{kept}", reason(&sandbox))));
        }
        if deadline.left() < env.poll + Duration::from_millis(500) {
            return Ok(said(json!({ "id": id, "state": "starting" })));
        }
        std::thread::sleep(env.poll);
        let Ok(within) = deadline.request() else {
            return Ok(said(json!({ "id": id, "state": "starting" })));
        };
        match api.call(Method::GET, &path, None, &[], within) {
            Ok(now) => {
                // The create's answer may lack what a look has.
                sandbox = merge(sandbox, now);
            }
            // Served by another region's API (or not listed here yet): looked
            // for there, and asked there from now on.
            Err(err) if elsewhere(&err) => {
                if let Ok((found, now)) = d.locate(&id, &deadline) {
                    api = found;
                    sandbox = merge(sandbox, now);
                }
            }
            Err(err) if crate::passing(&err) || err.status() == Some(429) => {}
            Err(err) => return failed(&api, fail(err)),
        }
    }
    if deadline.left() < MKDIR_LEAST {
        return Ok(said(json!({ "id": id, "state": "running" })));
    }
    let asking = Asking { retry_for: Duration::from_secs(10), poll: env.poll, most: deadline.left() };
    let made_dir = toolbox(d, &sandbox).and_then(|tb| process(&tb, &id, &format!("mkdir -p {WORK_DIR}"), 15, asking));
    let broke = match made_dir {
        Ok(ran) if ran.code == 0 => None,
        Ok(ran) => Some(format!("it exited {}", ran.code)),
        Err(fail) => Some(fail.message),
    };
    if let Some(why) = broke {
        return failed(&api, Fail::new(1, codes::CREATE_FAILED, format!("Daytona's sandbox {id} could not make its work folder: {why}")));
    }
    Ok(said(json!({ "id": id, "state": "running" })))
}

/// `was`, with every key `now` has taken from `now`.
fn merge(mut was: Value, now: Value) -> Value {
    match (was.as_object_mut(), now) {
        (Some(w), Value::Object(n)) => {
            for (k, v) in n {
                w.insert(k, v);
            }
            was
        }
        (_, now) => now,
    }
}

/// A create, asked again (the same idempotency key) while its answer was
/// lost on the way, the API faltered (500, 502-504) or asked to wait
/// (429): Daytona makes it, and buys its Mac's lease, once whatever is
/// asked again under the same key.
fn post_once(api: &Api, env: &Env, path: &str, body: &Value, tag: &str, deadline: &Deadline) -> Result<Value, Fail> {
    let started = Instant::now();
    loop {
        match api.call(Method::POST, path, Some(body), &[("Idempotency-Key", tag)], deadline.request()?) {
            Ok(made) => return Ok(made),
            Err(err) if (err.is_transient() || matches!(err.status(), Some(500 | 429))) && started.elapsed() < RECOVER_MOST && deadline.left() > env.poll + Duration::from_secs(1) => std::thread::sleep(env.poll),
            Err(err) => return Err(fail(err)),
        }
    }
}

/// Where a Mac goes: an API, its region, and the reservation it is made
/// under. An active reservation with room first (no new lease), one that
/// does not renew before one that does; else a new one where the cheapest
/// Mac that may hold it is on offer; with no catalog to read, a new one
/// wherever Daytona puts it. A new lease is bought only once every API's
/// reservations were read whole and none had room: a list that cannot be
/// read (anything but 404 or another region's) fails the create, never
/// buys a second Mac beside one the organization has.
fn place_mac(d: &V2, deadline: &Deadline, target: Option<&str>, opts: &CreateOpts) -> Result<(String, Option<String>, String), Fail> {
    let (cores, memory) = macos_share(opts);
    let bases = d.bases(deadline.request()?);
    let regions = d.regions(deadline.request()?);
    let base_of = |region: &str, listed_at: &str| regions.iter().find(|r| r.id == region).map(|r| r.base.clone()).unwrap_or_else(|| listed_at.to_owned());
    let under = |rid: &str| in_target(rid, target, &regions);
    let models: BTreeMap<String, MacModel> = d.home().call(Method::GET, "/mac-models", None, &[], deadline.request()?).map(|got| mac_models(&got)).unwrap_or_default();
    let unread = |why: Fail| Fail::new(why.exit, &why.code, format!("Daytona's Mac reservations could not be read, so no new Mac is leased: {}", why.message));
    let now = now_s();
    let mut rooms: Vec<(String, Room)> = Vec::new();
    for base in &bases {
        let api = d.at(base)?;
        let mut cursor: Option<String> = None;
        for page in 0.. {
            if page >= PAGES_MOST {
                return Err(unread(Fail::timeout(format!("the list did not end within {PAGES_MOST} pages"))));
            }
            let path = match &cursor {
                Some(c) => format!("/reservations?cursor={}", query(c)),
                None => "/reservations".to_owned(),
            };
            let got = match api.call(Method::GET, &path, None, &[], deadline.request()?) {
                Ok(got) => got,
                // None here (or this API keeps none): the next API.
                Err(err) if elsewhere(&err) => break,
                Err(err) => return Err(unread(fail(err))),
            };
            let Some(Value::Array(all)) = got.get("reservations") else {
                return Err(unread(Fail::bad_answer("a page of them is not a list")));
            };
            for r in all {
                if r.get("region_id").and_then(Value::as_str).is_some_and(|rid| !under(rid)) {
                    continue;
                }
                if let Some(room) = reservation_with_room(r, &models, cores, memory, now) {
                    if !rooms.iter().any(|(_, seen)| seen.id == room.id) {
                        rooms.push((base.clone(), room));
                    }
                }
            }
            match got.get("next_cursor").and_then(Value::as_str).filter(|c| !c.is_empty()) {
                Some(next) if cursor.as_deref() != Some(next) && !all.is_empty() => cursor = Some(next.to_owned()),
                _ => break,
            }
        }
    }
    // One that ends with its lease first, so a renewing one is not kept alive by pill.
    if let Some((listed_at, room)) = rooms.iter().find(|(_, r)| !r.renews).or_else(|| rooms.first()) {
        let at = room.region.as_deref().map(|rid| base_of(rid, listed_at)).unwrap_or_else(|| listed_at.clone());
        return Ok((at, room.region.clone(), room.id.clone()));
    }
    // Else a new lease where the cheapest Mac that fits is on offer.
    let mut read_any = false;
    let mut best: Option<(u64, String, String, String)> = None;
    for base in &bases {
        let Ok(got) = d.at(base)?.call(Method::GET, "/mac-catalog", None, &[], deadline.request()?) else { continue };
        read_any = true;
        if let Some((cents, region, model)) = cheapest_offer(&got, &models, &under, cores, memory) {
            if best.as_ref().is_none_or(|(b, ..)| cents < *b) {
                best = Some((cents, region, model, base.clone()));
            }
        }
    }
    match best {
        Some((_, region, _, listed_at)) => Ok((base_of(&region, &listed_at), Some(region), "new".to_owned())),
        None if read_any => {
            let asked = match (cores, memory) {
                (None, None) => String::new(),
                _ => format!(" with {} cores and {} GiB", cores.map(|c| c.to_string()).unwrap_or_else(|| "any".into()), memory.map(|m| (m / 1024).to_string()).unwrap_or_else(|| "any".into())),
            };
            Err(Fail::new(1, codes::CAPACITY_EXHAUSTED, format!("no Daytona macOS machines{asked} are currently available across regions")))
        }
        None => Ok((d.base.clone(), target.map(str::to_owned), "new".to_owned())),
    }
}

/// `status`: the spec's state; deleted or being deleted is `not_found`.
pub fn status(d: &V2, env: &Env, id: &str) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, "status");
    let (_, sandbox) = d.locate(id, &deadline)?;
    if is_gone(&sandbox) {
        return Err(Fail::new(1, codes::NOT_FOUND, format!("Daytona's sandbox {id} is {}", status_of(&sandbox))));
    }
    Ok(json!({ "id": id, "state": spec_state(&sandbox) }))
}

/// `stop` and `kill` (`POST /sandboxes/{id}/stop`, its files kept). One
/// already stopped, paused, stopping or failed is stopped; `kill` takes one
/// gone as stopped, `stop` reports it not found.
pub fn stop(d: &V2, env: &Env, id: &str, kill: bool) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, if kill { "kill" } else { "stop" });
    let stopped = || Ok(json!({ "id": id, "state": "stopped" }));
    let (api, sandbox) = match d.locate(id, &deadline) {
        Ok(found) => found,
        Err(f) if kill && f.code == codes::NOT_FOUND => return stopped(),
        Err(f) => return Err(f),
    };
    let s = status_of(&sandbox);
    if GONE.contains(&s) {
        return if kill { stopped() } else { Err(Fail::new(1, codes::NOT_FOUND, format!("Daytona's sandbox {id} is {s}"))) };
    }
    if STOPPED.contains(&s) || STOPPING.contains(&s) || FAILED.contains(&s) {
        return stopped();
    }
    match api.call(Method::POST, &format!("/sandboxes/{}/stop", segment(id)), None, &[], deadline.request()?) {
        Ok(_) => stopped(),
        Err(err) if kill && crate::gone(&err) => stopped(),
        Err(err) if err.status() == Some(409) => {
            let now = api.call(Method::GET, &format!("/sandboxes/{}", segment(id)), None, &[], deadline.request()?).map_err(fail)?;
            let s = status_of(&now);
            if s == "running" || STARTING.contains(&s) {
                return Err(fail(err));
            }
            stopped()
        }
        Err(err) => Err(fail(err)),
    }
}

/// `destroy`: `DELETE /sandboxes/{id}`, asked again while a change is under
/// way, then looked at until it is gone (404, or `deleted`) while there is
/// time. One already gone is destroyed. A Mac's reservation stays the
/// organization's: the next macOS create uses it.
pub fn destroy(d: &V2, env: &Env, id: &str) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, "destroy");
    match d.locate(id, &deadline) {
        Ok((api, _)) => destroy_by(&api, env, id, &deadline),
        Err(f) if f.code == codes::NOT_FOUND => Ok(json!({ "id": id, "state": "destroyed" })),
        Err(f) => Err(f),
    }
}

fn destroy_by(api: &Api, env: &Env, id: &str, deadline: &Deadline) -> Result<Value, Fail> {
    let path = format!("/sandboxes/{}", segment(id));
    loop {
        match api.call(Method::DELETE, &path, None, &[], deadline.request()?) {
            Ok(_) => break,
            Err(err) if crate::gone(&err) => break,
            Err(err) if err.status() == Some(409) && deadline.left() > env.poll + Duration::from_secs(1) => std::thread::sleep(env.poll),
            Err(err) => return Err(fail(err)),
        }
    }
    let looking = Instant::now();
    while deadline.left() > env.poll + Duration::from_secs(1) && looking.elapsed() < GONE_WAIT {
        let Ok(within) = deadline.request() else { break };
        match api.call(Method::GET, &path, None, &[], within) {
            Ok(now) if status_of(&now) == "deleted" => break,
            Ok(_) => {}
            Err(err) if crate::gone(&err) => break,
            Err(err) if crate::passing(&err) || err.status() == Some(429) => {}
            Err(_) => break,
        }
        std::thread::sleep(env.poll);
    }
    Ok(json!({ "id": id, "state": "destroyed" }))
}

/// `resume`: wakes a stopped sandbox (`POST /start`) or a paused one
/// (`POST /resume`, its memory kept) and waits until it runs. A stop still
/// going is waited out; failed or lost is `resume_failed`; gone is
/// `not_found`. Still waking when the time is up: `starting`. One found
/// running has its idle timer started again.
pub fn resume(d: &V2, env: &Env, id: &str) -> Result<Value, Fail> {
    let deadline = env.deadline(env.resume_wait, "resume");
    let out_of_time = |waking: bool| {
        if waking {
            Ok(json!({ "id": id, "state": "starting" }))
        } else {
            Err(Fail::timeout(format!("`resume` did not finish within {} ms", env.resume_wait.as_millis())))
        }
    };
    let (api, mut sandbox) = d.locate(id, &deadline)?;
    let path = format!("/sandboxes/{}", segment(id));
    let (mut waking, mut asks, mut stale) = (false, 0u32, 0u32);
    loop {
        let s = status_of(&sandbox).to_owned();
        if is_gone(&sandbox) {
            return Err(Fail::new(1, codes::NOT_FOUND, format!("Daytona's sandbox {id} is {s}")));
        }
        if s == "running" {
            if !waking {
                crate::still_used(&api, &format!("{path}/reset-idle-timer"), &deadline);
            }
            return Ok(json!({ "id": id, "state": "running" }));
        }
        if FAILED.contains(&s.as_str()) {
            return Err(Fail::new(1, codes::RESUME_FAILED, format!("Daytona's sandbox {id} did not start again (it is {s}){}", reason(&sandbox))));
        }
        if STARTING.contains(&s.as_str()) {
            waking = true;
        } else if STOPPED.contains(&s.as_str()) {
            stale += 1;
            // Asked once and still stopped a few looks on: asked again
            // once, then it did not start.
            if asks == 0 || (stale > 3 && asks < 2) {
                let verb = if s == "paused" { "resume" } else { "start" };
                match api.call(Method::POST, &format!("{path}/{verb}"), None, &[], deadline.request()?) {
                    Ok(_) => {
                        asks += 1;
                        stale = 0;
                        waking = true;
                    }
                    Err(err) if crate::gone(&err) => return Err(fail(err)),
                    Err(err) if err.status() == Some(409) && err.code() == "CONFLICT" => {}
                    Err(err) => return Err(fail(err)),
                }
            } else if stale > 3 {
                return Err(Fail::new(1, codes::RESUME_FAILED, format!("Daytona's sandbox {id} did not start again (it is {s}){}", reason(&sandbox))));
            }
        }
        if deadline.left() < env.poll + Duration::from_millis(200) {
            return out_of_time(waking);
        }
        std::thread::sleep(env.poll);
        let Ok(within) = deadline.request() else { return out_of_time(waking) };
        match api.call(Method::GET, &path, None, &[], within) {
            Ok(now) => sandbox = now,
            Err(err) if crate::passing(&err) || err.status() == Some(429) => {}
            Err(err) => return Err(fail(err)),
        }
    }
}

/// A sandbox's toolbox: the proxy v2 names on it (`toolbox_proxy_url`),
/// one its key may go to.
pub fn toolbox(d: &V2, sandbox: &Value) -> Result<Toolbox, Fail> {
    let given = sandbox.get("toolbox_proxy_url").and_then(Value::as_str).map(str::trim).filter(|u| !u.is_empty()).ok_or_else(|| Fail::bad_answer("Daytona named no toolbox proxy for the sandbox"))?;
    let base = toolbox_base(&d.base, Some(given))?;
    let api = crate::client(&base, &d.key).map_err(|why| Fail::new(1, codes::INTERNAL, why))?;
    Ok(Toolbox { api, base, key: d.key.clone() })
}

/// How a v2 process ended: its exit code, its stdout and stderr byte for
/// byte, and whether it ran past its time (exit 124).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
}

impl Process {
    fn ran(self) -> Ran {
        Ran { code: self.code, output: String::from_utf8_lossy(&self.stdout).into_owned(), timed_out: self.timed_out }
    }
}

/// A process's output read back so far: stdout and stderr apart, where
/// the next page begins, and whether either stream reached its most (past
/// it, nothing more of that stream is kept: never a later piece past a gap).
#[derive(Debug, Default)]
pub struct Output {
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    pub cursor: Option<String>,
    pub capped: [bool; 2],
}

/// A log frame's base64, as Daytona's daemons give it: standard or URL-safe
/// (a macOS v2 daemon gives `aGlfbWFjCg`, `-__-`), padded or not.
pub fn decode_log_base64(data: &str) -> Result<Vec<u8>, base64::DecodeError> {
    use base64::alphabet;
    use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
    let config = GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent);
    let alphabet = if data.contains(['-', '_']) { &alphabet::URL_SAFE } else { &alphabet::STANDARD };
    GeneralPurpose::new(alphabet, config).decode(data.as_bytes())
}

/// A page of a process's logs, base64 frames, added to `o`: whether it was
/// the last.
pub fn take_logs(logs: &Value, o: &mut Output) -> Result<bool, Fail> {
    let frames = logs.get("frames").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    for f in frames {
        let (into, capped) = match f.get("channel").and_then(Value::as_str) {
            Some("stdout") => (&mut o.out, &mut o.capped[0]),
            Some("stderr") => (&mut o.err, &mut o.capped[1]),
            _ => continue,
        };
        let data = f.get("data").and_then(Value::as_str).unwrap_or("");
        let bytes = decode_log_base64(data).map_err(|e| Fail::bad_answer(format!("Daytona gave a log frame not in base64: {e}")))?;
        if !*capped && into.len() + bytes.len() <= LOG_MOST {
            into.extend_from_slice(&bytes);
        } else {
            *capped = true;
        }
        if let Some(c) = f.get("cursor").and_then(Value::as_str).filter(|c| !c.is_empty()) {
            o.cursor = Some(c.to_owned());
        }
    }
    if let Some(c) = logs.get("nextCursor").and_then(Value::as_str).filter(|c| !c.is_empty()) {
        o.cursor = Some(c.to_owned());
    }
    Ok(logs.get("eof").and_then(Value::as_bool).unwrap_or(false))
}

/// Runs `script` as `sh -c '<script>'` (stdin closed) and waits up to
/// `timeout_s`, Daytona's own timeout stopping it there. Asked again only
/// while the sandbox is not taking commands (409, 423, 425), never once
/// it may have run.
pub(crate) fn process(tb: &Toolbox, id: &str, script: &str, timeout_s: u64, how: Asking) -> Result<Process, Fail> {
    let started = Instant::now();
    let timeout_ms = timeout_s * 1000;
    let wait_ms = timeout_ms.min(WAIT_CHUNK_MS);
    let line = shell_line(&["sh".to_owned(), "-c".to_owned(), script.to_owned()]);
    let body = json!({ "kind": "exec", "shellCommand": line, "timeoutMs": timeout_ms, "stdin": "closed" });
    let at = format!("/{}/processes", segment(id));
    let within = (Duration::from_millis(wait_ms) + Duration::from_secs(15)).min(how.most);
    let made = loop {
        match tb.api.call(Method::POST, &format!("{at}?waitMs={wait_ms}&logs=base64"), Some(&body), &[], within) {
            Ok(made) => break made,
            Err(err) if matches!(err.status(), Some(409 | 423 | 425)) && started.elapsed() < how.retry_for => std::thread::sleep(how.poll),
            Err(err) => return Err(fail(err)),
        }
    };
    let pid = made.get("id").and_then(Value::as_str).filter(|p| !p.is_empty()).ok_or_else(|| Fail::bad_answer("Daytona started the command and gave no process id"))?.to_owned();
    let pat = format!("{at}/{}", segment(&pid));
    let mut o = Output::default();
    let mut eof = match made.get("logs").filter(|l| l.is_object()) {
        Some(logs) => take_logs(logs, &mut o)?,
        None => false,
    };
    let mut ended = made;
    let mut timed_out = false;
    // Waited for in pieces until it ends; past its time and a grace, given up.
    while ended.get("state").and_then(Value::as_str) != Some("terminal") {
        let left = (timeout_ms + 10_000).saturating_sub(started.elapsed().as_millis() as u64);
        if left == 0 {
            timed_out = true;
            break;
        }
        let chunk = left.min(WAIT_CHUNK_MS);
        match tb.api.call(Method::GET, &format!("{pat}/wait?timeoutMs={chunk}"), None, &[], (Duration::from_millis(chunk) + Duration::from_secs(15)).min(how.most)) {
            Ok(done) if matches!(done.get("reason").and_then(Value::as_str), Some("exited" | "signaled" | "failed" | "lost")) => {
                ended = merge(done, json!({ "state": "terminal" }));
            }
            // Its own time up, or the wait's: which one, the process says.
            Ok(_) => match tb.api.call(Method::GET, &pat, None, &[], REQUEST.min(how.most)) {
                Ok(now) => ended = now,
                Err(e) if crate::passing(&e) => std::thread::sleep(how.poll),
                Err(e) => return Err(fail(e)),
            },
            Err(e) if crate::passing(&e) || e.status() == Some(429) => std::thread::sleep(how.poll),
            Err(e) => return Err(fail(e)),
        }
    }
    // The rest of its output, page by page, to its end.
    let mut empty = 0;
    for _ in 0..PAGES_MOST {
        if eof || empty >= 3 {
            break;
        }
        let path = match &o.cursor {
            Some(c) => format!("{pat}/logs?encoding=base64&cursor={}", query(c)),
            None => format!("{pat}/logs?encoding=base64"),
        };
        let page = tb.api.call(Method::GET, &path, None, &[], REQUEST.min(how.most)).map_err(fail)?;
        // Read on while the cursor moves (a stream past its most moves it too).
        let before = o.cursor.clone();
        eof = take_logs(&page, &mut o)?;
        if o.cursor == before {
            empty += 1;
            if timed_out {
                break;
            }
            std::thread::sleep(how.poll.min(Duration::from_millis(200)));
        }
    }
    let reason = ended.get("reason").and_then(Value::as_str).unwrap_or("");
    let code = ended.get("exitCode").and_then(Value::as_i64);
    if timed_out || reason == "timed_out" {
        return Ok(Process { code: TIMED_OUT_EXIT, stdout: o.out, stderr: o.err, timed_out: true });
    }
    let code = match (reason, code) {
        (_, Some(code)) => exit_code(code),
        ("signaled", None) => 137,
        ("lost" | "failed", None) => return Err(Fail::bad_answer(format!("Daytona lost the command ({reason})"))),
        _ => return Err(Fail::bad_answer("Daytona ran the command and gave no exit code")),
    };
    Ok(Process { code, stdout: o.out, stderr: o.err, timed_out: false })
}

/// `exec`: the command's stdout, stderr and exit code, byte for byte, as v2
/// gives them. stdin never goes in a command line: it is uploaded through
/// the Files API into a folder its owner alone may read, opened, and
/// removed before the command runs; the folder is removed however it ends.
pub fn exec(d: &V2, env: &Env, id: &str, cmd: &[String], stdin: Option<Vec<u8>>) -> Result<Done, Fail> {
    let deadline = env.deadline(env.exec_wait.max(Duration::from_secs(30)), "exec");
    let (_, sandbox) = d.locate(id, &deadline)?;
    let tb = toolbox(d, &sandbox)?;
    let how = Asking { retry_for: env.exec_wait, poll: env.poll, most: Duration::from_secs(COMMAND_S + 15) };
    let ran = match stdin.filter(|s| !s.is_empty()) {
        None => process(&tb, id, &exec_script(cmd, None), COMMAND_S, how)?,
        Some(bytes) => {
            let dir = scratch("exec");
            let made = process(&tb, id, &format!("mkdir -m 700 {dir}"), 15, how)?;
            if made.code != 0 {
                return Err(Fail::new(1, codes::BAD_STDIN, format!("stdin could not be passed to the sandbox: {}", String::from_utf8_lossy(&made.stderr).chars().take(300).collect::<String>().trim())));
            }
            let ran = crate::upload::upload(&DAYTONA, &tb.base, &tb.key, &format!("/{}/files/upload?path={}", segment(id), query(&format!("{dir}/in"))), &bytes, Duration::from_secs(60))
                .map_err(fail)
                .and_then(|()| process(&tb, id, &exec_script(cmd, Some(&dir)), COMMAND_S, how));
            let _ = process(&tb, id, &format!("rm -rf {dir}"), 15, how);
            ran?
        }
    };
    let mut stderr = ran.stderr;
    if ran.timed_out {
        stderr.extend_from_slice(format!("\npill-sandbox-daytona: the command ran past {COMMAND_S} s and was stopped\n").as_bytes());
    }
    Ok(Done::Passed { stdout: ran.stdout, stderr, exit: ran.code })
}

/// `sync`: the work folder packed in the sandbox, read back in pieces,
/// checked by its size, and unpacked under `to` alone; the pack removed
/// however it ends.
pub fn sync(d: &V2, env: &Env, id: &str, to: &Path) -> Result<Value, Fail> {
    let deadline = env.deadline(SYNC_WITHIN, "sync");
    let (_, sandbox) = d.locate(id, &deadline)?;
    let tb = toolbox(d, &sandbox)?;
    let how = Asking { retry_for: Duration::from_secs(10), poll: env.poll, most: Duration::from_secs(COMMAND_S + 15) };
    let file = scratch("sync");
    let fetched = fetch_with(&mut |script, timeout_s| process(&tb, id, script, timeout_s, how).map(Process::ran), &file);
    let _ = process(&tb, id, &format!("rm -f {file}"), 15, how);
    sync_unpack(fetched?, to)
}

/// `endpoint`: a port's private preview URL (`POST
/// /sandboxes/{id}/ports/{port}/preview-url`) with its token as
/// `X-Daytona-Preview-Token`, on stdout alone; every failure is scrubbed of
/// it. No token: not private, and no URL is printed.
pub fn endpoint(d: &V2, env: &Env, id: &str, port: u16) -> Result<Value, Fail> {
    let deadline = env.deadline(env.overall, "endpoint");
    let (api, _) = d.locate(id, &deadline).map_err(|f| crate::scrubbed(f, &[]))?;
    // A port made public already (by hand, or another tool): anyone with its
    // URL reaches it, so it is never handed out as private. Not exposed yet
    // (404), or a deployment with no such read (405): asked for privately.
    match api.call(Method::GET, &format!("/sandboxes/{}/ports/{port}", segment(id)), None, &[], deadline.request()?) {
        Ok(p) if p.get("public").and_then(Value::as_bool) == Some(true) => {
            return Err(Fail::new(1, codes::NOT_PRIVATE, format!("port {port} of Daytona's sandbox {id} is public: anyone with its preview URL reaches it; make it private before using it")));
        }
        Ok(_) => {}
        Err(err) if matches!(err.status(), Some(404 | 405)) => {}
        Err(err) => return Err(crate::scrubbed(fail(err), &[])),
    }
    let got = api.call(Method::POST, &format!("/sandboxes/{}/ports/{port}/preview-url", segment(id)), None, &[], deadline.request()?).map_err(|err| crate::scrubbed(fail(err), &[]))?;
    let token = got.get("token").and_then(Value::as_str).filter(|t| t.len() >= 8 && t.bytes().all(|b| b.is_ascii_graphic())).map(str::to_owned);
    let held: Vec<&str> = token.iter().map(String::as_str).collect();
    let raw = got.get("url").and_then(Value::as_str).unwrap_or("");
    let url = raw.split(['?', '#']).next().unwrap_or("");
    if !url.starts_with("https://") || url.len() <= "https://".len() || url.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return Err(crate::scrubbed(Fail::bad_answer(format!("Daytona gave no https:// preview URL for port {port} of {id}")), &held));
    }
    let Some(token) = token.as_deref() else {
        return Err(Fail::new(1, codes::NOT_PRIVATE, format!("Daytona gave port {port} of {id} no preview token: its preview is public; make it private before using it")));
    };
    let headers: BTreeMap<String, String> = [("X-Daytona-Preview-Token".to_owned(), token.to_owned()), ("X-Daytona-Skip-Preview-Warning".to_owned(), "true".to_owned())].into();
    let answer = EndpointAnswer { url: url.to_owned(), port: Some(port), public: false, headers, expires_at: None, lifetime: None };
    serde_json::to_value(answer).map_err(|err| crate::scrubbed(Fail::new(1, codes::INTERNAL, err.to_string()), &held))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cred() -> Credential {
        crate::credential("dtn_0123456789abcdef0123456789abcdef").unwrap()
    }

    #[test]
    fn regions_are_leaves_with_an_api_the_key_may_go_to() {
        let got = json!({ "regions": [
            { "id": "earth", "available": true },
            { "id": "us-east-ash-1", "available": true, "parent_region_ids": ["us-east", "us", "earth"], "api_base_url": "https://api.us-east.daytona.com/" },
            { "id": "us-east-bos-1", "available": true, "parent_region_ids": ["us-east", "us", "earth"], "api_base_url": "https://api.us-east.daytona.com" },
            { "id": "eu-central-fra-1", "available": true, "parent_region_ids": ["eu-central", "eu", "earth"], "api_base_url": "https://api.eu-central.daytona.com" },
            { "id": "evil", "api_base_url": "https://evil.example" },
            { "id": "plain", "api_base_url": "http://api.plain.daytona.com" }
        ] });
        let all = regions_in(&got, "https://api.daytona.com", None);
        let ids: Vec<&str> = all.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["us-east-ash-1", "us-east-bos-1", "eu-central-fra-1"], "never another host, never plain http beside https");
        assert_eq!(all[0].base, "https://api.us-east.daytona.com");
        let eu = regions_in(&got, "https://api.daytona.com", Some("eu"));
        assert_eq!(eu, [Region { id: "eu-central-fra-1".into(), base: "https://api.eu-central.daytona.com".into() }]);
        assert_eq!(regions_in(&got, "https://api.daytona.com", Some("eu-central")).len(), 1);
        assert_eq!(regions_in(&got, "https://api.daytona.com", Some("us-east-bos-1")).len(), 1);
        assert!(regions_in(&json!({}), "https://api.daytona.com", None).is_empty());
    }

    #[test]
    fn bodies_are_v2_s() {
        let opts = CreateOpts { project: Some("prj_1"), ttl_s: Some(3600), size: Some("large"), ..Default::default() };
        let body = linux_body("default", "thr_1", &opts, &cred(), "tag1");
        assert_eq!(
            body,
            json!({ "labels": { "pill": "1", "pill_thread": "thr_1", "pill_project": "prj_1", "pill_create": "tag1" }, "persistent": true, "idempotency_key": "tag1",
                "lifecycle_policy": { "idle_expiry_seconds": 3600, "on_idle_timeout": "stop" }, "cpu": 2.0, "cores_max": 2.0, "memory_mib": 8192, "memory_max_mib": 8192, "disk_mib": 10240 })
        );
        let bare = linux_body("default", "t", &CreateOpts::default(), &cred(), "x");
        for key in ["cpu", "cores_max", "memory_mib", "disk_mib", "image", "region_id"] {
            assert!(bare.get(key).is_none(), "{key}: {bare}");
        }
        assert_eq!(bare["lifecycle_policy"]["idle_expiry_seconds"], json!(86_400), "a day with no --ttl");
        let mac = CreateOpts { macos: true, ..Default::default() };
        let new = macos_body("default", "thr_1", &mac, &cred(), "tag2", Some("us-east-ash-1"), "new");
        assert_eq!((new["image"].clone(), new["reservation"].clone(), new["auto_renew"].clone(), new["region_id"].clone()), (json!("base-macos"), json!("new"), json!(false), json!("us-east-ash-1")));
        assert!(new.get("cores").is_none() && new.get("memory_mib").is_none());
        let reuse = macos_body("my-xcode-img", "thr_1", &CreateOpts { vcpu: Some(2), ram_gb: Some(2), ..mac.clone() }, &cred(), "t", None, "res_1");
        assert!(reuse.get("auto_renew").is_none(), "only a new lease says it");
        assert_eq!((reuse["image"].clone(), reuse["cores"].clone(), reuse["memory_mib"].clone()), (json!("my-xcode-img"), json!(4), json!(4096)), "raised to a Mac's least");
        let snap = Credential { snapshot: Some("img_mac".into()), ..cred() };
        assert_eq!(macos_image("pill-rust", &snap), "img_mac");
        for image in ["default", "macos", "pill-rust", "large", " DEFAULT "] {
            assert_eq!(macos_image(image, &cred()), MACOS_IMAGE, "{image}");
        }
    }

    #[test]
    fn a_reservation_with_room_is_used_and_the_cheapest_offer_otherwise() {
        let models = mac_models(&json!({ "mac_models": [
            { "id": "m4-10c-16g", "cores": 10, "memory_mib": 16384, "default_size": { "cores": 10, "memory_mib": 16384, "disk_mib": 81920 } },
            { "id": "m4-10c-24g", "cores": 10, "memory_mib": 24576, "default_size": { "cores": 5, "memory_mib": 12288, "disk_mib": 154624 } }
        ] }));
        let now = 1_800_000_000;
        let r = |status: &str, model: &str, used: Value| json!({ "id": "res_1", "status": status, "model": model, "region_id": "us-east-ash-1", "capacity": { "cores": 10, "memory_mib": 24576, "disk_mib": 343040 }, "resources_used": used, "slots_used": 1 });
        let half = json!({ "cores": 5, "memory_mib": 12288, "disk_mib": 154624 });
        let room = |id: &str, renews: bool| Some(Room { id: id.into(), region: Some("us-east-ash-1".into()), renews });
        assert_eq!(reservation_with_room(&r("active", "m4-10c-24g", half.clone()), &models, None, None, now), room("res_1", true), "auto_renew unsaid: renews");
        assert_eq!(reservation_with_room(&r("active", "m4-10c-24g", half.clone()), &models, Some(8), None, now), None, "8 cores do not fit in 5");
        assert_eq!(reservation_with_room(&r("expired", "m4-10c-24g", json!({})), &models, None, None, now), None);
        let full = json!({ "cores": 10, "memory_mib": 24576, "disk_mib": 309248 });
        assert_eq!(reservation_with_room(&r("active", "m4-10c-24g", full), &models, None, None, now), None);
        // Two sandboxes on its Mac already: never a third, whatever its numbers say.
        let mut two = r("active", "m4-10c-24g", json!({}));
        two["slots_used"] = json!(2);
        assert_eq!(reservation_with_room(&two, &models, Some(4), Some(4096), now), None);
        // One that does not renew: used while 15 minutes of its lease are left, never in its last ones.
        let ending = |left: i64| {
            let mut x = r("active", "m4-10c-24g", half.clone());
            x["auto_renew"] = json!(false);
            x["period_end"] = json!(now + left);
            x
        };
        assert_eq!(reservation_with_room(&ending(3600), &models, None, None, now), room("res_1", false));
        assert_eq!(reservation_with_room(&ending(899), &models, None, None, now), None);
        assert_eq!(reservation_with_room(&ending(-60), &models, None, None, now), None);
        // A model it does not know: only an empty Mac.
        let unknown = json!({ "id": "res_2", "status": "active", "model": "m9", "capacity": { "cores": 10 }, "slots_used": 0 });
        assert!(reservation_with_room(&unknown, &models, None, None, now).is_some());
        assert!(reservation_with_room(&json!({ "status": "active", "id": "x", "model": null, "capacity": {} }), &models, None, None, now).is_none());
        let catalog = json!({ "regions": [
            { "id": "us-east-ash-1", "models": [{ "model": "m4-10c-16g", "available": 0, "price": { "period_cents": 3239 } }, { "model": "m4-10c-24g", "available": 2, "price": { "period_cents": 3550 } }] },
            { "id": "us-east-bos-1", "models": [{ "model": "m4pro-12c-24g", "available": 1, "price": { "period_cents": 6008 } }, { "model": "m4-10c-16g", "available": 1, "price": null }] }
        ] });
        let any = |_: &str| true;
        assert_eq!(cheapest_offer(&catalog, &models, &any, None, None), Some((3550, "us-east-ash-1".into(), "m4-10c-24g".into())));
        assert_eq!(cheapest_offer(&catalog, &models, &|r: &str| in_target(r, Some("us-east-bos-1"), &[]), None, None), Some((6008, "us-east-bos-1".into(), "m4pro-12c-24g".into())), "an unknown model may fit");
        assert_eq!(cheapest_offer(&catalog, &models, &any, None, Some(32768)), Some((6008, "us-east-bos-1".into(), "m4pro-12c-24g".into())), "24 GiB holds no 32");
        assert_eq!(cheapest_offer(&json!({ "regions": [] }), &models, &any, None, None), None);
        // A target read through `/regions` (its parents there): `us` or `earth` holds Boston; no regions: by name.
        let bos = [Region { id: "us-east-bos-1".into(), base: "https://api.us-east.daytona.com".into() }];
        assert_eq!(cheapest_offer(&catalog, &models, &|r: &str| in_target(r, Some("earth"), &bos), None, None).map(|o| o.1), Some("us-east-bos-1".into()));
        assert!(in_target("eu-central-fra-1", Some("eu"), &[]) && !in_target("us-east-ash-1", Some("eu"), &[]) && in_target("x", None, &bos));
    }

    /// `GET /mac-catalog` as Daytona's US West answers it: each offer's
    /// model inline, as an object, its numbers there when `/mac-models` is
    /// silent; and the string shape still read.
    #[test]
    fn a_catalog_s_inline_model_is_read() {
        let live = json!({ "regions": [{ "id": "us-west-sjc-1", "models": [
            { "model": { "id": "m4pro-12c-48g", "cores": 12, "memory_mib": 49152, "default_size": { "cores": 6, "memory_mib": 24576, "disk_mib": 104448 } }, "available": 17, "price": { "period_cents": 6941 } },
            { "model": { "id": "m4-10c-16g", "cores": 10, "memory_mib": 16384, "default_size": { "cores": 10, "memory_mib": 16384, "disk_mib": 81920 } }, "available": 0, "price": { "period_cents": 3239 } },
            { "model": { "cores": 99 }, "available": 5, "price": { "period_cents": 1 } },
            { "model": 7, "available": 5, "price": { "period_cents": 1 } }
        ] }] });
        let none = BTreeMap::new();
        let any = |_: &str| true;
        assert_eq!(cheapest_offer(&live, &none, &any, None, None), Some((6941, "us-west-sjc-1".into(), "m4pro-12c-48g".into())), "an object model by its id; none without one");
        assert_eq!(cheapest_offer(&live, &none, &any, Some(12), Some(49152)), Some((6941, "us-west-sjc-1".into(), "m4pro-12c-48g".into())));
        assert_eq!(cheapest_offer(&live, &none, &any, Some(16), None), None, "its inline 12 cores hold no 16");
        assert_eq!(cheapest_offer(&live, &none, &any, None, Some(65536)), None, "its inline 48 GiB holds no 64");
        // `/mac-models` read: it is what decides, before the inline numbers.
        let listed = mac_models(&json!({ "mac_models": [{ "id": "m4pro-12c-48g", "cores": 16, "memory_mib": 49152 }] }));
        assert_eq!(cheapest_offer(&live, &listed, &any, Some(16), None).map(|o| o.2), Some("m4pro-12c-48g".into()));
        let read = offered_model(&live["regions"][0]["models"][0]).unwrap();
        assert_eq!(read, ("m4pro-12c-48g", Some(MacModel { cores: 12, memory_mib: 49152, default_cores: 6, default_memory_mib: 24576, default_disk_mib: 104448 })));
        assert_eq!(offered_model(&json!({ "model": "m4-10c-24g" })), Some(("m4-10c-24g", None)));
        assert_eq!(offered_model(&json!({ "available": 1 })), None);
    }

    #[test]
    fn processes_logs_come_back_apart_and_byte_for_byte() {
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        let page = json!({ "frames": [
            { "channel": "stdout", "data": b64(b"\x00\xffout"), "cursor": "c1" },
            { "channel": "setup", "data": b64(b"ignored"), "cursor": "c2" },
            { "channel": "stderr", "data": b64(b"err\x80"), "cursor": "c3" }
        ], "eof": false, "nextCursor": "c4" });
        let mut o = Output::default();
        assert!(!take_logs(&page, &mut o).unwrap());
        assert_eq!((o.out.as_slice(), o.err.as_slice(), o.cursor.as_deref()), (&b"\x00\xffout"[..], &b"err\x80"[..], Some("c4")));
        assert!(take_logs(&json!({ "frames": [], "eof": true }), &mut o).unwrap());
        assert!(take_logs(&json!({ "frames": [{ "channel": "stdout", "data": "!!" }] }), &mut o).is_err());
        // A macOS v2 daemon's frames: URL-safe base64 without its padding.
        let mut mac = Output::default();
        let page = json!({ "frames": [{ "channel": "stdout", "data": "aGlfbWFjCg" }, { "channel": "stderr", "data": "-__-" }], "eof": true });
        assert!(take_logs(&page, &mut mac).unwrap());
        assert_eq!((mac.out.as_slice(), mac.err.as_slice()), (&b"hi_mac\n"[..], &[0xfb, 0xff, 0xfe][..]));
        // A stream at its most keeps nothing past it, a smaller later piece neither (no gap).
        let mut full = Output { out: vec![b'x'; LOG_MOST - 2], ..Default::default() };
        take_logs(&json!({ "frames": [{ "channel": "stdout", "data": b64(b"toolong") }, { "channel": "stdout", "data": b64(b"ab") }, { "channel": "stderr", "data": b64(b"e") }] }), &mut full).unwrap();
        assert_eq!((full.out.len(), full.capped, full.err.as_slice()), (LOG_MOST - 2, [true, false], &b"e"[..]));
    }

    #[test]
    fn log_frames_decode_in_either_alphabet_padded_or_not() {
        // URL-safe, unpadded (a macOS v2 daemon's).
        assert_eq!(decode_log_base64("aGlfbWFjCg").unwrap(), b"hi_mac\n");
        assert_eq!(decode_log_base64("-__-").unwrap(), [0xfb, 0xff, 0xfe]);
        assert_eq!(decode_log_base64("_w").unwrap(), [0xff]);
        // Standard, unpadded and padded.
        assert_eq!(decode_log_base64("aGlfbWFjCg==").unwrap(), b"hi_mac\n");
        assert_eq!(decode_log_base64("/w").unwrap(), [0xff]);
        assert_eq!(decode_log_base64("/w==").unwrap(), [0xff]);
        assert_eq!(decode_log_base64("+//+").unwrap(), [0xfb, 0xff, 0xfe]);
        assert_eq!(decode_log_base64("").unwrap(), b"");
        // Not base64, or the two alphabets mixed: refused.
        for bad in ["!!", "a", "aGk=x", "+_", "-/", "aGlf bWFj"] {
            assert!(decode_log_base64(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn states_list_items_and_refusals_are_the_spec_s() {
        for (s, want) in [("running", "running"), ("queued", "starting"), ("booting", "starting"), ("stopped", "stopped"), ("paused", "stopped"), ("failed", "stopped")] {
            assert_eq!(spec_state(&json!({ "status": s })), want, "{s}");
        }
        assert!(is_gone(&json!({ "status": "deleting" })) && !is_gone(&json!({ "status": "stopped" })));
        let mac = json!({ "id": "sb1", "class": "macos", "cpu": 5.0, "memory_mib": 12288, "created_at": "1970-01-01T00:00:10Z", "labels": { "pill": "1", "pill_thread": "thr_1" }, "status": "running" });
        assert_eq!(list_item(&mac, 20).unwrap(), json!({ "id": "sb1", "up_s": 10, "thread": "thr_1", "vcpu": 5, "mem_gb": 12 }));
        let linux = json!({ "id": "sb2", "class": "linux", "cpu": 0.5, "memory_mib": 1024, "labels": {} });
        assert_eq!(list_item(&linux, 0).unwrap(), json!({ "id": "sb2", "vcpu": 1, "mem_gb": 1 }));
        assert!(active(&mac) && !active(&json!({ "status": "running", "labels": {} })));
        let err = |status: u16, code: &str| ApiError::Status { provider: &DAYTONA, status, code: code.into(), message: "m".into(), body: Value::Null };
        assert_eq!(fail(err(403, "FEATURE_NOT_ENABLED")).code, "unsupported");
        assert_eq!(fail(err(402, "INSUFFICIENT_BALANCE")).code, "payment_required");
        assert_eq!(fail(err(409, "NO_MAC_AVAILABLE")).code, "capacity_exhausted");
        assert_eq!(fail(err(409, "CONFLICT")).code, "http_409");
        assert_eq!(fail(err(410, "GONE")).code, "not_found");
        assert!(fail(err(403, "FEATURE_NOT_ENABLED")).message.contains("turned on by Daytona"));
    }
}
