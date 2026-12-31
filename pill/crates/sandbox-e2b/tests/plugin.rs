//! `pill-sandbox-e2b` run as pill runs it, against two stand-ins: E2B's
//! control plane and a sandbox's envd. Every request is checked for the
//! right host's secret alone; every answer for no secret printed.

use base64::Engine;
use pill_sandbox_sdk::testing::{conformance, Fault, MockApi, Plugin, Reply, Seen};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_pill-sandbox-e2b");
const KEY: &str = "e2b_test_key_7a6b5c4d3e2f";
const ENVD_TOKEN: &str = "envdtok_1f2e3d4c5b6a";
const TRAFFIC: &str = "traffictok_9a8b7c6d5e";
const ID: &str = "isbx01abc";
const IN_WORK: &str = "mkdir -p /home/user/work && cd /home/user/work && ";

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn envelope(flags: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![flags];
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// A `Start` stream: started as pid 7, its output, its end, the last frame.
fn stream(stdout: &[u8], stderr: &[u8], end: Value) -> Vec<u8> {
    let mut out = envelope(0, json!({ "event": { "start": { "pid": 7 } } }).to_string().as_bytes());
    if !stdout.is_empty() {
        out.extend(envelope(0, json!({ "event": { "data": { "stdout": b64(stdout) } } }).to_string().as_bytes()));
    }
    out.extend(envelope(0, json!({ "event": { "keepalive": {} } }).to_string().as_bytes()));
    if !stderr.is_empty() {
        out.extend(envelope(0, json!({ "event": { "data": { "stderr": b64(stderr) } } }).to_string().as_bytes()));
    }
    out.extend(envelope(0, json!({ "event": { "end": end } }).to_string().as_bytes()));
    out.extend(envelope(2, b"{}"));
    out
}

fn bytes(status: u16, body: Vec<u8>) -> Reply {
    Reply { status, body, fault: None, content_type: None }
}

/// The line a `Start` request runs (`/bin/sh -c <line>`), and whether it keeps stdin.
fn started(req: &Seen) -> (String, bool) {
    assert_eq!(req.raw_body[0], 0, "a message frame");
    let len = u32::from_be_bytes([req.raw_body[1], req.raw_body[2], req.raw_body[3], req.raw_body[4]]) as usize;
    assert_eq!(len, req.raw_body.len() - 5, "the envelope's length is its payload's");
    let v: Value = serde_json::from_slice(&req.raw_body[5..]).unwrap();
    assert_eq!((v["process"]["cmd"].as_str(), v["process"]["args"][0].as_str()), (Some("/bin/sh"), Some("-c")), "{v}");
    (v["process"]["args"][1].as_str().unwrap().to_owned(), v["stdin"].as_bool().unwrap())
}

fn detail(id: &str, state: &str, private: bool) -> Value {
    json!({
        "sandboxID": id, "templateID": "base", "clientID": "c", "envdVersion": "0.2.0", "state": state,
        "startedAt": "2026-12-16T10:00:00Z", "endAt": "2026-12-16T11:00:00Z", "cpuCount": 2, "memoryMB": 4096, "diskSizeMB": 10240,
        "envdAccessToken": ENVD_TOKEN, "domain": "e2b.test", "network": { "allowPublicTraffic": !private },
        "pausedRetentionSeconds": null, "expiresAt": null, "metadata": { "pill": "1", "pill_thread": "thr_1" }
    })
}

/// Seconds since 1970, now.
fn now_s() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

/// A running sandbox made before pill's marks, with 15 minutes left and
/// E2B's `lifecycle.onTimeout` as given (`None`: not said).
fn unmarked(id: &str, on_timeout: Option<&str>) -> Value {
    let mut d = detail(id, "running", true);
    d["endAt"] = json!(now_s() + 900);
    if let Some(on) = on_timeout {
        d["lifecycle"] = json!({ "onTimeout": on, "autoResume": false });
    }
    d
}

/// E2B's control plane: `isbx01abc` runs privately, `paused1` is paused,
/// `open1` takes traffic without a token, `thread1` is a thread's sandbox
/// paused, `job1` a kept job's running with half an hour left, `lapsed1`
/// one running past its end, `stopped1` one paused by `stop`; `old1`, `oldpause1` and `oldkill1` run, made
/// before the marks, their lifecycle unsaid, `pause` and `kill`; nothing
/// else is there.
fn control(req: &Seen) -> Reply {
    match (req.method.as_str(), req.path()) {
        ("GET", "/sandboxes/old1") => Reply::json(200, unmarked("old1", None)),
        ("GET", "/sandboxes/oldpause1") => Reply::json(200, unmarked("oldpause1", Some("pause"))),
        ("GET", "/sandboxes/oldkill1") => Reply::json(200, unmarked("oldkill1", Some("kill"))),
        ("GET", "/sandboxes/lapsed1") => {
            let mut d = detail("lapsed1", "running", true);
            d["metadata"]["pill_ttl_s"] = json!("4500");
            d["endAt"] = json!(now_s() - 30);
            Reply::json(200, d)
        }
        ("POST", "/v2/sandboxes/old1/connect") | ("POST", "/v2/sandboxes/oldpause1/connect") | ("POST", "/v2/sandboxes/oldkill1/connect") | ("POST", "/v2/sandboxes/lapsed1/connect") => {
            Reply::json(201, json!({ "sandboxID": req.path().split('/').nth(3).unwrap(), "templateID": "base", "clientID": "c", "envdVersion": "0.2.0", "envdAccessToken": ENVD_TOKEN, "trafficAccessToken": TRAFFIC, "domain": "e2b.test" }))
        }
        ("GET", "/sandboxes/thread1") => {
            let mut d = detail("thread1", "paused", true);
            d["metadata"]["pill_lifetime"] = json!("thread");
            Reply::json(200, d)
        }
        ("GET", "/sandboxes/job1") => {
            let mut d = detail("job1", "running", true);
            d["metadata"]["pill_ttl_s"] = json!("4500");
            d["endAt"] = json!(now_s() + 1800);
            Reply::json(200, d)
        }
        ("GET", "/sandboxes/stopped1") => {
            let mut d = detail("stopped1", "paused", true);
            d["metadata"]["pill_ttl_s"] = json!("4500");
            Reply::json(200, d)
        }
        ("POST", "/v2/sandboxes/thread1/connect") | ("POST", "/v2/sandboxes/job1/connect") | ("POST", "/v2/sandboxes/stopped1/connect") => {
            Reply::json(201, json!({ "sandboxID": req.path().split('/').nth(3).unwrap(), "templateID": "base", "clientID": "c", "envdVersion": "0.2.0", "envdAccessToken": ENVD_TOKEN, "trafficAccessToken": TRAFFIC, "domain": "e2b.test" }))
        }
        ("POST", "/v2/sandboxes") => Reply::json(201, json!({ "sandboxID": ID, "templateID": "base", "clientID": "c", "envdVersion": "0.2.0", "envdAccessToken": ENVD_TOKEN, "trafficAccessToken": TRAFFIC, "domain": "e2b.test" })),
        ("GET", "/sandboxes/isbx01abc") => Reply::json(200, detail(ID, "running", true)),
        ("GET", "/sandboxes/paused1") => Reply::json(200, detail("paused1", "paused", true)),
        ("GET", "/sandboxes/open1") => Reply::json(200, detail("open1", "running", false)),
        ("GET", "/sandboxes/killed1") => Reply::json(200, detail("killed1", "killed", true)),
        ("POST", "/sandboxes/isbx01abc/pause") => Reply::json(204, Value::Null),
        ("POST", "/sandboxes/paused1/pause") => Reply::json(409, json!({ "code": 409, "message": "sandbox is already paused" })),
        // An id E2B could never have given: 400, not 404.
        (_, p) if p.contains("/bad-format-id") => Reply::json(400, json!({ "code": 400, "message": "Invalid sandbox ID" })),
        ("DELETE", "/sandboxes/isbx01abc") => Reply::json(204, Value::Null),
        ("POST", "/v2/sandboxes/isbx01abc/connect") | ("POST", "/v2/sandboxes/paused1/connect") => {
            Reply::json(201, json!({ "sandboxID": req.path().split('/').nth(3).unwrap(), "templateID": "base", "clientID": "c", "envdVersion": "0.2.0", "envdAccessToken": ENVD_TOKEN, "trafficAccessToken": TRAFFIC, "domain": "e2b.test" }))
        }
        ("POST", "/v2/sandboxes/open1/connect") => Reply::json(200, json!({ "sandboxID": "open1", "templateID": "base", "clientID": "c", "envdVersion": "0.2.0", "envdAccessToken": ENVD_TOKEN, "domain": "e2b.test" })),
        ("GET", "/v2/sandboxes") => Reply::json(200, json!([detail(ID, "running", true)])),
        _ => Reply::json(404, json!({ "code": 404, "message": "sandbox not found" })),
    }
}

/// A sandbox's envd: runs every command, says `hello`, and exits 0 unless
/// the line asks otherwise.
fn envd(req: &Seen) -> Reply {
    match req.path() {
        "/process.Process/Start" => {
            let (line, _) = started(req);
            if line.contains("exit-3") {
                return bytes(200, stream(b"partial\n", b"oops\n", json!({ "exitCode": 3, "exited": true, "status": "exit status 3" })));
            }
            if line.contains("killed") {
                return bytes(200, stream(b"", b"", json!({ "exitCode": -1, "status": "signal: killed" })));
            }
            if line.contains("binary-out") {
                let every: Vec<u8> = (0..=255u8).chain((0..=255u8).rev()).collect();
                return bytes(200, stream(&every, &[0xff, 0xfe, 0x00, b'\n'], json!({ "exitCode": 5, "exited": true, "status": "exit status 5" })));
            }
            bytes(200, stream(b"hello\n", b"warn\n", json!({ "exited": true, "status": "exit status 0" })))
        }
        "/process.Process/SendInput" | "/process.Process/CloseStdin" | "/process.Process/SendSignal" => Reply::json(200, json!({})),
        _ => Reply::json(404, json!({ "code": "not_found", "message": "no such procedure" })),
    }
}

struct Fixture {
    control: MockApi,
    envd: MockApi,
    plugin: Plugin,
}

fn fixture_with(control: impl Fn(&Seen) -> Reply + Send + Sync + 'static, envd: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> Fixture {
    let (control, envd) = (MockApi::start(control), MockApi::start(envd));
    let plugin = Plugin::new(BIN)
        .env("E2B_API_URL", &control.url)
        .env("E2B_SANDBOX_URL", &envd.url)
        .env("PILL_SANDBOX_E2B_POLL_MS", "10")
        .secret("E2B_API_KEY", KEY)
        .never_print(ENVD_TOKEN)
        .never_print_on_failure(TRAFFIC);
    Fixture { control, envd, plugin }
}

fn fixture() -> Fixture {
    fixture_with(control, envd)
}

fn scratch(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("pill-sandbox-e2b-{name}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every request to the control plane carries the key and no sandbox
/// token; every one to envd that sandbox's token and never the key.
fn hosts_kept_apart(f: &Fixture) {
    let (control, envd) = (f.control.seen(), f.envd.seen());
    assert!(!control.is_empty() || !envd.is_empty());
    for req in &control {
        assert_eq!(req.header("x-api-key"), Some(KEY), "{} {}", req.method, req.target);
        assert!(req.header("x-access-token").is_none() && req.header("e2b-traffic-access-token").is_none(), "{} {}", req.method, req.target);
        assert!(!format!("{:?}", req.headers).contains(ENVD_TOKEN) && !String::from_utf8_lossy(&req.raw_body).contains(ENVD_TOKEN));
    }
    for req in &envd {
        assert_eq!((req.header("x-access-token"), req.header("e2b-sandbox-port")), (Some(ENVD_TOKEN), Some("49983")), "{}", req.target);
        assert!(req.header("x-api-key").is_none() && req.header("authorization").is_none(), "{}", req.target);
        assert!(!format!("{:?}", req.headers).contains(KEY) && !String::from_utf8_lossy(&req.raw_body).contains(KEY));
        assert_eq!(req.header("connect-protocol-version"), Some("1"));
    }
}

#[test]
fn describe_answers_without_a_key_or_the_network() {
    let f = fixture();
    let out = Plugin::new(BIN).env("E2B_API_URL", &f.control.url).run(&["describe"]);
    assert_eq!((out.code, out.json["name"].as_str(), out.json["secrets"].clone()), (0, Some("E2B"), json!(["E2B_API_KEY"])), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(2));
    assert!(f.control.seen().is_empty());
    assert_eq!((&out.json["resources"]["default_vcpu"], &out.json["resources"]["default_ram_gb"]), (&json!(2), &json!(0.5)));
    assert_eq!(out.json["resources"]["sizes"][0], json!({ "name": "default", "vcpu": 2, "ram_gb": 0.5 }));
    // Whole GiB stay integers, as an older hub reads them.
    assert!(out.stdout.contains(r#""ram_gb":8"#) && !out.stdout.contains("8.0"), "{}", out.stdout);
}

#[test]
fn create_makes_a_private_sandbox_with_pill_s_metadata_and_its_work_folder() {
    let f = fixture();
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "thr_1", "--project", "web", "--ttl", "999999", "--size", "large"]);
    assert_eq!(out.json, json!({ "id": ID, "state": "running", "image": "large" }), "{}", out.stdout);
    let made = f.control.seen().into_iter().find(|r| r.path() == "/v2/sandboxes").unwrap();
    assert!(made.header("idempotency-key").is_some_and(|k| k.starts_with("pill-") && k.len() == 37));
    let body = made.body;
    assert_eq!((body["templateID"].as_str(), body["timeout"].as_u64(), body["cpuCount"].as_u64(), body["memoryMB"].as_u64()), (Some("base"), Some(86_400), Some(4), Some(8192)));
    assert_eq!(body["network"], json!({ "allowPublicTraffic": false, "exposeLocalhostPorts": true }));
    assert_eq!((body["secure"].as_bool(), body["allow_internet_access"].as_bool()), (Some(true), Some(true)));
    assert_eq!(body["metadata"], json!({ "pill": "1", "pill_thread": "thr_1", "pill_project": "web", "pill_ttl_s": "86400" }));
    // A job's (`--ttl` given): killed at its time, never paused.
    assert_eq!(body["autoPause"], false);
    // The work folder, made through envd with the token `create` gave.
    let start = f.envd.seen().into_iter().find(|r| r.path() == "/process.Process/Start").unwrap();
    assert_eq!(started(&start), ("mkdir -p /home/user/work".to_owned(), false));
    assert_eq!(start.header("e2b-sandbox-id"), Some(ID));
    hosts_kept_apart(&f);
}

/// A control plane whose account may not resize a template, as E2B answers.
fn fixed_size(req: &Seen) -> Reply {
    if req.path() == "/v2/sandboxes" && (req.body.get("cpuCount").is_some() || req.body.get("memoryMB").is_some()) {
        return Reply::json(400, json!({ "code": 400, "message": "Resizable templates are not enabled for your team" }));
    }
    control(req)
}

#[test]
fn a_size_the_account_may_not_ask_for_is_size_refused() {
    let f = fixture_with(fixed_size, envd);
    let base = ["create", "--image", "default", "--thread", "t", "--ttl", "1800"];
    for size in [&["--size", "small"][..], &["--size", "medium"], &["--size", "large"], &["--vcpu", "4"], &["--ram-gb", "2"]] {
        let out = f.plugin.run(&[&base[..], size].concat());
        assert_eq!((out.code, out.error_code()), (1, Some("size_refused")), "{size:?}: {}", out.stdout);
        assert!(out.stdout.contains("Resizable templates are not enabled for your team") && out.stdout.contains("via `template` in the credential") && !out.stdout.contains("E2B_TEMPLATE"), "{}", out.stdout);
    }
    // The template as it comes: asked for with no size, and made.
    for size in [&[][..], &["--size", "default"]] {
        let out = f.plugin.run(&[&base[..], size].concat());
        assert_eq!((out.code, out.json["image"].as_str()), (0, Some("default")), "{size:?}: {}", out.stdout);
        let body = f.control.seen().into_iter().rev().find(|r| r.path() == "/v2/sandboxes").unwrap().body;
        assert!(body.get("cpuCount").is_none() && body.get("memoryMB").is_none(), "{body}");
    }
}

#[test]
fn a_refusal_of_no_size_is_never_size_refused() {
    fn refuses(req: &Seen) -> Reply {
        if req.path() == "/v2/sandboxes" {
            return Reply::json(400, json!({ "code": 400, "message": "template memory settings are invalid" }));
        }
        control(req)
    }
    let f = fixture_with(refuses, envd);
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t", "--size", "default"]);
    assert_eq!((out.code, out.error_code()), (1, Some("http_400")), "{}", out.stdout);
}

/// A control plane on a Hobby account: any time to live past an hour is
/// refused, at create and at connect alike.
fn hobby(req: &Seen) -> Reply {
    let asked = req.body["timeout"].as_u64().unwrap_or(0);
    if (req.path() == "/v2/sandboxes" || req.path().ends_with("/connect")) && asked > 3600 {
        return Reply::json(400, json!({ "code": 400, "message": "Timeout cannot be greater than 1 hours" }));
    }
    control(req)
}

fn timeouts(f: &Fixture, path_end: &str) -> Vec<u64> {
    f.control.seen().iter().filter(|r| r.path().ends_with(path_end)).map(|r| r.body["timeout"].as_u64().unwrap()).collect()
}

#[test]
fn a_thread_s_sandbox_pauses_at_its_time_and_never_dies_of_it() {
    let f = fixture();
    // No `--ttl`: a thread's. A day, paused then (its work kept).
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "thr_1"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    let body = f.control.seen().into_iter().find(|r| r.path() == "/v2/sandboxes").unwrap().body;
    assert_eq!((body["timeout"].as_u64(), body["autoPause"].as_bool()), (Some(86_400), Some(true)));
    assert_eq!(body["metadata"], json!({ "pill": "1", "pill_thread": "thr_1", "pill_lifetime": "thread" }));
    // On a Hobby account: an hour, still paused then.
    let f = fixture_with(hobby, envd);
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert_eq!(timeouts(&f, "/v2/sandboxes"), [86_400, 3600]);
    // Different bodies, different keys: E2B never takes one for the other.
    let keys: Vec<String> = f.control.seen().iter().filter(|r| r.path() == "/v2/sandboxes").map(|r| r.header("idempotency-key").unwrap().to_owned()).collect();
    assert_ne!(keys[0], keys[1]);
    assert!(f.control.seen().iter().filter(|r| r.path() == "/v2/sandboxes").all(|r| r.body["autoPause"] == true));
}

#[test]
fn a_job_s_time_is_never_cut_short_on_a_hobby_account() {
    let f = fixture_with(hobby, envd);
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t", "--ttl", "7200"]);
    // Refused as E2B said, so the hub tries the next provider: never a
    // sandbox that dies an hour into a two-hour job.
    assert_eq!((out.code, out.error_code()), (1, Some("http_400")), "{}", out.stdout);
    assert_eq!(timeouts(&f, "/v2/sandboxes"), [7200]);
    // A default one-hour job (`--ttl 4500`: an hour and the hub's 900 s
    // margin) fits the plan: made with its hour, killed then.
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t", "--ttl", "4500"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    assert_eq!(timeouts(&f, "/v2/sandboxes"), [7200, 4500, 3600]);
    let last = f.control.seen().into_iter().rev().find(|r| r.path() == "/v2/sandboxes").unwrap().body;
    assert_eq!(last["autoPause"], false);
    // A second past it is a job longer than the hour: refused.
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t", "--ttl", "4501"]);
    assert_eq!(out.error_code(), Some("http_400"), "{}", out.stdout);
    assert_eq!(timeouts(&f, "/v2/sandboxes"), [7200, 4500, 3600, 4501]);
    // A job within the hour is made as asked.
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t", "--ttl", "1800"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    let last = f.control.seen().into_iter().rev().find(|r| r.path() == "/v2/sandboxes").unwrap().body;
    assert_eq!((last["timeout"].as_u64(), last["autoPause"].as_bool()), (Some(1800), Some(false)));
}

#[test]
fn a_create_still_being_made_is_replayed_by_its_key() {
    let asked = Arc::new(AtomicU32::new(0));
    let n = asked.clone();
    let f = fixture_with(
        move |req| {
            if req.path() == "/v2/sandboxes" && n.fetch_add(1, Ordering::SeqCst) < 2 {
                return Reply::json(409, json!({ "code": 409, "error_code": "idempotency_in_progress", "message": "in progress" }));
            }
            control(req)
        },
        envd,
    );
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.json["id"], ID, "{}", out.stdout);
    let keys: Vec<String> = f.control.seen().iter().filter(|r| r.path() == "/v2/sandboxes").map(|r| r.header("idempotency-key").unwrap().to_owned()).collect();
    assert_eq!(keys.len(), 3);
    assert!(keys.iter().all(|k| *k == keys[0]), "one key, replayed: {keys:?}");
}

#[test]
fn create_answers_within_its_time_and_kills_what_it_made_after() {
    let f = fixture();
    conformance::answers_within_its_time(&f.plugin, &f.control, &["create", "--image", "default", "--thread", "t"], 5);
    // Made, but its work folder cannot be: killed, within the time kept for it.
    let f = fixture_with(control, |req| if req.path() == "/process.Process/Start" { Reply::fault(Fault::Close) } else { envd(req) });
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("create_failed"), "{}", out.stdout);
    assert!(f.control.seen().iter().any(|r| r.method == "DELETE" && r.path() == "/sandboxes/isbx01abc"));
    // With too little time left for the work folder, it is left to `exec`
    // (which makes it before every command): the sandbox is not lost.
    let f = fixture();
    let out = f.plugin.run_with(&["create", "--image", "default", "--thread", "t"], None, &[("PILL_SANDBOX_E2B_CREATE_WAIT_MS", "12000")]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    assert!(f.envd.seen().is_empty(), "no work folder made with 2 s left");
}

#[test]
fn endpoint_asks_within_one_call_s_time() {
    let f = fixture_with(|req| if req.path().ends_with("/connect") { Reply::fault(Fault::Stall(Duration::from_secs(10))) } else { control(req) }, envd);
    let out = f.plugin.run_with(&["endpoint", "--port", "80", "--", ID], None, &[("PILL_SANDBOX_E2B_DEADLINE_MS", "1500")]);
    assert!(out.code != 0 && out.error_code().is_some(), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(4), "{:?}", out.took);
}

#[test]
fn a_pause_e2b_cannot_take_now_is_asked_again() {
    let asked = Arc::new(AtomicU32::new(0));
    let n = asked.clone();
    let f = fixture_with(
        move |req| {
            if req.path().ends_with("/pause") && n.fetch_add(1, Ordering::SeqCst) == 0 {
                return Reply::json(503, json!({ "code": 503, "message": "sandbox cannot be paused right now, retry later" }));
            }
            control(req)
        },
        envd,
    );
    assert_eq!(f.plugin.run(&["stop", "--", ID]).json, json!({ "id": ID, "state": "stopped" }));
    assert_eq!(f.control.seen().iter().filter(|r| r.path().ends_with("/pause")).count(), 2);
}

#[test]
fn a_resume_mid_pause_waits_for_the_pause() {
    let asked = Arc::new(AtomicU32::new(0));
    let n = asked.clone();
    let f = fixture_with(
        move |req| {
            if req.path().ends_with("/connect") && n.fetch_add(1, Ordering::SeqCst) < 2 {
                return Reply::json(409, json!({ "code": 409, "message": "sandbox is being paused" }));
            }
            control(req)
        },
        envd,
    );
    assert_eq!(f.plugin.run(&["resume", "--", "paused1"]).json, json!({ "id": "paused1", "state": "running" }));
    // A pause that outlasts the call: `sandbox_stopping`.
    let f = fixture_with(|req| if req.path().ends_with("/connect") { Reply::json(409, json!({ "code": 409, "message": "sandbox is being paused" })) } else { control(req) }, envd);
    let out = f.plugin.run_with(&["resume", "--", "paused1"], None, &[("PILL_SANDBOX_E2B_RESUME_WAIT_MS", "500")]);
    assert_eq!(out.error_code(), Some("sandbox_stopping"), "{}", out.stdout);
}

#[test]
fn a_resume_whose_last_ask_gets_no_answer_says_what_e2b_said_last() {
    // `connect` answers these statuses in turn, then never in time.
    let resume = |first: &'static [u16]| {
        let asked = Arc::new(AtomicU32::new(0));
        let n = asked.clone();
        let f = fixture_with(
            move |req| {
                if !req.path().ends_with("/connect") {
                    return control(req);
                }
                match first.get(n.fetch_add(1, Ordering::SeqCst) as usize) {
                    Some(&status) => Reply::json(status, json!({ "code": status, "message": format!("said {status}") })),
                    None => Reply::fault(Fault::Stall(Duration::from_secs(10))),
                }
            },
            envd,
        );
        let out = f.plugin.run_with(&["resume", "--", "paused1"], None, &[("PILL_SANDBOX_E2B_RESUME_WAIT_MS", "1500")]);
        assert_eq!(asked.load(Ordering::SeqCst) as usize, first.len() + 1, "{}", out.stdout);
        out
    };
    // Still being paused, the last E2B said: `sandbox_stopping`, in its words.
    let out = resume(&[409]);
    assert_eq!((out.code, out.error_code()), (1, Some("sandbox_stopping")), "{}", out.stdout);
    assert!(out.stdout.contains("said 409"), "{}", out.stdout);
    // Nothing said, or something else since: it may be resuming.
    for first in [&[][..], &[409, 503]] {
        assert_eq!(resume(first).json, json!({ "id": "paused1", "state": "starting" }), "{first:?}");
    }
}

#[test]
fn no_room_is_capacity_exhausted_and_a_broken_sandbox_is_destroyed() {
    let f = fixture_with(|req| if req.path() == "/v2/sandboxes" { Reply::json(503, json!({ "code": 503, "error_code": "sandbox_capacity_unavailable", "message": "no capacity" })) } else { control(req) }, envd);
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.error_code()), (1, Some("capacity_exhausted")), "{}", out.stdout);
    // Told at once, never asked again: the hub moves on.
    assert_eq!(f.control.seen().iter().filter(|r| r.path() == "/v2/sandboxes").count(), 1);
    assert!(out.took < Duration::from_secs(5), "{:?}", out.took);
    // A gateway that keeps failing: asked again twice, then told.
    let f = fixture_with(|req| if req.path() == "/v2/sandboxes" { Reply::raw(502, "bad gateway") } else { control(req) }, envd);
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("http_502"), "{}", out.stdout);
    assert_eq!(f.control.seen().iter().filter(|r| r.path() == "/v2/sandboxes").count(), 3);
    assert!(out.took < Duration::from_secs(5), "{:?}", out.took);
    // The work folder cannot be made: the sandbox is killed, not left.
    let f = fixture_with(control, |req| if req.path() == "/process.Process/Start" { bytes(200, stream(b"", b"denied", json!({ "exitCode": 1, "exited": true }))) } else { envd(req) });
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("create_failed"), "{}", out.stdout);
    assert!(f.control.seen().iter().any(|r| r.method == "DELETE" && r.path() == "/sandboxes/isbx01abc"));
}

#[test]
fn exec_streams_output_and_passes_the_exit_code_on() {
    let f = fixture();
    let out = f.plugin.run(&["exec", "--", ID, "sh", "-c", "echo hi; exit-3"]);
    assert_eq!((out.code, out.stdout.as_str(), out.stderr.as_str()), (3, "partial\n", "oops\n"));
    let start = f.envd.seen().into_iter().find(|r| r.path() == "/process.Process/Start").unwrap();
    assert_eq!(started(&start), (format!("{IN_WORK}sh -c 'echo hi; exit-3'"), false));
    assert_eq!(start.header("content-type"), Some("application/connect+json"));
    assert_eq!(start.header("connect-timeout-ms"), Some("115000"));
    hosts_kept_apart(&f);
    let out = f.plugin.run(&["exec", "--", ID, "echo", "ok"]);
    assert_eq!((out.code, out.stdout.as_str(), out.stderr.as_str()), (0, "hello\n", "warn\n"));
    // Killed by a signal: 128 + 9.
    assert_eq!(f.plugin.run(&["exec", "--", ID, "killed"]).code, 137);
}

#[test]
fn exec_gives_stdin_in_pieces_once_the_process_has_started_then_closes_it() {
    let f = fixture();
    let input: Vec<u8> = (0..(2 * 1024 * 1024 + 10)).map(|i| (i % 251) as u8).collect();
    let out = f.plugin.run_with(&["exec", "--", ID, "cat", ">", "f"], Some(&input), &[]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let seen = f.envd.seen();
    let start = seen.iter().find(|r| r.path() == "/process.Process/Start").unwrap();
    assert!(started(start).1, "stdin stays open");
    let pieces: Vec<&Seen> = seen.iter().filter(|r| r.path() == "/process.Process/SendInput").collect();
    assert_eq!(pieces.len(), 3);
    let mut got = Vec::new();
    for piece in &pieces {
        assert_eq!(piece.header("content-type"), Some("application/json"));
        assert_eq!(piece.body["process"]["pid"], 7);
        got.extend(base64::engine::general_purpose::STANDARD.decode(piece.body["input"]["stdin"].as_str().unwrap()).unwrap());
    }
    assert_eq!(got, input);
    let close = seen.iter().position(|r| r.path() == "/process.Process/CloseStdin").expect("stdin closed");
    assert!(seen.iter().rposition(|r| r.path() == "/process.Process/SendInput").unwrap() < close, "closed after the last piece");
    hosts_kept_apart(&f);
    // No stdin: none sent, and the process is told so.
    f.envd.forget();
    f.plugin.run(&["exec", "--", ID, "true"]);
    assert!(!started(f.envd.seen().iter().find(|r| r.path() == "/process.Process/Start").unwrap()).1);
    assert!(f.envd.seen().iter().all(|r| r.path() == "/process.Process/Start"));
}

#[test]
fn stdin_refused_kills_the_process_and_fails_the_command() {
    let f = fixture_with(control, |req| match req.path() {
        // The process waits on stdin: its stream ends once it is killed.
        "/process.Process/Start" => bytes(200, stream(b"", b"", json!({ "exitCode": -1, "status": "signal: killed" }))),
        "/process.Process/SendInput" => Reply::json(400, json!({ "code": "invalid_argument", "message": "stdin is not enabled" })),
        _ => envd(req),
    });
    let out = f.plugin.run_with(&["exec", "--", ID, "cat"], Some(b"data"), &[]);
    assert!(out.code != 0 && out.error_code().is_some(), "{}", out.stdout);
    assert!(f.envd.seen().iter().any(|r| r.path() == "/process.Process/SendSignal" && r.body["signal"] == "SIGNAL_SIGKILL"));
}

#[test]
fn envd_s_refusals_and_broken_streams_are_json_errors() {
    let cases: Vec<(Reply, &str)> = vec![
        (bytes(200, [envelope(0, br#"{"event":{"start":{"pid":7}}}"#), envelope(2, br#"{"error":{"code":"unauthenticated","message":"bad token"}}"#)].concat()), "unauthorized"),
        (bytes(200, [envelope(0, br#"{"event":{"start":{"pid":7}}}"#), envelope(2, br#"{"error":{"code":"not_found","message":"no sandbox"}}"#)].concat()), "not_found"),
        (Reply::json(401, json!({ "code": "unauthenticated", "message": "invalid access token" })), "unauthorized"),
        (Reply::json(429, json!({ "code": "resource_exhausted", "message": "slow down" })), "rate_limited"),
        // A frame whose head says 4 GiB.
        (bytes(200, vec![0, 0xFF, 0xFF, 0xFF, 0xFF, b'{']), "network"),
        // Cut in a frame.
        (bytes(200, envelope(0, br#"{"event":{"start":{"pid":7}}}"#)[..10].to_vec()), "network"),
        // Ended before the command did.
        (bytes(200, [envelope(0, br#"{"event":{"start":{"pid":7}}}"#), envelope(2, b"{}")].concat()), "network"),
        (bytes(200, envelope(0, b"not json")), "network"),
    ];
    for (reply, code) in cases {
        let f = fixture_with(control, move |req| if req.path() == "/process.Process/Start" { reply.clone() } else { envd(req) });
        let out = f.plugin.run(&["exec", "--", ID, "true"]);
        assert_eq!((out.code, out.error_code()), (1, Some(code)), "{}", out.stdout);
    }
}

#[test]
fn a_command_past_its_time_is_stopped_with_its_output_so_far() {
    // envd says the deadline passed.
    let f = fixture_with(control, |req| if req.path() == "/process.Process/Start" { bytes(200, [envelope(0, br#"{"event":{"start":{"pid":7}}}"#), envelope(2, br#"{"error":{"code":"deadline_exceeded","message":"late"}}"#)].concat()) } else { envd(req) });
    let out = f.plugin.run(&["exec", "--", ID, "sleep", "999"]);
    assert_eq!(out.code, 124, "{}", out.stdout);
    assert!(out.stderr.contains("ran past"));
    // envd never answers: the plugin's own budget.
    let f = fixture_with(control, |req| if req.path() == "/process.Process/Start" { Reply::fault(Fault::Stall(Duration::from_secs(10))) } else { envd(req) });
    let out = f.plugin.run_with(&["exec", "--", ID, "sleep", "999"], None, &[("PILL_SANDBOX_E2B_COMMAND_MS", "800")]);
    assert_eq!(out.code, 124, "{}", out.stdout);
    assert!(out.took < Duration::from_secs(5));
}

/// A stand-in that writes its own answers, streamed and slow at will.
struct RawServer {
    url: String,
    seen: Arc<Mutex<Vec<(String, Value)>>>,
}

fn raw_server(respond: impl Fn(&str, &Value, &mut TcpStream) + Send + Sync + 'static) -> RawServer {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let (kept, respond) = (seen.clone(), Arc::new(respond));
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut conn) = conn else { continue };
            let (kept, respond) = (kept.clone(), respond.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(conn.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let target = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                let mut len = 0;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                reader.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                kept.lock().unwrap().push((target.clone(), body.clone()));
                respond(&target, &body, &mut conn);
            });
        }
    });
    RawServer { url, seen }
}

fn answer(conn: &mut TcpStream, extra: &str, body: &str) {
    let _ = write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

#[test]
fn a_process_still_running_at_its_time_is_killed() {
    // envd starts the process, says a little, then nothing more.
    let envd = raw_server(|target, _, conn| {
        if target.ends_with("/Start") {
            let _ = write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: application/connect+json\r\nTransfer-Encoding: chunked\r\n\r\n");
            let mut part = envelope(0, br#"{"event":{"start":{"pid":42}}}"#);
            part.extend(envelope(0, json!({ "event": { "data": { "stdout": b64(b"so far\n") } } }).to_string().as_bytes()));
            let _ = write!(conn, "{:x}\r\n", part.len());
            let _ = conn.write_all(&part);
            let _ = write!(conn, "\r\n");
            let _ = conn.flush();
            std::thread::sleep(Duration::from_secs(6));
        } else {
            answer(conn, "", "{}");
        }
    });
    let control = MockApi::start(control);
    let plugin = Plugin::new(BIN).env("E2B_API_URL", &control.url).env("E2B_SANDBOX_URL", &envd.url).secret("E2B_API_KEY", KEY).never_print(ENVD_TOKEN);
    let out = plugin.run_with(&["exec", "--", ID, "sleep", "999"], None, &[("PILL_SANDBOX_E2B_COMMAND_MS", "1000")]);
    assert_eq!((out.code, out.stdout.as_str()), (124, "so far\n"), "{}", out.stderr);
    assert!(out.took < Duration::from_secs(5), "{:?}", out.took);
    let seen = envd.seen.lock().unwrap().clone();
    let kill = seen.iter().find(|(t, _)| t.ends_with("/SendSignal")).expect("the process killed");
    assert_eq!(kill.1, json!({ "process": { "pid": 42 }, "signal": "SIGNAL_SIGKILL" }));
}

#[test]
fn list_and_count_page_by_e2b_s_next_token_header() {
    let item = |id: &str| json!({ "sandboxID": id, "startedAt": "1970-01-01T00:00:00Z", "cpuCount": 2, "memoryMB": 2048, "state": "running", "metadata": { "pill_thread": "thr_x" } });
    let (one, two) = (item("sbx_a"), item("sbx_b"));
    let server = raw_server(move |target, _, conn| {
        if target.contains("nextToken=p2") {
            answer(conn, "", &json!([two]).to_string());
        } else {
            answer(conn, "X-Next-Token: p2\r\n", &json!([one]).to_string());
        }
    });
    let plugin = Plugin::new(BIN).env("E2B_API_URL", &server.url).secret("E2B_API_KEY", KEY);
    let out = plugin.run(&["count"]);
    assert_eq!(out.json, json!({ "active": 2 }), "{}", out.stdout);
    let out = plugin.run(&["list"]);
    assert_eq!((out.json["next"].as_str(), out.json["sandboxes"][0]["id"].as_str(), out.json["sandboxes"][0]["thread"].as_str()), (Some("p2"), Some("sbx_a"), Some("thr_x")), "{}", out.stdout);
    assert_eq!((out.json["sandboxes"][0]["vcpu"].as_u64(), out.json["sandboxes"][0]["mem_gb"].as_u64()), (Some(2), Some(2)));
    let out = plugin.run(&["list", "--cursor", "p2"]);
    assert_eq!((out.json["next"].clone(), out.json["sandboxes"][0]["id"].as_str()), (Value::Null, Some("sbx_b")));
    let seen = server.seen.lock().unwrap().clone();
    assert!(seen.iter().all(|(t, _)| t.starts_with("/v2/sandboxes?metadata=pill%3D1&state=running&limit=100")), "{seen:?}");
}

#[test]
fn status_stop_kill_and_destroy() {
    let f = fixture();
    assert_eq!(f.plugin.run(&["status", "--", ID]).json, json!({ "id": ID, "state": "running" }));
    assert_eq!(f.plugin.run(&["status", "--", "paused1"]).json, json!({ "id": "paused1", "state": "stopped" }));
    assert_eq!(f.plugin.run(&["status", "--", "gone1"]).error_code(), Some("not_found"));
    // `stop` pauses with memory; one already paused is stopped.
    assert_eq!(f.plugin.run(&["stop", "--", ID]).json, json!({ "id": ID, "state": "stopped" }));
    assert_eq!(f.control.seen().iter().find(|r| r.path().ends_with("/pause")).unwrap().body, json!({ "memory": true }));
    assert_eq!(f.plugin.run(&["stop", "--", "paused1"]).json["state"], "stopped");
    assert_eq!(f.plugin.run(&["stop", "--", "gone1"]).error_code(), Some("not_found"));
    // `destroy` kills it for good, and one gone is done.
    assert_eq!(f.plugin.run(&["destroy", "--", ID]).json, json!({ "id": ID, "state": "destroyed" }));
    assert_eq!(f.plugin.run(&["destroy", "--", "gone1"]).json, json!({ "id": "gone1", "state": "destroyed" }));
    hosts_kept_apart(&f);
}

#[test]
fn kill_pauses_and_never_deletes_so_resume_brings_it_back() {
    let f = fixture();
    assert_eq!(f.plugin.run(&["kill", "--", ID]).json, json!({ "id": ID, "state": "stopped" }));
    let asked: Vec<(String, String)> = f.control.seen().into_iter().map(|r| (r.method.clone(), r.path().to_owned())).collect();
    assert!(asked.contains(&("POST".into(), format!("/sandboxes/{ID}/pause"))), "{asked:?}");
    assert!(!asked.iter().any(|(m, _)| m == "DELETE"), "kill must never delete: {asked:?}");
    // One already paused, gone, or never given is stopped, as asked.
    assert_eq!(f.plugin.run(&["kill", "--", "paused1"]).json, json!({ "id": "paused1", "state": "stopped" }));
    assert_eq!(f.plugin.run(&["kill", "--", "gone1"]).json, json!({ "id": "gone1", "state": "stopped" }));
    assert_eq!(f.plugin.run(&["kill", "--", "bad-format-id"]).json, json!({ "id": "bad-format-id", "state": "stopped" }));
    // The killed sandbox resumes.
    assert_eq!(f.plugin.run(&["resume", "--", ID]).json["state"], "running");
}

#[test]
fn an_id_e2b_could_never_have_given_is_not_found() {
    let f = fixture();
    for cmd in ["status", "resume", "stop"] {
        let out = f.plugin.run(&[cmd, "--", "bad-format-id"]);
        assert_eq!((out.code, out.error_code()), (1, Some("not_found")), "{cmd}: {}", out.stdout);
    }
    assert_eq!(f.plugin.run(&["destroy", "--", "bad-format-id"]).json["state"], "destroyed");
}

#[test]
fn a_killed_sandbox_s_status_is_not_found_never_stopped() {
    let f = fixture();
    let out = f.plugin.run(&["status", "--", "killed1"]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_found")), "{}", out.stdout);
}

#[test]
fn exec_passes_binary_output_through_byte_for_byte() {
    let f = fixture();
    let out = f.plugin.run(&["exec", "--", ID, "binary-out"]);
    let every: Vec<u8> = (0..=255u8).chain((0..=255u8).rev()).collect();
    assert_eq!(out.code, 5);
    assert_eq!(out.raw_stdout, every, "stdout changed");
    assert_eq!(out.stderr, String::from_utf8_lossy(&[0xff, 0xfe, 0x00, b'\n']));
}

#[test]
fn a_paused_sandbox_runs_nothing_until_resumed() {
    let f = fixture();
    let out = f.plugin.run(&["exec", "--", "paused1", "true"]);
    assert_eq!(out.error_code(), Some("sandbox_paused"), "{}", out.stdout);
    assert!(f.envd.seen().is_empty());
    let out = f.plugin.run(&["resume", "--", "paused1"]);
    assert_eq!(out.json, json!({ "id": "paused1", "state": "running" }), "{}", out.stdout);
    let connect = f.control.seen().into_iter().find(|r| r.path() == "/v2/sandboxes/paused1/connect").unwrap();
    assert_eq!(connect.body, json!({ "timeout": 86_400 }));
    assert_eq!(f.plugin.run(&["resume", "--", "gone1"]).error_code(), Some("not_found"));
}

#[test]
fn resume_extends_a_sandbox_by_the_keep_alive_time_pill_asks() {
    let ttl = |f: &Fixture, ttl: Option<&str>| {
        let env: Vec<(&str, &str)> = ttl.map(|t| ("PILL_SANDBOX_TTL_S", t)).into_iter().collect();
        let out = f.plugin.run_with(&["resume", "--", "paused1"], None, &env);
        assert_eq!(out.json, json!({ "id": "paused1", "state": "running" }), "{}", out.stdout);
    };
    // Asked: that time, held within a `--ttl`'s bounds.
    let f = fixture();
    ttl(&f, Some("5400"));
    ttl(&f, Some(" 4500 "));
    ttl(&f, Some("30"));
    ttl(&f, Some("999999"));
    // Not asked, or asked nothing pill could mean: a thread's day.
    ttl(&f, None);
    ttl(&f, Some(""));
    ttl(&f, Some("0"));
    ttl(&f, Some("-5"));
    ttl(&f, Some("soon"));
    assert_eq!(timeouts(&f, "/connect"), [5400, 4500, 60, 86_400, 86_400, 86_400, 86_400, 86_400, 86_400]);
    // On a Hobby account: past its hour is asked again at the hour; within
    // it, asked as is.
    let f = fixture_with(hobby, envd);
    ttl(&f, Some("5400"));
    ttl(&f, Some("1800"));
    ttl(&f, None);
    assert_eq!(timeouts(&f, "/connect"), [5400, 3600, 1800, 86_400, 3600]);
}

#[test]
fn a_thread_s_sandbox_woken_for_a_job_keeps_its_day() {
    // A job a member let run in a thread's paused sandbox wakes it with
    // the job's keep-alive time: the thread's day is kept, never cut.
    let f = fixture();
    let out = f.plugin.run_with(&["resume", "--", "thread1"], None, &[("PILL_SANDBOX_TTL_S", "4500")]);
    assert_eq!(out.json, json!({ "id": "thread1", "state": "running" }), "{}", out.stdout);
    assert_eq!(timeouts(&f, "/connect"), [86_400]);
    // Looked at first, with the key alone, then woken.
    let asked: Vec<(String, String)> = f.control.seen().iter().map(|r| (r.method.clone(), r.path().to_owned())).collect();
    assert_eq!(asked, [("GET".to_owned(), "/sandboxes/thread1".to_owned()), ("POST".to_owned(), "/v2/sandboxes/thread1/connect".to_owned())]);
    // Nothing asked: a day as ever.
    let f = fixture();
    f.plugin.run(&["resume", "--", "thread1"]);
    assert_eq!(timeouts(&f, "/connect"), [86_400]);
    // A kept job's, asked: the job's time.
    let f = fixture();
    f.plugin.run_with(&["resume", "--", "job1"], None, &[("PILL_SANDBOX_TTL_S", "4500")]);
    assert_eq!(timeouts(&f, "/connect"), [4500]);
    // One that cannot be read: the time asked, and `connect` says it is gone.
    let f = fixture();
    let out = f.plugin.run_with(&["resume", "--", "gone1"], None, &[("PILL_SANDBOX_TTL_S", "4500")]);
    assert_eq!(out.error_code(), Some("not_found"), "{}", out.stdout);
    assert_eq!(timeouts(&f, "/connect"), [4500]);
    hosts_kept_apart(&f);
}

#[test]
fn a_kept_job_s_sandbox_woken_with_no_time_asked_keeps_its_own() {
    // A member's wake in Settings asks no time: the sandbox's own `--ttl`
    // again, never a thread's day.
    let f = fixture();
    let out = f.plugin.run(&["resume", "--", "stopped1"]);
    assert_eq!(out.json, json!({ "id": "stopped1", "state": "running" }), "{}", out.stdout);
    assert_eq!(timeouts(&f, "/connect"), [4500]);
    // Running already: no more than it has left.
    let f = fixture();
    f.plugin.run(&["resume", "--", "job1"]);
    let asked = timeouts(&f, "/connect");
    assert!(asked.len() == 1 && (1790..=1800).contains(&asked[0]), "{asked:?}");
    // One that cannot be read: a day, and `connect` says it is gone.
    let f = fixture();
    assert_eq!(f.plugin.run(&["resume", "--", "gone1"]).error_code(), Some("not_found"));
    assert_eq!(timeouts(&f, "/connect"), [86_400]);
    hosts_kept_apart(&f);
}

#[test]
fn endpoint_keeps_a_thread_s_day_and_never_stretches_a_kept_job_s_sandbox() {
    let f = fixture();
    // A kept job's sandbox with half an hour left: a preview asks no more.
    let out = f.plugin.run(&["endpoint", "--port", "8080", "--", "job1"]);
    assert_eq!((out.json["url"].as_str(), out.json["public"].as_bool()), (Some("https://8080-job1.e2b.test"), Some(false)), "{}", out.stdout);
    let asked = timeouts(&f, "/connect");
    assert!(asked.len() == 1 && (1790..=1800).contains(&asked[0]), "{asked:?}");
    // A thread's: its day, as before.
    let out = f.plugin.run(&["endpoint", "--port", "8080", "--", "thread1"]);
    assert_eq!(out.json["headers"]["e2b-traffic-access-token"], TRAFFIC, "{}", out.stdout);
    assert_eq!(timeouts(&f, "/connect")[1..], [86_400]);
    hosts_kept_apart(&f);
}

#[test]
fn endpoint_extends_an_older_thread_s_sandbox_and_floors_a_lapsed_job_s() {
    let f = fixture();
    for id in ["old1", "oldpause1", "oldkill1", "lapsed1"] {
        let out = f.plugin.run(&["endpoint", "--port", "8080", "--", id]);
        assert_eq!(out.json["url"].as_str(), Some(format!("https://8080-{id}.e2b.test").as_str()), "{}", out.stdout);
    }
    let asked = timeouts(&f, "/connect");
    // Made before the marks, lifecycle unsaid or `pause`: a thread's day,
    // so a reconnect still extends it.
    assert_eq!(asked[..2], [86_400, 86_400], "{asked:?}");
    // Lifecycle `kill`: a job's, its time left and no more.
    assert!((890..=900).contains(&asked[2]), "{asked:?}");
    // A job's running past its end: the least, never its whole `--ttl`.
    assert_eq!(asked[3], 60, "{asked:?}");
    hosts_kept_apart(&f);
}

#[test]
fn a_job_s_wake_keeps_an_older_thread_s_day_when_its_lifecycle_says_so() {
    let wake = |id: &str| {
        let f = fixture();
        let out = f.plugin.run_with(&["resume", "--", id], None, &[("PILL_SANDBOX_TTL_S", "4500")]);
        assert_eq!(out.json, json!({ "id": id, "state": "running" }), "{}", out.stdout);
        hosts_kept_apart(&f);
        timeouts(&f, "/connect")
    };
    // Paused at its time (`pause`): a thread's, its day kept.
    assert_eq!(wake("oldpause1"), [86_400]);
    // Killed at its time (`kill`), or saying neither: the time asked.
    assert_eq!(wake("oldkill1"), [4500]);
    assert_eq!(wake("old1"), [4500]);
}

#[test]
fn a_snapshot_taken_with_its_agent_silent_resumes_from_disk() {
    let f = fixture_with(
        |req| {
            if req.path() == "/v2/sandboxes/paused1/connect" && req.body.get("memory").is_none() {
                return Reply::json(409, json!({ "code": 409, "error_code": "sandbox_snapshot_guest_agent_unresponsive", "message": "resume with memory false" }));
            }
            control(req)
        },
        envd,
    );
    let out = f.plugin.run(&["resume", "--", "paused1"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    let bodies: Vec<Value> = f.control.seen().into_iter().filter(|r| r.path().ends_with("/connect")).map(|r| r.body).collect();
    assert_eq!(bodies, [json!({ "timeout": 86_400 }), json!({ "timeout": 86_400, "memory": false })]);
}

#[test]
fn a_private_endpoint_carries_its_traffic_token_as_a_header() {
    let f = fixture();
    let out = f.plugin.run(&["endpoint", "--port", "9487", "--", ID]);
    assert_eq!(
        out.json,
        json!({ "url": "https://9487-isbx01abc.e2b.test", "port": 9487, "public": false, "headers": { "e2b-traffic-access-token": TRAFFIC }, "lifetime": "until_stopped" }),
        "{}",
        out.stdout
    );
    assert!(!out.stderr.contains(TRAFFIC));
    // Options after the id too; `--public` on a private sandbox is still private.
    let out = f.plugin.run(&["endpoint", "--", ID, "--port", "80", "--public"]);
    assert_eq!((out.json["public"].as_bool(), out.json["headers"]["e2b-traffic-access-token"].as_str()), (Some(false), Some(TRAFFIC)));
    hosts_kept_apart(&f);
    // `connect` always asks a thread's day, never bodyless (E2B's 300 s).
    let bodies: Vec<Value> = f.control.seen().into_iter().filter(|r| r.path().ends_with("/connect")).map(|r| r.body).collect();
    assert_eq!(bodies, [json!({ "timeout": 86_400 }), json!({ "timeout": 86_400 })]);
    // On a Hobby account, the hour it allows.
    let f = fixture_with(hobby, envd);
    let out = f.plugin.run(&["endpoint", "--port", "9487", "--", ID]);
    assert_eq!(out.json["headers"]["e2b-traffic-access-token"], TRAFFIC, "{}", out.stdout);
    assert_eq!(timeouts(&f, "/connect"), [86_400, 3600]);
    let out = f.plugin.run(&["resume", "--", "paused1"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    assert_eq!(timeouts(&f, "/connect"), [86_400, 3600, 86_400, 3600]);
}

/// v1.4: a job's link ends with its sandbox's time, as E2B says it, else
/// as `connect` was given; a thread's is extended by every later one, so it
/// says no time, only that it lasts until the sandbox stops.
#[test]
fn only_a_job_s_endpoint_says_when_it_ends() {
    let endpoint = |f: &Fixture, id: &str| {
        let out = f.plugin.run(&["endpoint", "--port", "8080", "--", id]);
        assert_eq!((out.code, out.json["public"].as_bool()), (0, Some(false)), "{id}: {}", out.stdout);
        out.json
    };
    let runs_out_in = |said: &Value, s: i64| {
        let left = said["expires_at"].as_i64().unwrap() / 1000 - now_s();
        assert!((s - 60..=s).contains(&left), "{left} of {s}");
        assert_eq!(said["lifetime"], "ttl", "{said}");
    };
    let f = fixture();
    for id in ["thread1", "oldpause1", "old1"] {
        let said = endpoint(&f, id);
        assert!(said.get("expires_at").is_none() && said["lifetime"] == "until_stopped", "{id}: {said}");
    }
    // `connect` says no `endAt`: the time it was asked, never a lapsed one.
    for (id, s) in [("job1", 1800), ("oldkill1", 900), ("lapsed1", 60)] {
        runs_out_in(&endpoint(&f, id), s);
    }
    // `connect` says one: that, whatever was asked; a thread's still none.
    let ends = now_s() + 5000;
    let says_when = move |req: &Seen| {
        if req.path().ends_with("/connect") {
            let id = req.path().split('/').nth(3).unwrap().to_owned();
            return Reply::json(201, json!({ "sandboxID": id, "templateID": "base", "clientID": "c", "envdVersion": "0.2.0", "envdAccessToken": ENVD_TOKEN, "trafficAccessToken": TRAFFIC, "domain": "e2b.test", "endAt": ends }));
        }
        control(req)
    };
    let f = fixture_with(says_when, envd);
    let said = endpoint(&f, "job1");
    assert_eq!((said["expires_at"].as_i64(), said["lifetime"].as_str()), (Some(ends * 1000), Some("ttl")), "{said}");
    assert!(endpoint(&f, "thread1").get("expires_at").is_none());
    // On a Hobby account, the hour a job's longer time is cut to.
    let long = |req: &Seen| {
        if (req.method.as_str(), req.path()) == ("GET", "/sandboxes/job1") {
            let mut d = detail("job1", "running", true);
            d["metadata"]["pill_ttl_s"] = json!("7200");
            d["endAt"] = json!(now_s() + 7000);
            return Reply::json(200, d);
        }
        hobby(req)
    };
    let f = fixture_with(long, envd);
    runs_out_in(&endpoint(&f, "job1"), 3600);
}

#[test]
fn a_sandbox_open_to_all_is_never_called_private() {
    let f = fixture();
    let out = f.plugin.run(&["endpoint", "--port", "8080", "--", "open1"]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_private")), "{}", out.stdout);
    assert!(!out.stdout.contains("https://"), "no URL printed: {}", out.stdout);
    let out = f.plugin.run(&["endpoint", "--port", "8080", "--public", "--", "open1"]);
    assert_eq!(out.json, json!({ "url": "https://8080-open1.e2b.test", "port": 8080, "public": true }), "{}", out.stdout);
    for bad in ["0", "65536", "x"] {
        assert_eq!(f.plugin.run(&["endpoint", "--port", bad, "--", ID]).error_code(), Some("invalid_input"));
    }
}

#[test]
fn a_traffic_token_is_never_shown_on_failure() {
    // `connect` gives the token, then an answer pill cannot use.
    let f = fixture_with(
        |req| match req.path() {
            "/sandboxes/weird1" => Reply::json(200, json!({ "sandboxID": "we ird", "state": "running", "network": { "allowPublicTraffic": false } })),
            "/v2/sandboxes/weird1/connect" => Reply::json(200, json!({ "sandboxID": "we ird", "trafficAccessToken": TRAFFIC })),
            _ => control(req),
        },
        envd,
    );
    let out = f.plugin.run(&["endpoint", "--port", "80", "--", "weird1"]);
    assert_eq!(out.error_code(), Some("bad_answer"), "{}", out.stdout);
}

#[test]
fn sync_unpacks_the_sandbox_s_work() {
    let mut tar = Vec::new();
    let data = b"hello from e2b\n";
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
    tar.extend_from_slice(&h);
    tar.extend_from_slice(data);
    tar.resize(tar.len() + (512 - data.len() % 512) % 512 + 1024, 0);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    let packed = b64(&gz.finish().unwrap());
    // Base64 in lines, as `base64` prints it.
    let lines: Vec<u8> = packed.as_bytes().chunks(76).flat_map(|c| [c, &b"\n"[..]].concat()).collect();
    let f = fixture_with(control, move |req| if req.path() == "/process.Process/Start" && started(req).0.contains("tar -C") { bytes(200, stream(&lines, b"", json!({ "exited": true }))) } else { envd(req) });
    let to = scratch("sync");
    let out = f.plugin.run(&["sync", "--to", to.to_str().unwrap(), "--", ID]);
    assert_eq!((out.code, out.json["files"].as_u64()), (0, Some(1)), "{}", out.stdout);
    assert_eq!(std::fs::read(to.join("a.txt")).unwrap(), data);
    // Packing that fails is `sync_failed`, never a short tree.
    let f = fixture_with(control, |req| if req.path() == "/process.Process/Start" { bytes(200, stream(b"", b"tar: disk full", json!({ "exitCode": 2, "exited": true }))) } else { envd(req) });
    let out = f.plugin.run(&["sync", "--to", scratch("sync-fail").to_str().unwrap(), "--", ID]);
    assert_eq!(out.error_code(), Some("sync_failed"), "{}", out.stdout);
}

#[test]
fn a_json_credential_names_the_domain_and_is_never_shown() {
    let f = fixture_with(|req| if req.path() == "/sandboxes/isbx01abc" { let mut d = detail(ID, "running", false); d.as_object_mut().unwrap().remove("domain"); Reply::json(200, d) } else { control(req) }, envd);
    let credential = format!(r#"{{"api_key":"{KEY}","domain":"eu.e2b.test"}}"#);
    let plugin = Plugin::new(BIN).env("E2B_API_URL", &f.control.url).env("E2B_SANDBOX_URL", &f.envd.url).secret("PILL_SANDBOX_CREDENTIAL", &credential).never_print(KEY);
    let out = plugin.run(&["endpoint", "--public", "--port", "3000", "--", ID]);
    assert_eq!(out.json["url"], "https://3000-isbx01abc.eu.e2b.test", "{}", out.stdout);
    assert_eq!(f.control.seen()[0].header("x-api-key"), Some(KEY));
    let out = Plugin::new(BIN).env("E2B_API_URL", &f.control.url).secret("PILL_SANDBOX_CREDENTIAL", r#"{"api_key":"k3y-not-shown","domain":"https://x"}"#).run(&["status", "--", ID]);
    assert_eq!((out.code, out.error_code()), (1, Some("no_credential")), "{}", out.stdout);
    let out = Plugin::new(BIN).env("E2B_API_URL", &f.control.url).run(&["status", "--", ID]);
    assert_eq!(out.error_code(), Some("no_credential"));
}

#[test]
fn values_are_checked_before_anything_is_asked() {
    let f = fixture();
    for (args, code) in [
        (vec!["create", "--image", "default", "--thread", "t", "--size", "huge"], "invalid_input"),
        (vec!["create", "--image", "default", "--thread", "t", "--vcpu", "0"], "invalid_input"),
        (vec!["create", "--image", "default", "--thread", "t", "--ram-gb", "33"], "invalid_input"),
        (vec!["create", "--image", "default", "--thread", "t", "--inbound", "closed"], "bad_args"),
        (vec!["create", "--image", "default", "--thread", "t", "--from", "base"], "bad_args"),
        (vec!["create", "--thread", "t"], "bad_args"),
        (vec!["zap"], "unknown_command"),
    ] {
        let out = f.plugin.run(&args);
        assert_eq!((out.code, out.error_code()), (2, Some(code)), "{args:?}: {}", out.stdout);
    }
    let out = f.plugin.run(&["warm", "list"]);
    assert_eq!((out.code, out.error_code()), (3, Some("unsupported")));
    assert!(f.control.seen().is_empty() && f.envd.seen().is_empty());
}

#[test]
fn e2b_passes_the_sdk_conformance_checks() {
    let f = fixture();
    conformance::ids_are_checked_first(&f.plugin, &f.control, &["status", "stop", "kill", "destroy", "resume", "exec", "sync", "endpoint"]);
    assert!(f.envd.seen().is_empty());
    // A v1.2 provider: 402 is `payment_required`, 429 `rate_limited`.
    conformance::refusals_are_json(&f.plugin, &f.control, &["status", "--", ID], true);
    conformance::refusals_are_json(&f.plugin, &f.control, &["create", "--image", "default", "--thread", "t"], true);
    conformance::broken_answers_are_json(&f.plugin, &f.control, &["status", "--", ID]);
    conformance::broken_answers_are_json(&f.plugin, &f.envd, &["exec", "--", ID, "true"]);
    conformance::no_secret_is_echoed(&f.plugin, &f.control, &["status", "--", ID]);
    conformance::no_secret_is_echoed(&f.plugin, &f.control, &["create", "--image", "default", "--thread", "t"]);
    // envd echoes the sandbox's token back: never shown.
    conformance::no_secret_is_echoed(&f.plugin, &f.envd, &["exec", "--", ID, "true"]);
    conformance::answers_within_its_time(&f.plugin, &f.control, &["resume", "--", ID], 5);
}

#[test]
fn a_failed_sandbox_that_cannot_be_killed_is_starting() {
    let refuses = |req: &Seen| if req.method == "DELETE" { Reply::json(403, json!({ "code": 403, "message": "not now" })) } else { control(req) };
    let f = fixture_with(refuses, |req| if req.path() == "/process.Process/Start" { bytes(200, stream(b"", b"denied", json!({ "exitCode": 1, "exited": true }))) } else { envd(req) });
    let out = f.plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, &out.json), (0, &json!({ "id": ID, "state": "starting", "image": "default" })), "{}", out.stdout);
    assert!(out.stderr.contains("could not be deleted, and is said to be starting"), "{}", out.stderr);
    assert!(f.control.seen().iter().any(|r| r.method == "DELETE" && r.path() == "/sandboxes/isbx01abc"));
}
