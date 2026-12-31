//! `pill-sandbox-boxd` run as pill runs it, against a stand-in boxd: its
//! console's key exchange and its gRPC-Web API, machines in each of the
//! nine states, routes, and `Exec`.

use base64::Engine;
use pill_sandbox_boxd::grpc::frame;
use pill_sandbox_boxd::proto::{fields, Field, Msg};
use pill_sandbox_sdk::testing::{conformance, Fault, MockApi, Plugin, Reply, Seen};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_pill-sandbox-boxd");
const KEY: &str = "bxd_test_key_0a1b2c3d4e5f";
const JWT: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ1In0.s1gn4tur3";
const SERVICE: &str = "/boxd.api.v1.BoxdApi/";
/// A JWT boxd no longer takes (revoked, or its signing key turned).
const STALE_JWT: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJvbGQifQ.st4l3s1gn";

/// The plugin as pill runs it, its JWT kept in a folder of its own.
fn isolated() -> Plugin {
    plugin_kept_in(&scratch("jwt"))
}

fn plugin_kept_in(dir: &std::path::Path) -> Plugin {
    Plugin::new(BIN).env("PILL_SANDBOX_BOXD_JWT_DIR", dir.to_str().unwrap())
}

const IN_WORK: &str = "mkdir -p \"${HOME:-/root}/work\" && cd \"${HOME:-/root}/work\" && ";

/// The request's messages, each frame's payload.
fn messages(raw: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 5 <= raw.len() {
        assert_eq!(raw[at], 0, "an uncompressed message frame");
        let len = u32::from_be_bytes([raw[at + 1], raw[at + 2], raw[at + 3], raw[at + 4]]) as usize;
        out.push(raw[at + 5..at + 5 + len].to_vec());
        at += 5 + len;
    }
    assert_eq!(at, raw.len(), "whole frames");
    out
}

fn text(msg: &[u8], n: u32) -> Option<String> {
    fields(msg).unwrap().into_iter().find(|(f, _)| *f == n).and_then(|(_, v)| match v {
        Field::Bytes(b) => Some(String::from_utf8(b.to_vec()).unwrap()),
        _ => None,
    })
}

fn number(msg: &[u8], n: u32) -> Option<u64> {
    fields(msg).unwrap().into_iter().find(|(f, _)| *f == n).and_then(|(_, v)| match v {
        Field::Varint(x) => Some(x),
        _ => None,
    })
}

fn raw(msg: &[u8], n: u32) -> Vec<Vec<u8>> {
    fields(msg).unwrap().into_iter().filter(|(f, _)| *f == n).filter_map(|(_, v)| if let Field::Bytes(b) = v { Some(b.to_vec()) } else { None }).collect()
}

/// A gRPC-Web answer: its messages, then its status in a trailer frame.
fn grpc(msgs: &[Vec<u8>], code: u32, message: &str) -> Reply {
    let mut body: Vec<u8> = msgs.iter().flat_map(|m| frame(m)).collect();
    let t = format!("grpc-status: {code}\r\ngrpc-message: {message}\r\n");
    body.push(0x80);
    body.extend((t.len() as u32).to_be_bytes());
    body.extend(t.as_bytes());
    Reply { status: 200, body, fault: None, content_type: None }
}

fn ok(msg: Msg) -> Reply {
    grpc(&[msg.finish()], 0, "")
}

#[derive(Clone)]
struct Machine {
    status: String,
    name: String,
    labels: BTreeMap<String, String>,
    /// What a look after a wake shows, if not `running`.
    after_wake: Option<String>,
}

#[derive(Default)]
struct World {
    vms: BTreeMap<String, Machine>,
    /// Each route: name, machine, port.
    routes: Vec<(String, String, u32)>,
    /// Each gRPC call: method and its messages.
    calls: Vec<(String, Vec<Vec<u8>>)>,
    /// What a made machine becomes once looked at.
    made_becomes: String,
    /// The first `CreateVm` makes its machine and its answer is lost.
    lose_first_create: bool,
    /// Every `CreateVm`'s answer is lost, the machine made by the first.
    lose_creates: bool,
    /// `GetVm` of the made machine, by id or name, is refused
    /// (`permission_denied`).
    deny_new: bool,
    /// `DestroyVm` is refused (`permission_denied`).
    deny_destroy: bool,
    /// How many `Exec`s are refused `unavailable` first.
    exec_unavailable: u32,
    /// How many key exchanges are answered 429 first.
    exchange_limited: u32,
    /// Key exchanges asked.
    exchanges: u32,
    /// Every authorized RPC is refused with its `authorization` said back.
    echo: bool,
    /// `Exec` streams one message of output, then is refused `unauthenticated`.
    exec_unauth_after_output: bool,
    /// Every RPC is refused `unauthenticated`, whatever its token.
    unauth_all: bool,
}

fn machine(status: &str, name: &str) -> Machine {
    Machine { status: status.into(), name: name.into(), labels: BTreeMap::from([("pill".into(), "1".into()), ("pill.thread".into(), format!("thr_{name}"))]), after_wake: None }
}

fn world() -> Arc<Mutex<World>> {
    let mut w = World { made_becomes: "running".into(), ..World::default() };
    for (id, status) in [("vm_run", "running"), ("vm_sus", "suspended"), ("vm_hib", "hibernated"), ("vm_stp", "stopped"), ("vm_fail", "failed"), ("vm_mig", "migrating"), ("vm_pend", "pending"), ("vm_dead", "destroyed")] {
        w.vms.insert(id.into(), machine(status, &id.replace("vm_", "box-")));
    }
    let mut flaky = machine("hibernated", "box-flaky");
    flaky.after_wake = Some("stopped".into());
    w.vms.insert("vm_flaky".into(), flaky);
    Arc::new(Mutex::new(w))
}

fn vm_msg(id: &str, m: &Machine) -> Msg {
    let mut msg = Msg::new().string(1, id).string(2, &m.name).string(5, &m.status).string(12, "boxd.test").uint(15, 2).uint(16, 8 << 30).uint(17, 1_000);
    for (k, v) in &m.labels {
        msg = msg.entry(34, k, v);
    }
    msg
}

/// The stand-in boxd.
fn boxd(world: Arc<Mutex<World>>) -> impl Fn(&Seen) -> Reply + Send + Sync + 'static {
    move |req: &Seen| {
        if req.path() == "/api/v1/auth/token" {
            let mut w = world.lock().unwrap();
            w.exchanges += 1;
            if w.exchange_limited > 0 {
                w.exchange_limited -= 1;
                return Reply::json(429, json!({ "error": "token exchange rate limit exceeded" }));
            }
            return if req.body["api_key"] == KEY { Reply::json(200, json!({ "token": JWT, "expires_at": 4_000_000_000u64 })) } else { Reply::json(401, json!({ "error": "invalid api key" })) };
        }
        let Some(method) = req.path().strip_prefix(SERVICE) else {
            return Reply::json(404, json!({ "error": "no route" }));
        };
        if req.header("authorization") != Some(format!("Bearer {JWT}").as_str()) || world.lock().unwrap().unauth_all {
            if let Some(method) = req.path().strip_prefix(SERVICE) {
                world.lock().unwrap().calls.push((method.to_owned(), Vec::new()));
            }
            return grpc(&[], 16, "invalid%20token");
        }
        if world.lock().unwrap().echo {
            let auth = req.header("authorization").unwrap_or_default().replace(' ', "%20");
            return grpc(&[], 3, &format!("you%20sent%20{auth}"));
        }
        let msgs = messages(&req.raw_body);
        let first = msgs.first().cloned().unwrap_or_default();
        let mut w = world.lock().unwrap();
        w.calls.push((method.to_owned(), msgs.clone()));
        let id = text(&first, 1).unwrap_or_default();
        let not_found = || grpc(&[], 5, "machine%20not%20found");
        let refused = |why: &str| grpc(&[], 9, why);
        match method {
            "CreateVm" => {
                let name = text(&first, 1).unwrap();
                let labels: BTreeMap<String, String> = raw(&first, 14).iter().map(|e| (text(e, 1).unwrap(), text(e, 2).unwrap_or_default())).collect();
                if w.lose_creates && w.vms.contains_key("vm_new") {
                    return Reply::fault(Fault::Close);
                }
                if w.vms.values().any(|m| m.name == name) {
                    return grpc(&[], 6, "name%20taken");
                }
                w.vms.insert("vm_new".into(), Machine { status: "starting".into(), name: name.clone(), labels, after_wake: None });
                if std::mem::take(&mut w.lose_first_create) || w.lose_creates {
                    return Reply::fault(Fault::Close);
                }
                ok(Msg::new().string(1, "vm_new").string(2, &name).string(6, "starting"))
            }
            "GetVm" => {
                let becomes = w.made_becomes.clone();
                // A machine by its id, or by its name.
                let id = if w.vms.contains_key(&id) { id } else { w.vms.iter().find(|(_, m)| m.name == id).map(|(k, _)| k.clone()).unwrap_or(id) };
                if id == "vm_new" && w.deny_new {
                    return grpc(&[], 7, "not%20yours");
                }
                let Some(m) = w.vms.get_mut(&id) else { return not_found() };
                let shown = vm_msg(&id, m);
                if id == "vm_new" || m.status == "starting" {
                    m.status = if id == "vm_new" { becomes } else { "running".into() };
                }
                ok(shown)
            }
            "ListVms" => {
                let selector = raw(&first, 3);
                assert_eq!(selector, [b"pill".to_vec()], "Pill's machines alone");
                let all = w.vms.iter().fold(Msg::new(), |acc, (id, m)| acc.message(1, vm_msg(id, m)));
                ok(all)
            }
            "DestroyVm" if w.deny_destroy => grpc(&[], 7, "not%20now"),
            "DestroyVm" => match w.vms.remove(&id).or_else(|| w.vms.iter().find(|(_, m)| m.name == id).map(|(k, _)| k.clone()).and_then(|k| w.vms.remove(&k))) {
                Some(_) => ok(Msg::new()),
                None => not_found(),
            },
            "SuspendVm" | "ResumeVm" | "WakeVm" | "StartVm" | "StopVm" => {
                if id == "vm_quota" {
                    return grpc(&[], 9, "over%20quota");
                }
                let Some(m) = w.vms.get_mut(&id) else { return not_found() };
                let (from, to) = match method {
                    "SuspendVm" => ("running", "suspended"),
                    "ResumeVm" => ("suspended", "running"),
                    "WakeVm" => ("hibernated", "running"),
                    "StopVm" => ("running", "stopped"),
                    _ => ("stopped", "starting"),
                };
                if m.status != from {
                    return refused(&format!("machine%20is%20{}", m.status));
                }
                m.status = m.after_wake.clone().filter(|_| !matches!(method, "SuspendVm" | "StopVm")).unwrap_or_else(|| to.into());
                ok(Msg::new())
            }
            "Exec" => {
                let line = text(&first, 4).unwrap();
                let vm = text(&first, 5).unwrap();
                if !w.vms.contains_key(&vm) {
                    return not_found();
                }
                if w.exec_unavailable > 0 {
                    w.exec_unavailable -= 1;
                    return grpc(&[], 14, "agent%20not%20ready");
                }
                if w.exec_unauth_after_output {
                    return grpc(&[Msg::new().bytes(1, b"ran\n").boolean(10, false).finish()], 16, "token%20expired");
                }
                let stdin: Vec<u8> = msgs[1..].iter().flat_map(|m| {
                    assert_eq!(number(m, 2), Some(1), "a stdin chunk");
                    raw(m, 1).concat()
                }).collect();
                let out = |data: &[u8], err: bool| Msg::new().bytes(1, data).boolean(10, err).finish();
                if line.contains("too-long") {
                    return grpc(&[out(b"so far\n", false)], 4, "deadline%20exceeded");
                }
                if line.contains("tar -C") {
                    return grpc(&[out(packed().as_bytes(), false), Msg::new().finish()], 0, "");
                }
                let code: u64 = if line.contains("exit-3") { 3 } else { 0 };
                let echoed = if stdin.is_empty() { b"hello\n".to_vec() } else { stdin };
                grpc(&[out(&echoed, false), out(b"warn\n", true), Msg::new().uint(6, code).finish()], 0, "")
            }
            "ListProxies" => {
                let vm = text(&first, 2).unwrap();
                let name = w.vms.get(&vm).map(|m| m.name.clone()).unwrap_or_default();
                let routes = w.routes.iter().filter(|r| r.1 == vm).fold(Msg::new(), |acc, (n, _, p)| acc.message(1, Msg::new().string(1, n).string(2, &name).string(3, &format!("{n}.{name}.boxd.test")).uint(4, u64::from(*p))));
                ok(routes)
            }
            "CreateProxy" => {
                let (name, port, vm) = (text(&first, 1).unwrap(), number(&first, 3).unwrap() as u32, text(&first, 4).unwrap());
                w.routes.push((name.clone(), vm, port));
                ok(Msg::new().string(1, &name).uint(4, u64::from(port)))
            }
            "SetProxyPort" => {
                let (name, port, vm) = (text(&first, 1).unwrap(), text(&first, 3).unwrap().parse::<u32>().unwrap(), text(&first, 4).unwrap());
                for r in w.routes.iter_mut().filter(|r| r.0 == name && r.1 == vm) {
                    r.2 = port;
                }
                ok(Msg::new())
            }
            _ => grpc(&[], 12, "unimplemented"),
        }
    }
}

/// The work tree's tar, gzipped and base64'd: one file, `a.txt`.
fn packed() -> String {
    let data = b"hello from boxd\n";
    let mut h = [0u8; 512];
    h[..5].copy_from_slice(b"a.txt");
    h[100..107].copy_from_slice(b"0000644");
    h[108..115].copy_from_slice(b"0000000");
    h[116..123].copy_from_slice(b"0000000");
    h[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
    h[136..147].copy_from_slice(b"00000000000");
    h[156] = b'0';
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    let mut tar = h.to_vec();
    tar.extend_from_slice(data);
    tar.resize(tar.len() + (512 - data.len() % 512) % 512 + 1024, 0);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    base64::engine::general_purpose::STANDARD.encode(gz.finish().unwrap())
}

struct Fixture {
    mock: MockApi,
    world: Arc<Mutex<World>>,
    plugin: Plugin,
    /// Where its plugin keeps the JWT between calls.
    jwt_dir: PathBuf,
}

fn fixture() -> Fixture {
    let world = world();
    let mock = MockApi::start(boxd(world.clone()));
    let jwt_dir = scratch("jwt");
    let plugin = plugin_kept_in(&jwt_dir).env("BOXD_URL", &mock.url).env("PILL_SANDBOX_BOXD_POLL_MS", "20").secret("BOXD_API_KEY", KEY).never_print(JWT).never_print(STALE_JWT);
    Fixture { mock, world, plugin, jwt_dir }
}

/// The JWT cache files in `dir`.
fn kept(dir: &std::path::Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with("pill-boxd-jwt-")).collect()
}

fn calls(f: &Fixture) -> Vec<String> {
    f.world.lock().unwrap().calls.iter().map(|(m, _)| m.clone()).collect()
}

fn scratch(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("pill-sandbox-boxd-{name}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn describe_answers_without_a_key_or_the_network() {
    let f = fixture();
    let out = isolated().env("BOXD_URL", &f.mock.url).run(&["describe"]);
    assert_eq!((out.code, out.json["name"].as_str(), out.json["secrets"].clone()), (0, Some("boxd"), json!(["BOXD_API_KEY"])), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(2) && f.mock.seen().is_empty());
}

#[test]
fn the_key_is_exchanged_for_a_jwt_and_only_the_jwt_reaches_the_api() {
    let f = fixture();
    let out = f.plugin.run(&["status", "--", "vm_run"]);
    assert_eq!(out.json, json!({ "id": "vm_run", "state": "running" }), "{}", out.stdout);
    let seen = f.mock.seen();
    assert_eq!((seen[0].method.as_str(), seen[0].path(), &seen[0].body), ("POST", "/api/v1/auth/token", &json!({ "api_key": KEY })));
    let call = &seen[1];
    assert_eq!(call.path(), "/boxd.api.v1.BoxdApi/GetVm");
    assert_eq!(call.header("authorization"), Some(format!("Bearer {JWT}").as_str()));
    assert_eq!((call.header("content-type"), call.header("x-grpc-web")), (Some("application/grpc-web+proto"), Some("1")));
    assert!(call.header("grpc-timeout").is_some_and(|t| t.ends_with('m')));
    // GetVmRequest { vm_id = 1 }, framed: byte for byte.
    assert_eq!(call.raw_body, [&[0, 0, 0, 0, 8][..], &[0x0A, 6], b"vm_run"].concat());
    for req in &seen[1..] {
        assert!(!format!("{:?}", req.headers).contains(KEY) && !String::from_utf8_lossy(&req.raw_body).contains(KEY), "the key never reaches the API");
    }
}

#[test]
fn every_state_is_told_as_the_spec_s() {
    let f = fixture();
    for (id, state) in [("vm_run", "running"), ("vm_sus", "stopped"), ("vm_hib", "stopped"), ("vm_stp", "stopped"), ("vm_fail", "stopped"), ("vm_mig", "starting"), ("vm_pend", "starting")] {
        assert_eq!(f.plugin.run(&["status", "--", id]).json["state"], state, "{id}");
    }
    let out = f.plugin.run(&["status", "--", "vm_gone"]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_found")));
    // Destroyed but still listed: gone, never `stopped`.
    let out = f.plugin.run(&["status", "--", "vm_dead"]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_found")), "{}", out.stdout);
}

#[test]
fn resume_wakes_each_sleep_its_own_way() {
    let f = fixture();
    for (id, rpc) in [("vm_sus", "ResumeVm"), ("vm_hib", "WakeVm"), ("vm_stp", "StartVm")] {
        f.world.lock().unwrap().calls.clear();
        let out = f.plugin.run(&["resume", "--", id]);
        assert_eq!(out.json, json!({ "id": id, "state": "running" }), "{id}: {}", out.stdout);
        let asked: Vec<String> = calls(&f).into_iter().filter(|m| m != "GetVm").collect();
        assert_eq!(asked, [rpc], "{id}");
    }
    // Running already: nothing woken.
    f.world.lock().unwrap().calls.clear();
    assert_eq!(f.plugin.run(&["resume", "--", "vm_run"]).json["state"], "running");
    assert_eq!(calls(&f), ["GetVm"]);
}

#[test]
fn a_machine_that_fails_falls_back_or_is_gone_is_told_so() {
    let f = fixture();
    let out = f.plugin.run(&["resume", "--", "vm_fail"]);
    assert_eq!(out.error_code(), Some("resume_failed"), "{}", out.stdout);
    let out = f.plugin.run(&["resume", "--", "vm_flaky"]);
    assert_eq!(out.error_code(), Some("resume_failed"), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("stopped"));
    assert_eq!(f.plugin.run(&["resume", "--", "vm_gone"]).error_code(), Some("not_found"));
    // Still on its way up when the call's time is up: `starting`.
    let out = f.plugin.run_with(&["resume", "--", "vm_pend"], None, &[("PILL_SANDBOX_BOXD_RESUME_WAIT_MS", "600")]);
    assert_eq!(out.json, json!({ "id": "vm_pend", "state": "starting" }), "{}", out.stdout);
}

#[test]
fn stop_suspends_kill_stops_and_destroy_destroys() {
    let f = fixture();
    assert_eq!(f.plugin.run(&["stop", "--", "vm_run"]).json, json!({ "id": "vm_run", "state": "stopped" }));
    assert_eq!(f.world.lock().unwrap().vms["vm_run"].status, "suspended");
    // Asleep already, another way: stopped.
    assert_eq!(f.plugin.run(&["stop", "--", "vm_hib"]).json["state"], "stopped");
    assert_eq!(f.plugin.run(&["stop", "--", "vm_gone"]).error_code(), Some("not_found"));
    // Starting: refused, and told so.
    assert_eq!(f.plugin.run(&["stop", "--", "vm_pend"]).error_code(), Some("failed_precondition"));
    // Asleep already: `kill` is done, and the machine is kept.
    assert_eq!(f.plugin.run(&["kill", "--", "vm_sus"]).json, json!({ "id": "vm_sus", "state": "stopped" }));
    assert_eq!(f.world.lock().unwrap().vms["vm_sus"].status, "suspended");
    assert_eq!(f.plugin.run(&["destroy", "--", "vm_stp"]).json, json!({ "id": "vm_stp", "state": "destroyed" }));
    assert_eq!(f.plugin.run(&["destroy", "--", "vm_stp"]).json, json!({ "id": "vm_stp", "state": "destroyed" }), "idempotent");
    assert!(!f.world.lock().unwrap().vms.contains_key("vm_stp"));
    assert!(f.world.lock().unwrap().vms.contains_key("vm_sus"), "kill never destroys");
}

#[test]
fn kill_stops_never_destroys_and_resume_starts_it_again() {
    let f = fixture();
    // Running: `StopVm`, never `DestroyVm`; it is kept, stopped.
    assert_eq!(f.plugin.run(&["kill", "--", "vm_run"]).json, json!({ "id": "vm_run", "state": "stopped" }));
    assert_eq!(f.world.lock().unwrap().vms["vm_run"].status, "stopped");
    let asked = calls(&f);
    assert!(asked.contains(&"StopVm".to_owned()) && !asked.contains(&"DestroyVm".to_owned()), "{asked:?}");
    // The status after: stopped, not gone.
    assert_eq!(f.plugin.run(&["status", "--", "vm_run"]).json, json!({ "id": "vm_run", "state": "stopped" }));
    // `resume` wakes it with `StartVm`.
    f.world.lock().unwrap().calls.clear();
    let out = f.plugin.run(&["resume", "--", "vm_run"]);
    assert_eq!(out.json, json!({ "id": "vm_run", "state": "running" }), "{}", out.stdout);
    assert!(calls(&f).contains(&"StartVm".to_owned()), "{:?}", calls(&f));
    // Gone: `not_found`; on its way up: refused, and told so.
    assert_eq!(f.plugin.run(&["kill", "--", "vm_gone"]).error_code(), Some("not_found"));
    assert_eq!(f.plugin.run(&["kill", "--", "vm_pend"]).error_code(), Some("failed_precondition"));
}

#[test]
fn create_makes_an_isolated_labelled_machine_and_its_work_folder() {
    let f = fixture();
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "thr_1", "--project", "web", "--ttl", "7200", "--size", "medium", "--isolated"]);
    assert_eq!(out.json, json!({ "id": "vm_new", "state": "running", "image": "medium" }), "{}", out.stdout);
    let w = f.world.lock().unwrap();
    let (_, msgs) = w.calls.iter().find(|(m, _)| m == "CreateVm").unwrap();
    let req = &msgs[0];
    assert!(text(req, 1).unwrap().starts_with("pill-"));
    assert_eq!(number(req, 12), Some(1), "isolated");
    assert_eq!(number(req, 16), Some(7200), "deleted after its time");
    let config = &raw(req, 8)[0];
    assert_eq!((number(config, 1), number(config, 2)), (Some(4), Some(16 << 30)));
    assert_eq!(w.vms["vm_new"].labels, BTreeMap::from([("pill".into(), "1".into()), ("pill.project".into(), "web".into()), ("pill.thread".into(), "thr_1".into())]));
    let (_, exec) = w.calls.iter().find(|(m, _)| m == "Exec").unwrap();
    assert_eq!((text(&exec[0], 4).as_deref(), text(&exec[0], 5).as_deref()), (Some("mkdir -p \"${HOME:-/root}/work\""), Some("vm_new")));
    drop(w);
    // No size and no time: the org's default size, no timer.
    f.world.lock().unwrap().calls.clear();
    let out = f.plugin.run(&["create", "--image", "pill-rust", "--thread", "t"]);
    assert_eq!(out.json["image"], "default");
    let w = f.world.lock().unwrap();
    let req = &w.calls.iter().find(|(m, _)| m == "CreateVm").unwrap().1[0];
    assert!(raw(req, 8).is_empty() && number(req, 16).is_none());
}

#[test]
fn a_machine_that_does_not_start_is_destroyed() {
    let f = fixture();
    f.world.lock().unwrap().made_becomes = "failed".into();
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("create_failed"), "{}", out.stdout);
    assert!(calls(&f).contains(&"DestroyVm".to_owned()));
    assert!(!f.world.lock().unwrap().vms.contains_key("vm_new"));
}

#[test]
fn exec_passes_output_stdin_and_the_exit_code_on() {
    let f = fixture();
    let out = f.plugin.run(&["exec", "--", "vm_run", "sh", "-c", "exit-3"]);
    assert_eq!((out.code, out.stdout.as_str(), out.stderr.as_str()), (3, "hello\n", "warn\n"));
    let input: Vec<u8> = (0..300 * 1024).map(|i| (i % 253) as u8).collect();
    let out = f.plugin.run_with(&["exec", "--", "vm_run", "cat"], Some(&input), &[]);
    assert_eq!(out.code, 0);
    let w = f.world.lock().unwrap();
    let (_, msgs) = w.calls.iter().rev().find(|(m, _)| m == "Exec").unwrap();
    assert_eq!(text(&msgs[0], 4).unwrap(), format!("{IN_WORK}cat"));
    // Two stdin chunks after the first, in order, all of it.
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[1..].iter().flat_map(|m| raw(m, 1).concat()).collect::<Vec<u8>>(), input);
}

#[test]
fn a_command_past_its_time_keeps_what_it_printed() {
    let f = fixture();
    let out = f.plugin.run(&["exec", "--", "vm_run", "too-long"]);
    assert_eq!((out.code, out.stdout.as_str()), (124, "so far\n"), "{}", out.stderr);
    assert!(out.stderr.contains("ran past"));
    // boxd never answers: the plugin's own budget.
    let mock = MockApi::start(|req| if req.path() == "/api/v1/auth/token" { Reply::json(200, json!({ "token": JWT })) } else { Reply::fault(Fault::Stall(Duration::from_secs(10))) });
    let plugin = isolated().env("BOXD_URL", &mock.url).secret("BOXD_API_KEY", KEY).never_print(JWT);
    let out = plugin.run_with(&["exec", "--", "vm_run", "sleep", "99"], None, &[("PILL_SANDBOX_BOXD_COMMAND_MS", "800")]);
    assert_eq!(out.code, 124, "{}", out.stdout);
    assert!(out.took < Duration::from_secs(5));
}

#[test]
fn grpc_refusals_and_broken_answers_are_json_errors() {
    let cases: Vec<(Reply, &str)> = vec![
        (grpc(&[], 16, "token%20expired"), "unauthorized"),
        (grpc(&[], 7, "not%20yours"), "unauthorized"),
        (grpc(&[], 5, "gone"), "not_found"),
        (grpc(&[], 8, "slow%20down"), "rate_limited"),
        (grpc(&[], 14, "down"), "unavailable"),
        // Not gRPC at all (a web page, a proxy, the wrong port): never a
        // machine told gone or a key told bad by an HTTP status.
        (Reply::error(401, "unauthenticated", "proxy says no"), "network"),
        (Reply::raw(404, "<html>Not Found</html>"), "network"),
        (Reply::raw(503, "<html>busy</html>"), "network"),
        // A message that is not protobuf.
        (grpc(&[vec![0x0B]], 0, ""), "network"),
        // No trailer: it never said how it ended.
        (Reply { status: 200, body: frame(&Msg::new().string(5, "running").finish()), fault: None, content_type: None }, "network"),
        // Cut in a frame.
        (Reply { status: 200, body: frame(b"abcdef")[..7].to_vec(), fault: None, content_type: None }, "network"),
        // A head that says 4 GiB.
        (Reply { status: 200, body: vec![0, 0xFF, 0xFF, 0xFF, 0xFF], fault: None, content_type: None }, "network"),
        // OK with no message at all.
        (grpc(&[], 0, ""), "network"),
    ];
    for (reply, code) in cases {
        let mock = MockApi::start(move |req| if req.path() == "/api/v1/auth/token" { Reply::json(200, json!({ "token": JWT })) } else { reply.clone() });
        let plugin = isolated().env("BOXD_URL", &mock.url).secret("BOXD_API_KEY", KEY).never_print(JWT);
        let out = plugin.run(&["status", "--", "vm_run"]);
        assert_eq!((out.code, out.error_code()), (1, Some(code)), "{}", out.stdout);
    }
    // A refused key: `unauthorized`.
    let f = fixture();
    let out = isolated().env("BOXD_URL", &f.mock.url).secret("BOXD_API_KEY", "bxd_wrong_key_123").run(&["status", "--", "vm_run"]);
    assert_eq!(out.error_code(), Some("unauthorized"), "{}", out.stdout);
}

#[test]
fn a_private_port_is_unsupported_and_a_public_one_gets_its_own_route() {
    let f = fixture();
    // `endpoint` is not declared: private is `unsupported`, nothing asked.
    let out = f.plugin.run(&["endpoint", "--port", "9487", "--", "vm_run"]);
    assert_eq!((out.code, out.error_code()), (3, Some("unsupported")), "{}", out.stdout);
    assert!(!out.stdout.contains("https://"));
    assert!(f.mock.seen().is_empty(), "nothing asked, no route made: {:?}", f.mock.seen());
    let out = f.plugin.run(&["endpoint", "--public", "--port", "9487", "--", "vm_run"]);
    assert_eq!(out.json, json!({ "url": "https://pill-9487.box-run.boxd.test", "port": 9487, "public": true }), "{}", out.stdout);
    // Asked again: the same route, made once.
    let again = f.plugin.run(&["endpoint", "--", "vm_run", "--port", "9487", "--public"]);
    assert_eq!(again.json["url"], out.json["url"]);
    assert_eq!(calls(&f).iter().filter(|m| *m == "CreateProxy").count(), 1);
    // A route pointed elsewhere meanwhile is pointed back.
    f.world.lock().unwrap().routes[0].2 = 3000;
    f.plugin.run(&["endpoint", "--public", "--port", "9487", "--", "vm_run"]);
    assert_eq!(f.world.lock().unwrap().routes[0].2, 9487);
    assert_eq!(f.plugin.run(&["endpoint", "--public", "--port", "80", "--", "vm_gone"]).error_code(), Some("not_found"));
}

#[test]
fn list_and_count_show_pill_s_active_machines() {
    let f = fixture();
    let out = f.plugin.run(&["count"]);
    assert_eq!(out.json, json!({ "active": 3 }), "{}", out.stdout);
    let out = f.plugin.run(&["list"]);
    let ids: Vec<&str> = out.json["sandboxes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["vm_mig", "vm_pend", "vm_run"]);
    let run = &out.json["sandboxes"][2];
    assert_eq!((run["thread"].as_str(), run["vcpu"].as_u64(), run["mem_gb"].as_u64(), run["name"].as_str()), (Some("thr_box-run"), Some(2), Some(8), Some("box-run")));
    assert_eq!(out.json["next"], Value::Null);
    assert_eq!(f.plugin.run(&["list", "--cursor", "x"]).json, json!({ "sandboxes": [], "next": null }));
}

#[test]
fn sync_unpacks_the_machine_s_work() {
    let f = fixture();
    let to = scratch("sync");
    let out = f.plugin.run(&["sync", "--to", to.to_str().unwrap(), "--", "vm_run"]);
    assert_eq!((out.code, out.json["files"].as_u64()), (0, Some(1)), "{}", out.stdout);
    assert_eq!(std::fs::read(to.join("a.txt")).unwrap(), b"hello from boxd\n");
}

#[test]
fn a_json_credential_names_a_self_hosted_boxd() {
    let f = fixture();
    let credential = format!(r#"{{"api_key":"{KEY}","url":"{}"}}"#, f.mock.url);
    let plugin = isolated().secret("PILL_SANDBOX_CREDENTIAL", &credential).never_print(KEY).never_print(JWT);
    assert_eq!(plugin.run(&["status", "--", "vm_run"]).json["state"], "running");
    let out = isolated().secret("PILL_SANDBOX_CREDENTIAL", r#"{"api_key":"bxd_not_shown_1","url":"http://boxd.example.com:9443"}"#).run(&["status", "--", "vm_run"]);
    assert_eq!(out.error_code(), Some("no_credential"), "{}", out.stdout);
    let out = isolated().env("BOXD_URL", &f.mock.url).run(&["status", "--", "vm_run"]);
    assert_eq!(out.error_code(), Some("no_credential"));
}

#[test]
fn values_are_checked_before_anything_is_asked() {
    let f = fixture();
    for (args, code) in [
        (vec!["create", "--image", "default", "--thread", "t", "--size", "large"], "invalid_input"),
        (vec!["create", "--image", "default", "--thread", "t", "--vcpu", "2"], "bad_args"),
        (vec!["create", "--image", "default", "--thread", "t", "--inbound", "x"], "bad_args"),
        (vec!["endpoint", "--port", "0", "--", "vm_run"], "invalid_input"),
        (vec!["zap"], "unknown_command"),
    ] {
        let out = f.plugin.run(&args);
        assert_eq!((out.code, out.error_code()), (2, Some(code)), "{args:?}: {}", out.stdout);
    }
    assert_eq!(f.plugin.run(&["warm", "list"]).code, 3);
    assert!(f.mock.seen().is_empty());
}

#[test]
fn boxd_passes_the_sdk_conformance_checks() {
    let f = fixture();
    conformance::ids_are_checked_first(&f.plugin, &f.mock, &["status", "stop", "kill", "destroy", "resume", "exec", "sync", "endpoint"]);
    conformance::refusals_are_json(&f.plugin, &f.mock, &["status", "--", "vm_run"], true);
    conformance::broken_answers_are_json(&f.plugin, &f.mock, &["status", "--", "vm_run"]);
    // The key echoed back by the exchange: never shown.
    conformance::no_secret_is_echoed(&f.plugin, &f.mock, &["status", "--", "vm_run"]);
    conformance::answers_within_its_time(&f.plugin, &f.mock, &["resume", "--", "vm_sus"], 5);
    // The JWT echoed back by the API: never shown either.
    let echo = MockApi::start(|req| if req.path() == "/api/v1/auth/token" { Reply::json(200, json!({ "token": JWT })) } else { Reply::fault(Fault::EchoRequest) });
    let plugin = isolated().env("BOXD_URL", &echo.url).secret("BOXD_API_KEY", KEY).never_print(JWT);
    for args in [vec!["status", "--", "vm_run"], vec!["exec", "--", "vm_run", "true"]] {
        let out = plugin.run(&args);
        assert!(out.code != 0 && out.error_code().is_some(), "{args:?}: {}", out.stdout);
    }
    // Its `CreateVm` may have been taken and its `DestroyVm` failed too: the
    // machine is `starting`, and the reasons on stderr show no secret.
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("starting")), "{}", out.stdout);
    assert!(out.stderr.contains("could not be deleted"), "{}", out.stderr);
}

#[test]
fn a_web_page_s_404_never_destroys_or_loses_a_machine() {
    let mock = MockApi::start(|req| if req.path() == "/api/v1/auth/token" { Reply::json(200, json!({ "token": JWT })) } else { Reply::raw(404, "<html>Not Found</html>") });
    let plugin = isolated().env("BOXD_URL", &mock.url).secret("BOXD_API_KEY", KEY).never_print(JWT);
    let out = plugin.run_with(&["destroy", "--", "vm_run"], None, &[("PILL_SANDBOX_BOXD_DEADLINE_MS", "1500")]);
    assert_eq!(out.error_code(), Some("network"), "a 404 page is not a destroyed machine: {}", out.stdout);
    assert_eq!(plugin.run(&["status", "--", "vm_run"]).error_code(), Some("network"));
}

#[test]
fn a_lost_create_answer_is_asked_again_and_its_machine_adopted() {
    let f = fixture();
    f.world.lock().unwrap().lose_first_create = true;
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "box-new"]);
    assert_eq!(out.json, json!({ "id": "vm_new", "state": "running", "image": "default" }), "{}", out.stdout);
    let w = f.world.lock().unwrap();
    let names: Vec<String> = w.calls.iter().filter(|(m, _)| m == "CreateVm").map(|(_, msgs)| text(&msgs[0], 1).unwrap()).collect();
    assert_eq!(names.len(), 2);
    assert_eq!(names[0], names[1], "the same name, asked again");
    assert!(w.vms.contains_key("vm_new"), "adopted, not destroyed");
    assert!(!w.calls.iter().any(|(m, _)| m == "DestroyVm"));
}

/// The names `method` was asked with.
fn asked(f: &Fixture, method: &str) -> Vec<String> {
    f.world.lock().unwrap().calls.iter().filter(|(m, _)| m == method).map(|(_, msgs)| text(&msgs[0], 1).unwrap()).collect()
}

#[test]
fn a_machine_whose_create_answer_was_lost_is_starting_when_it_cannot_be_destroyed() {
    let create = ["create", "--image", "default", "--thread", "t"];
    // Destroyed by its name: `create` fails, and nothing is left behind.
    let f = fixture();
    f.world.lock().unwrap().lose_creates = true;
    let out = f.plugin.run(&create);
    assert_eq!((out.code, out.error_code()), (1, Some("network")), "{}", out.stdout);
    assert!(!f.world.lock().unwrap().vms.contains_key("vm_new"), "no machine left behind");
    // Not destroyed: `starting`, by the name pill then destroys it with.
    let f = fixture();
    {
        let mut w = f.world.lock().unwrap();
        (w.lose_creates, w.deny_destroy) = (true, true);
    }
    let out = f.plugin.run(&create);
    let name = f.world.lock().unwrap().vms["vm_new"].name.clone();
    assert_eq!((out.code, &out.json), (0, &json!({ "id": name, "state": "starting", "image": "default" })), "{}", out.stdout);
    assert!(out.stderr.contains("could not be deleted, and is said to be starting"), "{}", out.stderr);
    assert_eq!((asked(&f, "CreateVm"), asked(&f, "DestroyVm")), (vec![name.clone(); 3], vec![name.clone()]));
    f.world.lock().unwrap().deny_destroy = false;
    assert_eq!(f.plugin.run(&["destroy", "--", &name]).json["state"], "destroyed");
    assert!(!f.world.lock().unwrap().vms.contains_key("vm_new"));
}

#[test]
fn a_machine_whose_create_answer_was_lost_is_starting_when_it_cannot_be_looked_at() {
    let f = fixture();
    {
        let mut w = f.world.lock().unwrap();
        (w.lose_first_create, w.deny_new) = (true, true);
    }
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    let name = f.world.lock().unwrap().vms["vm_new"].name.clone();
    assert_eq!((out.code, &out.json), (0, &json!({ "id": name, "state": "starting", "image": "default" })), "{}", out.stdout);
    assert!(out.stderr.contains("could not be looked at, and is said to be starting"), "{}", out.stderr);
    assert_eq!((asked(&f, "CreateVm"), asked(&f, "GetVm"), asked(&f, "DestroyVm")), (vec![name.clone(); 2], vec![name.clone()], Vec::<String>::new()));
    // Seen again, it is a machine like any other.
    f.world.lock().unwrap().deny_new = false;
    f.plugin.run(&["status", "--", &name]);
    assert_eq!(f.plugin.run(&["status", "--", &name]).json, json!({ "id": name, "state": "running" }));
}

#[test]
fn a_create_boxd_never_took_fails_and_is_never_starting() {
    // The key is never exchanged, or a web page refuses every RPC (the
    // wrong URL): no machine can have been made.
    for exchanged in [false, true] {
        let mock = MockApi::start(move |req| if req.path() != "/api/v1/auth/token" { Reply::raw(404, "<html>Not Found</html>") } else if exchanged { Reply::json(200, json!({ "token": JWT })) } else { Reply::raw(503, "<html>busy</html>") });
        let plugin = isolated().env("BOXD_URL", &mock.url).env("PILL_SANDBOX_BOXD_POLL_MS", "20").secret("BOXD_API_KEY", KEY).never_print(JWT);
        let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
        assert!(out.code == 1 && out.error_code().is_some(), "{exchanged}: {}", out.stdout);
        assert!(!mock.seen().iter().any(|r| r.path().ends_with("/DestroyVm")), "{exchanged}: nothing to destroy");
    }
}

#[test]
fn a_machine_made_is_destroyed_on_any_failure_after() {
    let f = fixture();
    f.world.lock().unwrap().deny_new = true;
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("unauthorized"), "{}", out.stdout);
    let w = f.world.lock().unwrap();
    assert!(w.calls.iter().any(|(m, _)| m == "DestroyVm"));
    assert!(!w.vms.contains_key("vm_new"), "no machine left behind");
}

#[test]
fn a_work_folder_refused_while_the_machine_comes_up_is_asked_again() {
    let f = fixture();
    f.world.lock().unwrap().exec_unavailable = 2;
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    let w = f.world.lock().unwrap();
    assert_eq!(w.calls.iter().filter(|(m, _)| m == "Exec").count(), 3);
    assert!(w.vms.contains_key("vm_new") && !w.calls.iter().any(|(m, _)| m == "DestroyVm"));
}

#[test]
fn create_answers_within_its_time() {
    let f = fixture();
    conformance::answers_within_its_time(&f.plugin, &f.mock, &["create", "--image", "default", "--thread", "t"], 5);
    // With too little time left for the work folder, it is left to `exec`.
    let f = fixture();
    let out = f.plugin.run_with(&["create", "--image", "default", "--thread", "t"], None, &[("PILL_SANDBOX_BOXD_CREATE_WAIT_MS", "12000")]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    assert!(!calls(&f).contains(&"Exec".to_owned()), "no work folder made with 2 s left");
}

#[test]
fn a_rate_limited_key_exchange_is_asked_again_up_to_three_times() {
    let f = fixture();
    f.world.lock().unwrap().exchange_limited = 1;
    assert_eq!(f.plugin.run(&["status", "--", "vm_run"]).json["state"], "running");
    assert_eq!(f.world.lock().unwrap().exchanges, 2);
    // Three refusals: waited out (1, 2, 4 s), the fourth exchange answered.
    let f = fixture();
    f.world.lock().unwrap().exchange_limited = 3;
    let out = f.plugin.run(&["status", "--", "vm_run"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    assert_eq!(f.world.lock().unwrap().exchanges, 4);
    assert!(out.took >= Duration::from_secs(7), "backed off 1, 2, then 4 s: {:?}", out.took);
    // Limited again after the third retry: `rate_limited`, never a fifth ask.
    let f = fixture();
    f.world.lock().unwrap().exchange_limited = 4;
    assert_eq!(f.plugin.run(&["status", "--", "vm_run"]).error_code(), Some("rate_limited"));
    assert_eq!(f.world.lock().unwrap().exchanges, 4);
}

#[cfg(unix)]
#[test]
fn the_jwt_is_kept_between_calls_for_this_user_alone() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    // Two calls, one exchange: the second finds the JWT kept.
    for _ in 0..2 {
        assert_eq!(f.plugin.run(&["status", "--", "vm_run"]).json["state"], "running");
    }
    assert_eq!(f.world.lock().unwrap().exchanges, 1);
    let files = kept(&f.jwt_dir);
    assert_eq!(files.len(), 1, "{files:?}");
    let file = &files[0];
    let name = file.file_name().unwrap().to_str().unwrap();
    assert!(name.ends_with(".tok") && !name.contains(KEY) && !name.contains("bxd_"), "{name}");
    assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600, "this user's alone");
    assert_eq!(std::fs::read_to_string(file).unwrap(), JWT);
    // The kept JWT is hidden from an answer that echoes it, as an exchanged one is.
    f.world.lock().unwrap().echo = true;
    let out = f.plugin.run(&["status", "--", "vm_run"]);
    assert!(out.code != 0 && out.stdout.contains("you sent Bearer [redacted]"), "{}", out.stdout);
    f.world.lock().unwrap().echo = false;
    assert_eq!(f.world.lock().unwrap().exchanges, 1);

    // A kept JWT boxd refuses: dropped, exchanged afresh, and the call asked again.
    std::fs::write(file, STALE_JWT).unwrap();
    let out = f.plugin.run(&["status", "--", "vm_run"]);
    assert_eq!(out.json, json!({ "id": "vm_run", "state": "running" }), "{}", out.stdout);
    assert_eq!(f.world.lock().unwrap().exchanges, 2);
    assert_eq!(std::fs::read_to_string(file).unwrap(), JWT, "the fresh one kept");

    // Readable by others: never read, exchanged afresh (and kept for this user alone again).
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(f.plugin.run(&["status", "--", "vm_run"]).json["state"], "running");
    assert_eq!(f.world.lock().unwrap().exchanges, 3);
    assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o600);

    // A link in its place: never followed.
    let elsewhere = f.jwt_dir.join("elsewhere");
    std::fs::write(&elsewhere, JWT).unwrap();
    std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::remove_file(file).unwrap();
    std::os::unix::fs::symlink(&elsewhere, file).unwrap();
    assert_eq!(f.plugin.run(&["status", "--", "vm_run"]).json["state"], "running");
    assert_eq!(f.world.lock().unwrap().exchanges, 4);
    assert!(!std::fs::symlink_metadata(file).unwrap().file_type().is_symlink(), "replaced by a file of its own");
}

#[test]
fn a_wake_refused_again_and_again_is_resume_failed() {
    let f = fixture();
    // A stopped machine whose start boxd refuses (a quota, the plan).
    f.world.lock().unwrap().vms.insert("vm_quota".into(), machine("stopped", "box-quota"));
    let started = std::time::Instant::now();
    let out = f.plugin.run(&["resume", "--", "vm_quota"]);
    assert_eq!(out.error_code(), Some("resume_failed"), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("over quota"), "{}", out.stdout);
    let starts = calls(&f).iter().filter(|m| *m == "StartVm").count();
    assert_eq!(starts, 3, "asked a few times, never in a tight loop");
    assert!(started.elapsed() >= Duration::from_millis(40), "a poll between looks");
}

#[test]
fn a_boxd_that_keeps_failing_create_is_told_at_once() {
    // Its `DestroyVm` says that no such machine was made.
    let mock = MockApi::start(|req| match req.path() {
        "/api/v1/auth/token" => Reply::json(200, json!({ "token": JWT })),
        path if path.ends_with("/DestroyVm") => grpc(&[], 5, "machine%20not%20found"),
        _ => Reply::raw(500, "<html>oops</html>"),
    });
    let plugin = isolated().env("BOXD_URL", &mock.url).env("PILL_SANDBOX_BOXD_POLL_MS", "20").secret("BOXD_API_KEY", KEY).never_print(JWT);
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("network"), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(5), "{:?}", out.took);
    let creates = mock.seen().iter().filter(|r| r.path().ends_with("/CreateVm")).count();
    assert_eq!(creates, 3, "asked again twice, then told");
    // The machine a lost answer may have made is destroyed by its name.
    assert!(mock.seen().iter().any(|r| r.path().ends_with("/DestroyVm")));
}

#[test]
fn an_rpc_that_streamed_output_is_never_sent_again_on_unauthenticated() {
    let f = fixture();
    // The JWT kept by a first call.
    assert_eq!(f.plugin.run(&["status", "--", "vm_run"]).json["state"], "running");
    assert_eq!(f.world.lock().unwrap().exchanges, 1);
    f.world.lock().unwrap().calls.clear();
    f.world.lock().unwrap().exec_unauth_after_output = true;
    // With the kept JWT, `Exec` streams output and is then refused: it may
    // have run, so it is not asked again.
    let out = f.plugin.run(&["exec", "--", "vm_run", "echo", "once"]);
    assert_eq!((out.code, out.error_code()), (1, Some("unauthorized")), "{}", out.stdout);
    assert_eq!(calls(&f).iter().filter(|m| *m == "Exec").count(), 1, "{:?}", calls(&f));
    assert_eq!(f.world.lock().unwrap().exchanges, 1, "no exchange for a retry never made");
}

#[test]
fn a_freshly_exchanged_jwt_refused_is_not_asked_again() {
    let f = fixture();
    f.world.lock().unwrap().unauth_all = true;
    let out = f.plugin.run(&["status", "--", "vm_run"]);
    assert_eq!((out.code, out.error_code()), (1, Some("unauthorized")), "{}", out.stdout);
    let w = f.world.lock().unwrap();
    assert_eq!((w.exchanges, w.calls.len()), (1, 1), "one exchange, one RPC: {:?}", w.calls.iter().map(|(m, _)| m.clone()).collect::<Vec<_>>());
    drop(w);
    assert!(kept(&f.jwt_dir).is_empty(), "a refused JWT is not kept");
}

#[test]
fn a_failed_machine_that_cannot_be_destroyed_is_starting() {
    let f = fixture();
    {
        let mut w = f.world.lock().unwrap();
        (w.made_becomes, w.deny_destroy) = ("failed".into(), true);
    }
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, &out.json), (0, &json!({ "id": "vm_new", "state": "starting", "image": "default" })), "{}", out.stdout);
    assert!(out.stderr.contains("could not be deleted, and is said to be starting"), "{}", out.stderr);
    assert!(calls(&f).contains(&"DestroyVm".to_owned()));
}
