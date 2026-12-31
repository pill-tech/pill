//! v1.7: `pill-sandbox-instabox daemon`, and `create --endpoint-port`, against
//! a stand-in instabox.sh.

use pill_sandbox_sdk::testing::{conformance, Daemon, MockApi, Plugin, Reply, Seen};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_pill-sandbox-instabox");
const KEY: &str = "ibk_daemon_test_13579bdf";
const PORT_TOKEN: &str = "ibp_daemonport_2468ace";
const PORT: u16 = 41932;
/// Far longer than any test may wait for an answer that is to come at once.
const HANGS: Duration = Duration::from_secs(40);
const MKDIR: &str = r#"mkdir -p "${HOME:-/tmp}/work""#;

/// What the stand-in does otherwise than it should.
#[derive(Default)]
struct World {
    /// A create's operation never ends.
    pending: bool,
    /// How a create's operation ends, but `succeeded`.
    op_error: Option<Value>,
    /// What the next creates are answered, one each, none made.
    creates: Vec<Reply>,
    /// What deleting a sandbox answers.
    delete: Option<Reply>,
    /// What publishing a port answers.
    ports: Option<Reply>,
    /// How long a request that `is` this one takes.
    slow: Vec<(&'static str, Duration)>,
}

type Shared = Arc<Mutex<World>>;

/// A request as a test names it: a command by its line, any other by its
/// method and path.
fn name(req: &Seen) -> String {
    match req.body["argv"][2].as_str() {
        Some(line) => line.to_owned(),
        None => format!("{} {}", req.method, req.path()),
    }
}

fn machine(id: &str) -> Value {
    json!({ "id": id, "state": "running", "runtime": { "ready": true }, "spec": { "vcpus": 4, "memMiB": 8192 }, "metadata": { "pill": "1", "pill.thread": "thr_1" } })
}

fn answer(world: &Shared, req: &Seen) -> Reply {
    let slow = world.lock().unwrap().slow.iter().find(|(is, _)| name(req) == *is).map(|(_, d)| *d);
    if let Some(slow) = slow {
        std::thread::sleep(slow);
    }
    let mut w = world.lock().unwrap();
    let path = req.path().to_owned();
    match (req.method.as_str(), path.trim_start_matches("/v1/").split('/').collect::<Vec<_>>().as_slice()) {
        ("GET", ["machines"]) => Reply::json(200, json!({ "machines": [machine("m_1")], "nextCursor": null })),
        ("POST", ["machines"]) if !w.creates.is_empty() => w.creates.remove(0),
        ("POST", ["machines"]) => Reply::json(202, json!({ "id": "op_new", "machineId": "m_new", "type": "create", "state": "queued" })),
        ("GET", ["operations", "op_new"]) => {
            let state = if w.pending { "running" } else if w.op_error.is_some() { "failed" } else { "succeeded" };
            Reply::json(200, json!({ "id": "op_new", "machineId": "m_new", "type": "create", "state": state, "error": w.op_error, "machine": machine("m_new") }))
        }
        ("GET", ["machines", id @ ("m_1" | "m_new")]) => Reply::json(200, machine(id)),
        ("DELETE", ["machines", "m_new"]) if w.delete.is_some() => w.delete.clone().unwrap(),
        ("DELETE", ["machines", "m_new"]) => Reply::json(202, json!({ "id": "op_gone", "machineId": "m_new", "type": "delete", "state": "queued" })),
        ("POST", ["machines", "m_1", "stop"]) => Reply::json(200, machine("m_1")),
        ("POST", ["machines", "m_1" | "m_new", "exec"]) => exec(&req.body),
        ("POST", ["machines", "m_1" | "m_new", "ports"]) => w.ports.clone().unwrap_or_else(|| {
            let url = "https://41932-new.instabox.example";
            Reply::json(201, json!({ "id": "pp_1", "access": "private", "url": url, "port": PORT, "token": PORT_TOKEN, "tokenUrl": format!("{url}/?_token={PORT_TOKEN}") }))
        }),
        _ => Reply::error(404, "not_found", "no such sandbox"),
    }
}

/// A command as the sandbox's shell answers it: a member's `exit 7`, a
/// stream of its own each, and pill's own housekeeping.
fn exec(body: &Value) -> Reply {
    let done = |stdout: String, stderr: String, exit: i32| Reply::json(200, json!({ "exitCode": exit, "stdout": stdout, "stderr": stderr, "timedOut": false, "truncated": false }));
    if let Some(line) = body["argv"][2].as_str() {
        return done(if line.contains("tar -C") { "pill-sync-size:none\n".into() } else { String::new() }, String::new(), 0);
    }
    let line = body["cmd"].as_str().unwrap_or("");
    let tag = line.trim_start_matches("o=/tmp/pill-out-").split(';').next().unwrap_or("");
    let exit = if line.contains("exit 7") { 7 } else { 0 };
    // `out` and `err`, in base64.
    done(format!("\npill-exec-{tag} {exit} 3 3\nb3V0\npill-exec-{tag}-end\n"), format!("\npill-exec-{tag}-err\nZXJy\npill-exec-{tag}-end\n"), exit)
}

fn instabox() -> (MockApi, Plugin, Shared) {
    let world = Shared::default();
    let shared = world.clone();
    let mock = MockApi::start_kept(Duration::from_secs(60), move |req| answer(&shared, req));
    let plugin = Plugin::new(BIN).env("INSTABOX_API_URL", &mock.url).env("PILL_SANDBOX_INSTABOX_POLL_MS", "10").secret("INSTABOX_API_KEY", KEY).never_print_on_failure(PORT_TOKEN);
    (mock, plugin, world)
}

fn on(id: &str) -> Value {
    json!({ "sandbox_id": id })
}

fn asked(mock: &MockApi, what: &str) -> usize {
    mock.seen().iter().filter(|r| name(r) == what).count()
}

fn until_asked(mock: &MockApi, what: &str) {
    let since = Instant::now();
    while asked(mock, what) == 0 {
        assert!(since.elapsed() < HANGS, "never asked {what}: {:?}", mock.seen());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn create() -> Value {
    json!({ "image": "default", "thread": "thr_1", "endpoint_port": PORT })
}

const CREATE: [&str; 7] = ["create", "--image", "default", "--thread", "thr_1", "--endpoint-port", "41932"];

/// A sandbox made, as `create` says it in `state`.
fn made(state: &str) -> Value {
    json!({ "id": "m_new", "state": state, "image": "agent-browser" })
}

/// Cancels `id` and gives its answer, which comes at once.
fn let_go(daemon: &mut Daemon, id: u64) -> Value {
    let since = Instant::now();
    daemon.cancel(id);
    let said = daemon.answer(id);
    assert!(since.elapsed() < Duration::from_secs(10), "answered after {:?}", since.elapsed());
    said
}

#[test]
fn a_daemon_starts_with_a_key_instabox_takes_alone() {
    let (mock, plugin, _) = instabox();
    let keyless = Plugin::new(BIN).env("INSTABOX_API_URL", &mock.url);
    conformance::a_daemon_needs_its_key(&keyless, &plugin, &mock);
    let out = plugin.run(&["daemon", "--now"]);
    assert_eq!((out.code, out.error_code()), (2, Some("bad_args")));
}

#[test]
fn a_daemon_does_what_its_commands_do() {
    let (_mock, plugin, _) = instabox();
    let with = |more: Value| {
        let mut params = on("m_1");
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        params
    };
    let to = std::env::temp_dir().join(format!("pill-sandbox-instabox-daemon-{}", std::process::id()));
    let to = to.to_str().unwrap();
    conformance::a_daemon_answers_as_commands_do(
        &plugin,
        &[
            (&CREATE, None, "create", create()),
            // What it does not take (`from`, `job`) is passed over.
            (&["create", "--image", "default", "--thread", "t", "--vcpu", "8", "--ram-gb", "16", "--os", "linux"], None, "create", json!({ "image": "default", "thread": "t", "vcpu": 8, "ram_gb": 16, "os": "linux", "from": "x", "job": "job_1" })),
            (&["create", "--image", "default", "--thread", "t", "--gpu", "abacus"], None, "create", json!({ "image": "default", "thread": "t", "gpu": "abacus" })),
            (&["status", "--", "m_1"], None, "status", on("m_1")),
            (&["status", "--", "m_none"], None, "status", on("m_none")),
            (&["exec", "--", "m_1", "sh", "-c", "exit 7"], None, "exec", with(json!({ "command": ["sh", "-c", "exit 7"] }))),
            (&["exec", "--", "m_1", "cat"], Some(b"\xff\xff"), "exec", with(json!({ "command": ["cat"], "stdin_b64": "//8=" }))),
            (&["endpoint", "--", "m_1", "--port", "41932"], None, "endpoint", with(json!({ "port": 41932 }))),
            (&["endpoint", "--", "m_1", "--port", "5901"], None, "endpoint", with(json!({ "port": 5901 }))),
            (&["resume", "--", "m_1"], None, "resume", with(json!({ "ttl_s": 900 }))),
            (&["stop", "--", "m_1"], None, "stop", on("m_1")),
            (&["kill", "--", "m_none"], None, "kill", on("m_none")),
            (&["sync", "--to", to, "--", "m_1"], None, "sync", with(json!({ "to": to }))),
            (&["destroy", "--", "m_none"], None, "destroy", on("m_none")),
            (&["list"], None, "list", json!({})),
            (&["count"], None, "count", json!({})),
            // Declared by none of its `describe`.
            (&["warm", "list"], None, "warm_list", json!({})),
            (&["warm", "delete", "--name", "b"], None, "warm_delete", json!({ "name": "b" })),
            (&["endpoint-revoke", "--", "m_1", "--port", "80"], None, "endpoint_revoke", with(json!({ "port": 80 }))),
            (&["upload-tar", "--", "m_1", "--dest", "/w"], Some(b""), "upload_tar", with(json!({ "dest": "/w", "source_path": "/t" }))),
        ],
    );
    assert_eq!(plugin.run(&["upload-tar", "--", "m_1", "--dest", "/w"]).code, 3);
}

#[test]
fn a_daemon_says_no_key_of_an_instabox_that_breaks() {
    let (mock, plugin, _) = instabox();
    conformance::a_daemon_outlives_a_broken_api(&plugin, &mock, "status", &on("m_1"));
}

#[test]
fn many_commands_share_connections_and_none_waits_for_another() {
    let (mock, plugin, world) = instabox();
    let mut daemon = plugin.daemon();
    world.lock().unwrap().slow.push(("POST /v1/machines/m_1/exec", HANGS));
    let running = daemon.send("exec", json!({ "sandbox_id": "m_1", "command": ["sleep", "99"] }), 120_000);
    until_asked(&mock, "POST /v1/machines/m_1/exec");
    for _ in 0..30 {
        let id = daemon.send("status", on("m_1"), 30_000);
        assert_eq!(daemon.next_answer(), json!({ "id": id, "ok": true, "result": { "id": "m_1", "state": "running" } }));
    }
    assert!(mock.connections() < 15, "{} connections for 32 requests", mock.connections());
    assert_eq!(let_go(&mut daemon, running)["error"]["code"], "cancelled");
    daemon.cancel(running);
    assert_eq!(daemon.ask("status", on("m_1"))["ok"], true);
    assert_eq!(daemon.close(), (0, vec![], String::new()));
}

#[test]
fn create_answers_with_the_address_of_the_port_asked() {
    let (mock, plugin, _) = instabox();
    let mut is = made("running");
    is["endpoint"] = json!({ "url": "https://41932-new.instabox.example", "port": PORT, "public": false, "headers": { "Authorization": format!("Bearer {PORT_TOKEN}") } });
    let out = plugin.run(&CREATE);
    assert_eq!((out.code, out.json), (0, is.clone()));
    let published = mock.seen().into_iter().find(|r| r.path().ends_with("/ports")).unwrap();
    assert_eq!(published.body, json!({ "port": PORT, "access": "private" }));
    assert_eq!(plugin.daemon().ask("create", create())["result"], is);
    // A port that is none, or instabox.sh's own, before anything is made.
    mock.forget();
    for port in ["0", "x", "5901", "6768"] {
        let out = plugin.run(&["create", "--image", "default", "--thread", "t", "--endpoint-port", port]);
        assert_eq!((out.code, out.error_code()), (2, Some("invalid_input")), "{port}: {}", out.stdout);
    }
    assert!(mock.seen().is_empty());
}

/// A sandbox whose port cannot be published is kept, with why.
#[test]
fn a_sandbox_made_is_said_though_its_address_is_not() {
    let (mock, plugin, world) = instabox();
    let mut daemon = plugin.daemon();
    for (ports, code) in [
        (Reply::error(500, "oops", &format!("could not publish with {PORT_TOKEN}")), "oops"),
        (Reply::error(403, "forbidden", "no"), "unauthorized"),
        (Reply::json(201, json!({ "access": "public", "url": "https://41932-new.instabox.example", "port": PORT })), "not_private"),
        (Reply::json(201, json!({ "access": "private", "url": "http://plain.example", "token": PORT_TOKEN })), "bad_answer"),
    ] {
        world.lock().unwrap().ports = Some(ports);
        let out = plugin.run(&CREATE);
        assert_eq!(out.code, 0, "{}", out.stdout);
        for said in [out.json, daemon.ask("create", create())["result"].clone()] {
            assert_eq!((said["id"].as_str(), said["state"].as_str(), said["endpoint_error"]["code"].as_str()), (Some("m_new"), Some("running"), Some(code)), "{said}");
            assert!(said.get("endpoint").is_none() && !said.to_string().contains(PORT_TOKEN), "{said}");
        }
    }
    assert_eq!(asked(&mock, "DELETE /v1/machines/m_new"), 0);
}

/// Still starting as its time runs out, it is said so, with its id.
#[test]
fn a_sandbox_still_starting_is_said_with_its_id() {
    let (mock, plugin, world) = instabox();
    world.lock().unwrap().pending = true;
    let out = plugin.run_with(&CREATE, None, &[("PILL_SANDBOX_TIMEOUT_S", "6")]);
    assert_eq!((out.code, out.json), (0, made("starting")));
    let mut daemon = plugin.daemon();
    let since = Instant::now();
    let id = daemon.send("create", create(), 6_000);
    assert_eq!(daemon.answer(id), json!({ "id": id, "ok": true, "result": made("starting") }));
    assert!(since.elapsed() < Duration::from_secs(6), "{:?}", since.elapsed());
    // Its port slow to publish, it runs all the same.
    {
        let mut w = world.lock().unwrap();
        w.pending = false;
        w.slow.push(("POST /v1/machines/m_new/ports", HANGS));
    }
    let id = daemon.send("create", create(), 6_000);
    let said = daemon.answer(id)["result"].clone();
    assert_eq!((said["id"].as_str(), said["state"].as_str()), (Some("m_new"), Some("running")), "{said}");
    assert!(said["endpoint_error"]["code"].is_string(), "{said}");
    assert_eq!(asked(&mock, "DELETE /v1/machines/m_new"), 0);
}

/// Let go of at any point after instabox.sh was asked for it, a sandbox is
/// said with its id, `starting`, and left for pill to destroy.
#[test]
fn a_create_let_go_of_says_the_sandbox_it_made() {
    for (at, takes) in [("POST /v1/machines", Duration::from_millis(300)), ("GET /v1/operations/op_new", HANGS), (MKDIR, HANGS), ("POST /v1/machines/m_new/ports", HANGS)] {
        let (mock, plugin, world) = instabox();
        let mut daemon = plugin.daemon();
        world.lock().unwrap().slow.push((at, takes));
        let id = daemon.send("create", create(), 180_000);
        until_asked(&mock, at);
        assert_eq!(let_go(&mut daemon, id), json!({ "id": id, "ok": true, "result": made("starting") }), "{at}");
        assert_eq!((asked(&mock, "POST /v1/machines"), asked(&mock, "DELETE /v1/machines/m_new")), (1, 0), "{at}");
        assert_eq!(daemon.close(), (0, vec![], String::new()));
    }
}

/// It runs, and the create's time ends as its work folder is made: `exec`
/// makes that, so the sandbox is kept and said.
#[test]
fn a_sandbox_slow_to_make_its_work_folder_is_kept() {
    let (mock, plugin, world) = instabox();
    world.lock().unwrap().slow.push((MKDIR, HANGS));
    let mut daemon = plugin.daemon();
    let since = Instant::now();
    let id = daemon.send("create", create(), 9_000);
    let said = daemon.answer(id)["result"].clone();
    assert!(since.elapsed() < Duration::from_secs(9), "{:?}", since.elapsed());
    assert_eq!((said["id"].as_str(), said["state"].as_str()), (Some("m_new"), Some("running")), "{said}");
    assert!(said["endpoint_error"]["code"].is_string(), "{said}");
    assert_eq!(asked(&mock, "DELETE /v1/machines/m_new"), 0);
}

/// One that failed by itself is deleted, and its failure said, as ever; one
/// that could not be deleted is said with its id.
#[test]
fn a_create_that_failed_deletes_its_sandbox_or_says_it() {
    let (mock, plugin, world) = instabox();
    world.lock().unwrap().op_error = Some(json!({ "code": "boot_failed", "message": "it would not boot" }));
    let mut daemon = plugin.daemon();
    let said = daemon.ask("create", create());
    assert_eq!((said["ok"].as_bool(), said["error"]["code"].as_str()), (Some(false), Some("create_failed")), "{said}");
    assert_eq!(asked(&mock, "DELETE /v1/machines/m_new"), 1);
    world.lock().unwrap().delete = Some(Reply::error(403, "forbidden", "not with this key"));
    assert_eq!(daemon.ask("create", create())["result"], made("starting"));
    let out = plugin.run(&CREATE);
    assert_eq!((out.code, out.json), (0, made("starting")));
    let why = "warning: sandbox m_new failed and could not be deleted, and is said to be starting: instabox.sh's create of m_new failed (boot_failed): it would not boot; its delete: instabox.sh answered 403 (forbidden): not with this key\n";
    assert_eq!((out.stderr.as_str(), daemon.close().2.as_str()), (why, why));
}

/// The keys the creates were asked under.
fn keys(mock: &MockApi) -> Vec<String> {
    mock.seen().iter().filter(|r| name(r) == "POST /v1/machines").map(|r| r.header("idempotency-key").unwrap().to_owned()).collect()
}

fn rate_limited(retry_s: u64) -> Reply {
    Reply::json(429, json!({ "error": { "code": "rate_limited", "message": "slow down", "retryAfterSeconds": retry_s } }))
}

/// A create's answer lost on its way: one may have been made.
fn lost() -> Reply {
    Reply::raw(502, "bad gateway")
}

/// A create whose answer was lost may have made a sandbox: asked again under
/// its own key alone, whatever is waited out, so there is never a second.
#[test]
fn a_create_whose_answer_was_lost_keeps_its_key() {
    for (first, same) in [(vec![lost(), rate_limited(1)], true), (vec![rate_limited(1), lost()], false), (vec![rate_limited(1), rate_limited(1)], false)] {
        let (mock, plugin, world) = instabox();
        world.lock().unwrap().creates = first.clone();
        assert_eq!(plugin.daemon().ask("create", create())["result"]["state"], "running", "{first:?}");
        let keys = keys(&mock);
        assert_eq!((keys.len(), keys[0] == keys[1]), (3, same), "{first:?}: {keys:?}");
        assert_eq!(keys[1] == keys[2], first[1] == lost() || same, "{first:?}: {keys:?}");
    }
}

/// Refused, or let go of, once an answer was lost: `create_failed`, so the hub
/// looks for a sandbox. With none lost, the refusal as it is: there is none.
#[test]
fn a_refusal_after_a_lost_answer_never_says_nothing_was_made() {
    let (_mock, plugin, world) = instabox();
    let mut daemon = plugin.daemon();
    for (refusal, code) in [(Reply::error(401, "unauthorized", "no"), "unauthorized"), (Reply::error(400, "minimum_lease_required", "no"), "unsupported"), (Reply::error(429, "rate_limited", "no"), "rate_limited"), (Reply::error(503, "no_capacity", "no"), "capacity_exhausted")] {
        // One the hub looks for a sandbox after anyway is kept as it is.
        let after = if code == "capacity_exhausted" { code } else { "create_failed" };
        for (first, is) in [(lost(), after), (refusal.clone(), code)] {
            // A lost answer (and a 503) is asked again once.
            world.lock().unwrap().creates = vec![first, refusal.clone()];
            let said = daemon.ask("create", create());
            assert_eq!(said["error"]["code"], is, "{said}");
            assert_eq!(said["error"]["message"].as_str().unwrap().contains("a sandbox may have been made"), is == "create_failed", "{said}");
        }
    }
    let (mock, plugin, world) = instabox();
    let mut daemon = plugin.daemon();
    world.lock().unwrap().creates = vec![lost(), rate_limited(30)];
    let id = daemon.send("create", create(), 180_000);
    let since = Instant::now();
    while keys(&mock).len() < 2 {
        assert!(since.elapsed() < HANGS);
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(let_go(&mut daemon, id)["error"]["code"], "create_failed");
    assert_eq!(keys(&mock).len(), 2);
}

/// Waiting out a rate limit, nothing is made yet: let go of, nothing is.
#[test]
fn a_create_let_go_of_before_it_is_taken_makes_nothing() {
    let (mock, plugin, _) = instabox();
    let mut daemon = plugin.daemon();
    mock.always(Reply::json(429, json!({ "error": { "code": "rate_limited", "message": "slow down", "retryAfterSeconds": 30 } })));
    let id = daemon.send("create", create(), 180_000);
    until_asked(&mock, "POST /v1/machines");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(let_go(&mut daemon, id)["error"]["code"], "cancelled");
    assert_eq!(asked(&mock, "POST /v1/machines"), 1);
}

/// Stdin ends with work under way: all of it is answered, and it exits.
#[test]
fn a_daemon_answers_what_is_under_way_as_its_stdin_ends() {
    let (mock, plugin, world) = instabox();
    let mut daemon = plugin.daemon();
    world.lock().unwrap().slow.extend([("POST /v1/machines", Duration::from_millis(500)), ("GET /v1/machines/m_1", HANGS)]);
    let making = daemon.send("create", create(), 180_000);
    let looks = daemon.send("status", on("m_1"), 30_000);
    until_asked(&mock, "POST /v1/machines");
    until_asked(&mock, "GET /v1/machines/m_1");
    let (code, mut late, _) = daemon.close();
    late.sort_by_key(|said| said["id"].as_u64());
    assert_eq!(code, 0);
    assert_eq!(late, [json!({ "id": making, "ok": true, "result": made("starting") }), json!({ "id": looks, "ok": false, "error": { "code": "cancelled", "message": "cancelled" } })]);
}
