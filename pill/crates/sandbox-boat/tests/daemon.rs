//! v1.7: `pill-sandbox-boat daemon`, and `create --endpoint-port`, against a
//! stand-in boat.dev.

use pill_sandbox_sdk::testing::{conformance, Daemon, MockApi, Plugin, Reply, Seen};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KEY: &str = "boat_daemon_test_9f8e7d6c";
const URL_TOKEN: &str = "urltok_1029384756";
const PORT: u16 = 41932;
/// Far longer than any test may wait for an answer that is to come at once.
const HANGS: Duration = Duration::from_secs(40);

/// What the stand-in does otherwise than it should.
#[derive(Default)]
struct World {
    /// What a sandbox made reads until it is looked at, and then.
    made: Option<&'static str>,
    looks: Option<&'static str>,
    /// What a create is answered.
    create: Option<Reply>,
    /// What `POST /host` answers.
    host: Option<Reply>,
    /// What moving a sandbox's auto-stop on answers, and deleting one.
    patch: Option<Reply>,
    delete: Option<Reply>,
    /// How long a request whose target ends so takes.
    slow: Vec<(&'static str, Duration)>,
}

type Shared = Arc<Mutex<World>>;

fn answer(world: &Shared, req: &Seen) -> Reply {
    let (method, path) = (req.method.as_str(), req.path().to_owned());
    let slow = world.lock().unwrap().slow.iter().find(|(end, _)| format!("{method} {path}").ends_with(end)).map(|(_, d)| *d);
    if let Some(slow) = slow {
        std::thread::sleep(slow);
    }
    let w = world.lock().unwrap();
    match (method, path.trim_start_matches('/').split('/').collect::<Vec<_>>().as_slice()) {
        ("GET", ["sandboxes"]) => Reply::json(200, json!({ "sandboxes": [{ "id": "sbx_1", "state": "running", "type": "small" }], "pageInfo": { "hasMore": false } })),
        ("POST", ["sandboxes"]) if w.create.is_some() => w.create.clone().unwrap(),
        ("POST", ["sandboxes"]) => Reply::json(201, json!({ "id": "sbx_new", "state": w.made.unwrap_or("running") })),
        ("GET", ["sandboxes", id @ ("sbx_1" | "sbx_new")]) => Reply::json(200, json!({ "id": id, "state": w.looks.unwrap_or("running") })),
        ("PATCH", ["sandboxes", _]) if w.patch.is_some() => w.patch.clone().unwrap(),
        ("DELETE", ["sandboxes", _]) if w.delete.is_some() => w.delete.clone().unwrap(),
        ("PATCH" | "DELETE", ["sandboxes", "sbx_1" | "sbx_new"]) => Reply::json(200, json!({})),
        ("POST", ["sandboxes", "sbx_1", "stop"]) => Reply::json(200, json!({})),
        ("POST", ["sandboxes", "sbx_1" | "sbx_new", "commands"]) => {
            let line = req.body["command"].as_str().unwrap_or("");
            let stdout = if line.contains("tar -C") { String::new() } else { format!("{line}|{}", req.body["stdin"].as_str().unwrap_or("")) };
            Reply::json(200, json!({ "exitCode": if line.contains("exit 7") { 7 } else { 0 }, "stdout": stdout, "stderr": "é\n" }))
        }
        ("POST", ["sandboxes", "sbx_1" | "sbx_new", "host"]) => {
            w.host.clone().unwrap_or_else(|| Reply::json(200, json!({ "url": format!("https://p.boat.example/?_token={URL_TOKEN}"), "access": "private", "isProtected": true })))
        }
        ("GET", ["saved-snapshots"]) => Reply::json(200, json!({ "snapshots": [{ "name": "base", "snapshotId": "11111111-2222-3333-4444-555555555555", "status": "ready" }] })),
        ("GET" | "POST", ["saved-snapshots", ..]) if method == "POST" || path.ends_with("/fresh") => {
            if method == "GET" {
                return Reply::error(404, "not_found", "no such snapshot");
            }
            Reply::json(200, json!({ "snapshot": { "name": "fresh", "snapshotId": "s2", "status": "ready" } }))
        }
        ("DELETE", ["saved-snapshots", "base"]) => Reply::json(200, json!({})),
        _ => Reply::error(404, "sandbox_not_found", "no such sandbox"),
    }
}

fn plugin(mock: &MockApi) -> Plugin {
    Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-boat")).env("BOAT_API_URL", &mock.url).env("PILL_SANDBOX_BOAT_POLL_MS", "10").secret("BOAT_API_KEY", KEY).never_print_on_failure(URL_TOKEN)
}

fn boat() -> (MockApi, Plugin, Shared) {
    let world = Shared::default();
    let shared = world.clone();
    let mock = MockApi::start_kept(Duration::from_secs(60), move |req| answer(&shared, req));
    let plugin = plugin(&mock);
    (mock, plugin, world)
}

fn on(id: &str) -> Value {
    json!({ "sandbox_id": id })
}

fn asked(mock: &MockApi, what: &str) -> usize {
    mock.seen().iter().filter(|r| format!("{} {}", r.method, r.path()).ends_with(what)).count()
}

/// Waits until the stand-in is asked `what` once more than `before` times.
fn until_asked(mock: &MockApi, what: &str, before: usize) {
    let since = Instant::now();
    while asked(mock, what) <= before {
        assert!(since.elapsed() < HANGS, "never asked {what}: {:?}", mock.seen());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn create(endpoint: bool) -> Value {
    let mut params = json!({ "image": "default", "thread": "thr_1" });
    if endpoint {
        params["endpoint_port"] = json!(PORT);
    }
    params
}

const CREATE: [&str; 7] = ["create", "--image", "default", "--thread", "thr_1", "--endpoint-port", "41932"];

/// Cancels `id` and gives its answer, which comes at once.
fn let_go(daemon: &mut Daemon, id: u64) -> Value {
    let since = Instant::now();
    daemon.cancel(id);
    let said = daemon.answer(id);
    assert!(since.elapsed() < Duration::from_secs(10), "answered after {:?}", since.elapsed());
    said
}

#[test]
fn a_daemon_starts_with_a_key_boat_dev_takes_alone() {
    let (mock, plugin, _) = boat();
    let keyless = Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-boat")).env("BOAT_API_URL", &mock.url);
    conformance::a_daemon_needs_its_key(&keyless, &plugin, &mock);
    let out = plugin.run(&["daemon", "--now"]);
    assert_eq!((out.code, out.error_code()), (2, Some("bad_args")));
}

#[test]
fn a_daemon_does_what_its_commands_do() {
    let (_mock, plugin, _) = boat();
    let to = std::env::temp_dir().join(format!("pill-sandbox-boat-daemon-{}", std::process::id()));
    let to = to.to_str().unwrap();
    let exec = |command: &[&str]| json!({ "sandbox_id": "sbx_1", "command": command });
    let mut with_stdin = exec(&["cat"]);
    with_stdin["stdin_b64"] = json!("aGkgdGhlcmU=");
    let mut not_text = exec(&["cat"]);
    not_text["stdin_b64"] = json!("//8=");
    let with = |more: Value| {
        let mut params = on("sbx_1");
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        params
    };
    conformance::a_daemon_answers_as_commands_do(
        &plugin,
        &[
            (&CREATE, None, "create", create(true)),
            (&["create", "--image", "large", "--thread", "t", "--ttl", "900", "--isolated", "--job", "job_1", "--ephemeral"], None, "create", json!({ "image": "large", "thread": "t", "ttl": 900, "isolated": true, "job": "job_1", "ephemeral": true, "gpu": "T4" })),
            (&["create", "--image", "x", "--thread", "t", "--size", "huge"], None, "create", json!({ "image": "x", "thread": "t", "size": "huge" })),
            (&["status", "--", "sbx_1"], None, "status", on("sbx_1")),
            (&["status", "--", "sbx_none"], None, "status", on("sbx_none")),
            (&["status", "--", "-rf"], None, "status", on("-rf")),
            (&["exec", "--", "sbx_1", "sh", "-c", "exit 7"], None, "exec", exec(&["sh", "-c", "exit 7"])),
            (&["exec", "--", "sbx_1", "cat"], Some(b"hi there"), "exec", with_stdin),
            (&["exec", "--", "sbx_1", "cat"], Some(b"\xff\xff"), "exec", not_text),
            (&["exec", "--", "sbx_1"], None, "exec", exec(&[])),
            (&["endpoint", "--", "sbx_1", "--port", "41932"], None, "endpoint", with(json!({ "port": 41932 }))),
            (&["resume", "--", "sbx_1"], None, "resume", on("sbx_1")),
            (&["stop", "--", "sbx_1"], None, "stop", on("sbx_1")),
            (&["kill", "--", "sbx_none"], None, "kill", on("sbx_none")),
            (&["sync", "--to", to, "--", "sbx_1"], None, "sync", with(json!({ "to": to }))),
            (&["destroy", "--", "sbx_1"], None, "destroy", on("sbx_1")),
            (&["list"], None, "list", json!({})),
            (&["count"], None, "count", json!({})),
            (&["warm", "list"], None, "warm_list", json!({})),
            (&["warm", "save", "--name", "fresh", "--", "sbx_1"], None, "warm_save", with(json!({ "name": "fresh" }))),
            (&["warm", "delete", "--name", "base"], None, "warm_delete", json!({ "name": "base" })),
            // Declared by none of its `describe`.
            (&["endpoint-revoke", "--", "sbx_1", "--port", "80"], None, "endpoint_revoke", with(json!({ "port": 80 }))),
            (&["upload-tar", "--", "sbx_1", "--dest", "/w", "--file", "/no/such/archive"], None, "upload_tar", with(json!({ "dest": "/w", "source_path": "/no/such/archive" }))),
            (&["upload-tar", "--", "sbx_1", "--dest", "w", "--file", "/t"], None, "upload_tar", with(json!({ "dest": "w", "source_path": "/t" }))),
            (&["upload-tar", "--", "sbx_1", "--dest", "/w", "--file", "/t", "--compression", "zstd"], None, "upload_tar", with(json!({ "dest": "/w", "compression": "zstd", "source_path": "/t" }))),
        ],
    );
    let _ = std::fs::remove_dir_all(to);
}

#[test]
fn a_daemon_says_no_key_of_a_boat_dev_that_breaks() {
    let (mock, plugin, _) = boat();
    conformance::a_daemon_outlives_a_broken_api(&plugin, &mock, "status", &on("sbx_1"));
}

#[test]
fn many_commands_share_connections_and_none_waits_for_another() {
    let (mock, plugin, world) = boat();
    let mut daemon = plugin.daemon();
    world.lock().unwrap().slow.push(("/commands", HANGS));
    let running = daemon.send("exec", json!({ "sandbox_id": "sbx_1", "command": ["sleep", "99"] }), 120_000);
    until_asked(&mock, "/commands", 0);
    for _ in 0..30 {
        let id = daemon.send("status", on("sbx_1"), 30_000);
        assert_eq!(daemon.next_answer(), json!({ "id": id, "ok": true, "result": { "id": "sbx_1", "state": "running" } }));
    }
    assert!(mock.connections() < 15, "{} connections for 32 requests", mock.connections());
    assert_eq!(daemon.ask("ping", json!({}))["result"], json!({}));
    // Let go of, the command is answered at once, and the rest go on.
    assert_eq!(let_go(&mut daemon, running)["error"]["code"], "cancelled");
    daemon.cancel(running);
    assert_eq!(daemon.ask("status", on("sbx_1"))["ok"], true);
    assert_eq!(daemon.close(), (0, vec![], String::new()));
}

#[test]
fn a_request_s_time_and_keep_alive_are_a_command_s() {
    let (mock, plugin, world) = boat();
    let mut daemon = plugin.daemon();
    let mut resume = on("sbx_1");
    resume["ttl_s"] = json!(900);
    assert_eq!(daemon.ask("resume", resume)["result"]["state"], "running");
    assert_eq!(mock.seen().iter().rev().find(|r| r.method == "PATCH").unwrap().body["ttlSeconds"], 900);
    // Answered 3 seconds before its time runs out, whatever it is asked.
    world.lock().unwrap().slow.push(("/sbx_1", HANGS));
    for method in ["status", "resume", "destroy"] {
        let since = Instant::now();
        let id = daemon.send(method, on("sbx_1"), 5_000);
        assert_eq!(daemon.answer(id)["ok"], false, "{method}");
        assert!(since.elapsed() < Duration::from_secs(5), "{method} took {:?}", since.elapsed());
    }
}

/// Many `resume`s share one stderr: each warning names its sandbox, on one
/// line, and one nobody waits for any more has none.
#[test]
fn an_auto_stop_not_moved_on_is_said_with_its_sandbox() {
    let (mock, plugin, world) = boat();
    let resume = |id: &str| json!({ "sandbox_id": id, "ttl_s": 900 });
    world.lock().unwrap().patch = Some(Reply::error(500, "oops", &format!("no\n  room\r\nfor {KEY}")));
    let mut daemon = plugin.daemon();
    let asked_of = ["sbx_1", "sbx_new"].map(|id| (id, daemon.send("resume", resume(id), 60_000)));
    for (id, request) in asked_of {
        assert_eq!(daemon.answer(request)["result"], json!({ "id": id, "state": "running" }));
    }
    let (code, late, stderr) = daemon.close();
    let mut said: Vec<&str> = stderr.lines().collect();
    said.sort_unstable();
    assert_eq!((code, late), (0, vec![]));
    assert_eq!(said, ["sbx_1", "sbx_new"].map(|id| format!("warning: sandbox {id}'s auto-stop was not moved on: boat.dev answered 500 (oops): no room for [redacted]")));

    mock.forget();
    world.lock().unwrap().slow.push(("PATCH /sandboxes/sbx_1", HANGS));
    let mut daemon = plugin.daemon();
    let id = daemon.send("resume", resume("sbx_1"), 60_000);
    until_asked(&mock, "PATCH /sandboxes/sbx_1", 0);
    assert_eq!(let_go(&mut daemon, id)["result"]["state"], "running");
    assert_eq!(daemon.close(), (0, vec![], String::new()));
}

/// A sandbox that failed and cannot be deleted is answered with its id, which
/// `list` would never show, and why on stderr.
#[test]
fn a_failed_sandbox_that_cannot_be_deleted_is_said() {
    let (mock, plugin, world) = boat();
    {
        let mut w = world.lock().unwrap();
        w.made = Some("error");
        w.delete = Some(Reply::error(500, "oops", "not\nnow"));
    }
    let mut daemon = plugin.daemon();
    assert_eq!(daemon.ask("create", create(true))["result"], json!({ "id": "sbx_new", "state": "starting", "image": "default" }));
    let (_, _, stderr) = daemon.close();
    assert_eq!(stderr, "warning: sandbox sbx_new failed and could not be deleted, and is said to be starting: boat.dev's sandbox sbx_new did not start (it is error); its delete: boat.dev answered 500 (oops): not now\n");
    assert_eq!(asked(&mock, "POST /sandboxes"), 1, "no fresh one is asked beside it");
}

#[test]
fn create_answers_with_the_address_of_the_port_asked() {
    let (mock, plugin, _) = boat();
    let is = json!({ "id": "sbx_new", "state": "running", "image": "default", "endpoint": { "url": format!("https://p.boat.example/?_token={URL_TOKEN}"), "port": PORT, "public": false } });
    assert_eq!(plugin.run(&CREATE).json, is);
    assert_eq!(mock.seen().last().unwrap().body, json!({ "port": PORT, "localhost": true, "public": false }));
    assert_eq!(plugin.daemon().ask("create", create(true))["result"], is);
    // Not asked for, none is opened.
    let hosted = asked(&mock, "/host");
    assert_eq!(plugin.daemon().ask("create", create(false))["result"], json!({ "id": "sbx_new", "state": "running", "image": "default" }));
    assert_eq!(asked(&mock, "/host"), hosted);
}

#[test]
fn a_port_that_is_none_is_refused_before_anything_is_made() {
    let (mock, plugin, _) = boat();
    for port in ["0", "65536", "x", "-1", ""] {
        let out = plugin.run(&["create", "--image", "default", "--thread", "t", "--endpoint-port", port]);
        assert_eq!((out.code, out.error_code()), (2, Some("invalid_input")), "{port:?}: {}", out.stdout);
        assert!(out.json["error"]["message"].as_str().unwrap().contains("--endpoint-port"), "{}", out.stdout);
    }
    assert!(mock.seen().is_empty());
}

/// A sandbox whose address cannot be opened is kept, with why.
#[test]
fn a_sandbox_made_is_said_though_its_address_is_not() {
    let (mock, plugin, world) = boat();
    let mut daemon = plugin.daemon();
    for (host, code) in [
        (Reply::error(500, "oops", &format!("could not host https://p.boat.example/?_token={URL_TOKEN}")), "oops"),
        (Reply::error(401, "unauthorized", "no"), "unauthorized"),
        (Reply::json(200, json!({ "url": format!("https://p.boat.example/?_token={URL_TOKEN}"), "access": "public" })), "not_private"),
        (Reply::json(200, json!({ "url": "http://p.boat.example/" })), "bad_answer"),
    ] {
        world.lock().unwrap().host = Some(host);
        let out = plugin.run(&CREATE);
        assert_eq!(out.code, 0, "{}", out.stdout);
        for said in [out.json, daemon.ask("create", create(true))["result"].clone()] {
            assert_eq!((said["id"].as_str(), said["state"].as_str(), said["endpoint_error"]["code"].as_str()), (Some("sbx_new"), Some("running"), Some(code)), "{said}");
            assert!(said.get("endpoint").is_none() && !said.to_string().contains(URL_TOKEN), "{said}");
        }
    }
    assert_eq!(asked(&mock, "DELETE /sandboxes/sbx_new"), 0);
}

/// Still starting as its time runs out, it is said so, with its id.
#[test]
fn a_sandbox_still_starting_is_said_with_its_id() {
    let (mock, plugin, world) = boat();
    let reads = |made, looks| {
        let mut w = world.lock().unwrap();
        (w.made, w.looks) = (made, looks);
    };
    reads(Some("provisioning"), Some("starting"));
    let is = json!({ "id": "sbx_new", "state": "starting", "image": "default" });
    let out = plugin.run_with(&CREATE, None, &[("PILL_SANDBOX_TIMEOUT_S", "5")]);
    assert_eq!((out.code, out.json), (0, is.clone()));
    let mut daemon = plugin.daemon();
    let since = Instant::now();
    let id = daemon.send("create", create(true), 5_000);
    assert_eq!(daemon.answer(id), json!({ "id": id, "ok": true, "result": is }));
    assert!(since.elapsed() < Duration::from_secs(5), "{:?}", since.elapsed());
    // Its address slow to open, it runs all the same.
    reads(None, None);
    world.lock().unwrap().slow.push(("/host", HANGS));
    let id = daemon.send("create", create(true), 5_000);
    let said = daemon.answer(id)["result"].clone();
    assert_eq!((said["id"].as_str(), said["state"].as_str()), (Some("sbx_new"), Some("running")), "{said}");
    assert!(said["endpoint_error"]["code"].is_string(), "{said}");
    assert_eq!(asked(&mock, "DELETE /sandboxes/sbx_new"), 0);
}

/// Let go of at any point after boat.dev was asked for it, a sandbox is said
/// with its id, `starting`, and left for pill to destroy.
#[test]
fn a_create_let_go_of_says_the_sandbox_it_made() {
    for (at, before) in [("POST /sandboxes", 300), ("GET /sandboxes/sbx_new", 0), ("/commands", 0), ("/host", 0)] {
        let (mock, plugin, world) = boat();
        let mut daemon = plugin.daemon();
        {
            let mut w = world.lock().unwrap();
            w.made = (at == "GET /sandboxes/sbx_new").then_some("provisioning");
            // The `POST`'s answer comes, late: it alone says the id.
            w.slow.push((at, if before > 0 { Duration::from_millis(before) } else { HANGS }));
        }
        let id = daemon.send("create", create(true), 180_000);
        until_asked(&mock, at, 0);
        assert_eq!(let_go(&mut daemon, id), json!({ "id": id, "ok": true, "result": { "id": "sbx_new", "state": "starting", "image": "default" } }), "{at}");
        assert_eq!((asked(&mock, "POST /sandboxes"), asked(&mock, "DELETE /sandboxes/sbx_new")), (1, 0), "{at}");
        assert_eq!(daemon.close(), (0, vec![], String::new()));
    }
}

#[test]
fn a_create_let_go_of_before_it_asks_makes_nothing() {
    let (mock, plugin, world) = boat();
    let mut daemon = plugin.daemon();
    world.lock().unwrap().slow.push(("GET /saved-snapshots", HANGS));
    let mut params = create(true);
    params["from"] = json!("11111111-2222-3333-4444-555555555555");
    let id = daemon.send("create", params, 180_000);
    until_asked(&mock, "GET /saved-snapshots", 0);
    assert_eq!(let_go(&mut daemon, id)["error"]["code"], "cancelled");
    assert_eq!(asked(&mock, "POST /sandboxes"), 0);
}

/// The free trial refuses a day's sandbox, and is asked for a shorter one: not
/// for a request let go of meanwhile.
#[test]
fn a_create_let_go_of_is_not_asked_for_again() {
    let (mock, plugin, world) = boat();
    let mut daemon = plugin.daemon();
    {
        let mut w = world.lock().unwrap();
        w.create = Some(Reply::error(400, "trial_auto_stop_required", "set an auto-stop of 2 hours or less"));
        w.slow.push(("POST /sandboxes", Duration::from_millis(300)));
    }
    let id = daemon.send("create", create(true), 180_000);
    until_asked(&mock, "POST /sandboxes", 0);
    assert_eq!(let_go(&mut daemon, id)["ok"], false);
    assert_eq!(asked(&mock, "POST /sandboxes"), 1);
}

/// Stdin ends with work under way: all of it is answered, and it exits.
#[test]
fn a_daemon_answers_what_is_under_way_as_its_stdin_ends() {
    let (mock, plugin, world) = boat();
    let mut daemon = plugin.daemon();
    world.lock().unwrap().slow.extend([("POST /sandboxes", Duration::from_millis(500)), ("/commands", HANGS)]);
    let made = daemon.send("create", create(false), 180_000);
    let ran = daemon.send("exec", json!({ "sandbox_id": "sbx_1", "command": ["sleep", "99"] }), 120_000);
    until_asked(&mock, "POST /sandboxes", 0);
    until_asked(&mock, "/commands", 0);
    let since = Instant::now();
    let (code, mut late, _) = daemon.close();
    late.sort_by_key(|said| said["id"].as_u64());
    assert_eq!(code, 0);
    assert_eq!(late, [json!({ "id": made, "ok": true, "result": { "id": "sbx_new", "state": "starting", "image": "default" } }), json!({ "id": ran, "ok": false, "error": { "code": "cancelled", "message": "cancelled" } })]);
    assert!(since.elapsed() < Duration::from_secs(20), "{:?}", since.elapsed());
}
