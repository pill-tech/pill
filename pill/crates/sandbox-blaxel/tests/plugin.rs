//! `pill-sandbox-blaxel` run as pill runs it, against a stand-in Blaxel
//! (Control Plane and each sandbox's Data Plane, `pill_sandbox_sdk::testing`):
//! its multi-field credential, the lifecycle, private previews, faults,
//! secret-echo traps, and the SDK's conformance checks.

use pill_sandbox_sdk::testing::{conformance, MockApi, Plugin, Reply, Seen};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const KEY: &str = "bl_test_key_3c2b1a09";
const PREVIEW_TOKEN: &str = "bl_preview_tok_77aa88bb";
const BIN: &str = env!("CARGO_BIN_EXE_pill-sandbox-blaxel");

#[derive(Default)]
struct State {
    /// The stand-in's own address: every sandbox's Data Plane.
    url: String,
    sandboxes: BTreeMap<String, Value>,
    /// Looks left before a sandbox that is starting is deployed.
    starts_in: u32,
    /// A create that ends `FAILED`.
    create_fails: bool,
    /// Sandbox deletes, and a sandbox's reads, are refused with this status.
    delete_refused: Option<u16>,
    read_refused: Option<u16>,
    /// Processes by name: their command, working folder and stdin.
    processes: BTreeMap<String, (String, String, Vec<u8>)>,
    previews: BTreeMap<String, Value>,
    /// Previews made public, whatever was asked.
    previews_public: bool,
    /// The preview's read after its token was made fails, holding the token.
    preview_read_leaks: bool,
    token_made: bool,
    /// The archive is refused with Blaxel's worded 409.
    archive_conflict: bool,
    /// The list answers a bare array (an API before 2026-04-28).
    bare_list: bool,
    /// Creates are refused with this status and code.
    create_refused: Option<(u16, &'static str)>,
    /// Reads of a sandbox just unarchived still say `ARCHIVED` this often.
    stale_reads: u32,
    /// stdin writes answer 409: the command already ended.
    stdin_gone: bool,
    /// Processes never end.
    processes_hang: bool,
    /// Preview tokens, by name, oldest first.
    tokens: Vec<String>,
    /// A preview deleted says `DELETING`, and its name is taken, for this
    /// many looks more.
    deleting_for: u32,
    /// A preview is never deleted, though its delete is answered.
    delete_ignored: bool,
    /// A token's delete fails, its answer holding the token's value.
    token_delete_fails: bool,
    /// A preview's delete (`DELETE`) or read (`GET`) fails, its answer
    /// holding a token's value.
    preview_fails_on: Option<&'static str>,
    /// A preview's first delete leaves it on record, `TERMINATED`, until it
    /// is deleted again.
    ends_on_record: bool,
    /// A preview is always there to its maker (409) and never to a read.
    name_held: bool,
    /// The preview's read after the token pads the token to the SDK's cut.
    preview_read_pads: bool,
    /// Each process's output folder (its `mkdir -m 700 '<dir>'`), by name.
    out_dirs: BTreeMap<String, String>,
    /// The sandbox's files (`/filesystem//<path>`), by absolute path.
    files: BTreeMap<String, Vec<u8>>,
    /// Folders removed through `/filesystem` (`?recursive=true`).
    removed: Vec<String>,
    /// What every command writes to its stdout and stderr files instead of
    /// its `ran: ...` line, and its exit.
    output: Option<(Vec<u8>, Vec<u8>, i64)>,
    /// Commands write no output files (their folder could not be made).
    no_output_files: bool,
    /// The archive is refused as on a workspace without the feature (403).
    archive_disabled: bool,
    /// Looks at a deployed sandbox before Blaxel puts it in standby.
    standby_in: Option<u32>,
    /// Looks after a wake before Blaxel's state stops saying standby.
    wake_lag: u32,
}

/// Blaxel's own answer to an archive on a workspace without the feature.
fn archive_not_enabled() -> Value {
    json!({
        "code": 403, "error": "Sandbox archive feature is not enabled for this workspace", "error_code": "FEATURE_NOT_ENABLED",
        "feature": "sandbox-archive", "message": "Sandbox archive feature is not enabled for this workspace", "retryable": false, "status": 403,
    })
}

/// The output folder a captured command line makes, and the line itself.
fn captured(command: &str) -> (Option<String>, String) {
    match command.strip_prefix("mkdir -m 700 '").and_then(|rest| rest.split_once('\'')).zip(command.split_once('\n')) {
        Some(((dir, _), (_, line))) => (Some(dir.to_owned()), line.to_owned()),
        None => (None, command.to_owned()),
    }
}

/// A failure whose words hold the value of the token named `pill-leaky`.
fn leaks() -> Reply {
    Reply::json(500, json!({ "code": 500, "error": "internal", "message": "failed for token value-of-pill-leaky" }))
}

fn handle(state: &Mutex<State>, req: &Seen) -> Reply {
    let mut s = state.lock().unwrap();
    let path = req.path().to_owned();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let missing = || Reply::json(404, json!({ "code": 404, "error": "Not Found", "message": "no such sandbox" }));
    match (req.method.as_str(), parts.as_slice()) {
        ("POST", ["sandboxes"]) => {
            if let Some((status, code)) = s.create_refused {
                return Reply::json(status, json!({ "code": code, "message": "the workspace's quota is used up", "details": {} }));
            }
            let name = req.body["metadata"]["name"].as_str().unwrap_or("").to_owned();
            if s.sandboxes.contains_key(&name) {
                return Reply::json(409, json!({ "code": 409, "error": "Resource already exists" }));
            }
            let mut made = req.body.clone();
            made["metadata"]["url"] = json!(s.url);
            made["metadata"]["createdAt"] = json!("2026-12-16T00:00:00Z");
            made["status"] = json!("DEPLOYING");
            s.starts_in = 1;
            s.sandboxes.insert(name, made.clone());
            Reply::json(200, made)
        }
        ("GET", ["sandboxes"]) => {
            let all: Vec<Value> = s.sandboxes.values().cloned().chain([json!({ "metadata": { "name": "someone-else" }, "status": "DEPLOYED" })]).collect();
            if s.bare_list {
                Reply::json(200, json!(all))
            } else {
                Reply::json(200, json!({ "data": all, "meta": { "hasMore": false, "nextCursor": "" } }))
            }
        }
        ("GET", ["sandboxes", _]) if s.read_refused.is_some() => Reply::json(s.read_refused.unwrap(), json!({ "error": "no" })),
        ("DELETE", ["sandboxes", _]) if s.delete_refused.is_some() => Reply::json(s.delete_refused.unwrap(), json!({ "error": "not now" })),
        ("GET", ["sandboxes", name]) => {
            let (starts_in, fails) = (s.starts_in, s.create_fails);
            let Some(sbx) = s.sandboxes.get_mut(*name) else { return missing() };
            let status = sbx["status"].as_str().unwrap_or("").to_owned();
            if status == "UNARCHIVING" && s.stale_reads > 0 {
                s.stale_reads -= 1;
                let mut stale = s.sandboxes[*name].clone();
                stale["status"] = json!("ARCHIVED");
                return Reply::json(200, stale);
            }
            let standby_in = s.standby_in;
            let sbx = s.sandboxes.get_mut(*name).unwrap();
            if status == "DELETING" {
                let left = sbx["deletingFor"].as_u64().unwrap_or(0);
                if left == 0 {
                    sbx["status"] = json!("TERMINATED");
                } else {
                    sbx["deletingFor"] = json!(left - 1);
                }
            }
            if status == "DEPLOYED" {
                if let Some(left) = sbx["wakingFor"].as_u64() {
                    if left == 0 {
                        sbx["state"] = json!("RUNNING");
                        sbx.as_object_mut().unwrap().remove("wakingFor");
                    } else {
                        sbx["wakingFor"] = json!(left - 1);
                    }
                } else if sbx["state"] != "STANDBY" {
                    if let Some(n) = standby_in {
                        let looked = sbx["idleLooks"].as_u64().unwrap_or(0) + 1;
                        sbx["idleLooks"] = json!(looked);
                        sbx["state"] = json!(if looked > u64::from(n) { "STANDBY" } else { "RUNNING" });
                    }
                }
            }
            if status == "DEPLOYING" || status == "UNARCHIVING" {
                if fails {
                    sbx["status"] = json!("FAILED");
                    sbx["errors"] = json!([{ "code": "image", "message": "image pull failed" }]);
                } else if starts_in == 0 {
                    sbx["status"] = json!("DEPLOYED");
                }
            }
            let shown = sbx.clone();
            s.starts_in = starts_in.saturating_sub(1);
            Reply::json(200, shown)
        }
        // As Blaxel: `DELETING` for two looks, then `TERMINATED`, a record
        // kept until it is deleted again.
        ("DELETE", ["sandboxes", name]) => {
            let Some(sbx) = s.sandboxes.get_mut(*name) else { return missing() };
            match sbx["status"].as_str().unwrap_or("") {
                "TERMINATED" | "DELETED" => Reply::json(200, s.sandboxes.remove(*name).unwrap()),
                "DELETING" => Reply::json(200, sbx.clone()),
                _ => {
                    sbx["status"] = json!("DELETING");
                    sbx["deletingFor"] = json!(2);
                    Reply::json(200, sbx.clone())
                }
            }
        }
        ("POST", ["sandboxes", name, "archive"]) => {
            let conflict = s.archive_conflict;
            if s.archive_disabled {
                return Reply::json(403, archive_not_enabled());
            }
            let Some(sbx) = s.sandboxes.get_mut(*name) else { return missing() };
            if conflict {
                return Reply::json(409, json!({ "code": 409, "error": "Sandbox is busy" }));
            }
            sbx["status"] = json!("ARCHIVED");
            Reply::json(200, sbx.clone())
        }
        ("POST", ["sandboxes", name, "unarchive"]) => {
            let Some(sbx) = s.sandboxes.get_mut(*name) else { return missing() };
            sbx["status"] = json!("UNARCHIVING");
            let shown = sbx.clone();
            s.starts_in = 1;
            Reply::json(200, shown)
        }
        ("POST", ["sandboxes", name, "previews"]) => {
            if !s.sandboxes.contains_key(*name) {
                return missing();
            }
            let preview = req.body["metadata"]["name"].as_str().unwrap_or("").to_owned();
            if s.name_held || s.previews.contains_key(&preview) {
                return Reply::json(409, json!({ "code": 409, "error": "Resource already exists" }));
            }
            let mut made = req.body.clone();
            if s.previews_public {
                made["spec"]["public"] = json!(true);
            }
            made["spec"]["url"] = json!(format!("https://{preview}-abc.us-pdx-1.preview.bl.run"));
            s.previews.insert(preview, made.clone());
            Reply::json(200, made)
        }
        ("GET", ["sandboxes", _, "previews", preview]) => {
            if s.preview_read_leaks && s.token_made {
                let pad = if s.preview_read_pads { "x".repeat(495) } else { "could not read preview for token ".into() };
                return Reply::json(500, json!({ "code": 500, "error": "internal", "message": format!("{pad}{PREVIEW_TOKEN}") }));
            }
            if s.preview_fails_on == Some("GET") {
                return leaks();
            }
            let Some(shown) = s.previews.get(*preview).cloned() else { return missing() };
            if shown["status"] == "DELETING" {
                if s.deleting_for == 0 {
                    s.previews.remove(*preview);
                    return missing();
                }
                s.deleting_for -= 1;
            }
            Reply::json(200, shown)
        }
        ("DELETE", ["sandboxes", _, "previews", preview]) => {
            if s.preview_fails_on == Some("DELETE") {
                return leaks();
            }
            let (ignored, slow, on_record) = (s.delete_ignored, s.deleting_for > 0, s.ends_on_record);
            let Some(there) = s.previews.get_mut(*preview) else { return missing() };
            if on_record && there["status"] != "TERMINATED" {
                there["status"] = json!("TERMINATED");
            } else if slow {
                there["status"] = json!("DELETING");
            } else if !ignored {
                s.previews.remove(*preview);
            }
            Reply::json(200, json!({ "message": "deleted" }))
        }
        ("GET", ["sandboxes", _, "previews", preview, "tokens"]) => {
            if !s.previews.contains_key(*preview) {
                return missing();
            }
            let listed: Vec<Value> = s.tokens.iter().map(|n| json!({ "metadata": { "name": n }, "spec": { "token": format!("value-of-{n}") } })).collect();
            Reply::json(200, json!(listed))
        }
        ("DELETE", ["sandboxes", _, "previews", _, "tokens", token]) => {
            if s.token_delete_fails {
                return Reply::json(500, json!({ "code": 500, "error": "internal", "message": format!("could not delete value-of-{token}") }));
            }
            s.tokens.retain(|n| n != token);
            Reply::json(200, json!({ "message": "deleted" }))
        }
        ("POST", ["sandboxes", _, "previews", _, "tokens"]) => {
            s.token_made = true;
            s.tokens.push(req.body["metadata"]["name"].as_str().unwrap_or("").to_owned());
            Reply::json(200, json!({ "metadata": req.body["metadata"], "spec": { "token": PREVIEW_TOKEN, "expiresAt": req.body["spec"]["expiresAt"] } }))
        }
        // The Data Plane.
        // Any request wakes a sandbox in standby: Blaxel's state says so
        // `wake_lag` looks later.
        ("GET", ["health"]) => {
            let lag = s.wake_lag;
            for sbx in s.sandboxes.values_mut().filter(|b| b["state"] == "STANDBY") {
                sbx["wakingFor"] = json!(lag);
                sbx["idleLooks"] = json!(0);
            }
            Reply::json(200, json!({ "status": "ok" }))
        }
        ("POST", ["process"]) => {
            let name = req.body["name"].as_str().unwrap_or("").to_owned();
            let (out_dir, command) = captured(req.body["command"].as_str().unwrap_or(""));
            let dir = req.body["workingDir"].as_str().unwrap_or("").to_owned();
            if let Some(out_dir) = out_dir.filter(|_| !s.no_output_files) {
                s.out_dirs.insert(name.clone(), out_dir);
            }
            s.processes.insert(name.clone(), (command.clone(), dir, Vec::new()));
            Reply::json(200, json!({ "name": name, "command": command, "status": "running", "pid": "42", "exitCode": 0, "stdout": "", "stderr": "", "logs": "" }))
        }
        ("POST", ["process", _, "stdin"]) if s.stdin_gone => Reply::json(409, json!({ "error": "stdin pipe closed" })),
        ("POST", ["process", name, "stdin"]) => match s.processes.get_mut(*name) {
            Some(p) => {
                p.2.extend_from_slice(&req.raw_body);
                Reply::json(200, json!({ "message": "written" }))
            }
            None => Reply::json(404, json!({ "error": "process not found" })),
        },
        ("DELETE", ["process", _, "stdin"]) => Reply::json(200, json!({ "message": "closed" })),
        ("GET", ["process", name, "wait"]) if s.processes_hang => {
            if let Some(dir) = s.out_dirs.get(*name).cloned() {
                s.files.insert(format!("{dir}/out"), b"partial".to_vec());
                s.files.insert(format!("{dir}/err"), Vec::new());
            }
            Reply::json(200, json!({ "name": name, "status": "running", "exitCode": 0, "stdout": "record: partial", "stderr": "" }))
        }
        ("DELETE", ["process", name]) => Reply::json(200, json!({ "message": "stop requested", "path": name })),
        ("GET", ["process", name, "wait"]) => match s.processes.get(*name).cloned() {
            Some((command, dir, input)) => {
                let ran = format!("ran: {command} in {dir}\nstdin: {}", String::from_utf8_lossy(&input)).into_bytes();
                let (stdout, stderr, exit) = s.output.clone().unwrap_or((ran, b"warn".to_vec(), 3));
                // Blaxel's record: text, bytes that are not UTF-8 replaced,
                // and its last 64 KiB alone behind a marker.
                let record = |bytes: &[u8]| {
                    let text = String::from_utf8_lossy(bytes).into_owned();
                    if text.len() > 65_536 {
                        let mut from = text.len() - 65_536;
                        while !text.is_char_boundary(from) {
                            from += 1;
                        }
                        format!("[... truncated, see the process log file for the full output ...]\n{}", &text[from..])
                    } else {
                        text
                    }
                };
                let said = json!({ "name": name, "status": if exit == 0 { "completed" } else { "failed" }, "exitCode": exit, "stdout": record(&stdout), "stderr": record(&stderr), "command": command });
                if let Some(dir) = s.out_dirs.get(*name).cloned() {
                    s.files.insert(format!("{dir}/out"), stdout);
                    s.files.insert(format!("{dir}/err"), stderr);
                }
                Reply::json(200, said)
            }
            None => Reply::json(404, json!({ "error": "process not found" })),
        },
        ("GET", ["filesystem", "", rest @ ..]) => match s.files.get(&format!("/{}", rest.join("/"))) {
            Some(bytes) => Reply { status: 200, body: bytes.clone(), fault: None, content_type: None },
            None => Reply::json(404, json!({ "error": format!("stat /{}: no such file or directory", rest.join("/")) })),
        },
        ("DELETE", ["filesystem", "", rest @ ..]) if req.query() == "recursive=true" => {
            let dir = format!("/{}", rest.join("/"));
            s.files.retain(|path, _| !path.starts_with(&format!("{dir}/")));
            s.removed.push(dir.clone());
            Reply::json(200, json!({ "path": dir, "message": "Directory deleted successfully" }))
        }
        _ => missing(),
    }
}

fn blaxel() -> (MockApi, Arc<Mutex<State>>) {
    let state = Arc::new(Mutex::new(State::default()));
    let shared = state.clone();
    let mock = MockApi::start(move |req| handle(&shared, req));
    state.lock().unwrap().url = mock.url.clone();
    (mock, state)
}

fn credential() -> String {
    json!({ "api_key": KEY, "workspace": "acme", "region": "eu-lon-1" }).to_string()
}

/// The plugin as pill runs it: its credential packed as JSON, the key never
/// printed, the preview token printed by a successful `endpoint` alone.
fn plugin(mock: &MockApi) -> Plugin {
    Plugin::new(BIN)
        .env("BLAXEL_API_URL", &mock.url)
        .env("PILL_SANDBOX_BLAXEL_POLL_MS", "10")
        .secret("PILL_SANDBOX_CREDENTIAL", &credential())
        .never_print(KEY)
        .never_print_on_failure(PREVIEW_TOKEN)
}

fn create(plugin: &Plugin) -> String {
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_01ABC", "--project", "prj_9"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    out.json["id"].as_str().unwrap().to_owned()
}

#[test]
fn every_request_carries_the_key_workspace_and_version() {
    let (mock, _) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    plugin.run(&["exec", "--", &id, "true"]);
    let seen = mock.seen();
    assert!(seen.iter().any(|r| r.path() == "/process"), "the Data Plane was asked");
    for req in &seen {
        assert_eq!(req.header("authorization"), Some(format!("Bearer {KEY}").as_str()), "{} {}", req.method, req.target);
        assert_eq!(req.header("x-blaxel-workspace"), Some("acme"), "{} {}", req.method, req.target);
        assert_eq!(req.header("blaxel-version"), Some("2026-04-28"), "{} {}", req.method, req.target);
    }
}

#[test]
fn the_credential_is_read_from_json_or_its_own_variables() {
    let (mock, _) = blaxel();
    // Separate variables, as a person sets them by hand.
    let by_vars = Plugin::new(BIN).env("BLAXEL_API_URL", &mock.url).secret("BL_API_KEY", KEY).env("BL_WORKSPACE", "team-two");
    by_vars.run(&["status", "--", "pill-x"]);
    assert_eq!(mock.seen()[0].header("x-blaxel-workspace"), Some("team-two"));
    // No workspace, or JSON that does not read: `no_credential` (never
    // `invalid_input`, which stops the hub's failover), before a single request.
    mock.forget();
    for plugin in [
        Plugin::new(BIN).env("BLAXEL_API_URL", &mock.url).secret("PILL_SANDBOX_CREDENTIAL", &json!({ "api_key": KEY }).to_string()).never_print(KEY),
        Plugin::new(BIN).env("BLAXEL_API_URL", &mock.url).secret("BL_API_KEY", KEY),
        Plugin::new(BIN).env("BLAXEL_API_URL", &mock.url).secret("PILL_SANDBOX_CREDENTIAL", &format!("{{\"api_key\":\"{KEY}\",")).never_print(KEY),
    ] {
        let out = plugin.run(&["status", "--", "pill-x"]);
        assert_eq!((out.code, out.error_code()), (1, Some("no_credential")), "{}", out.stdout);
    }
    let none = Plugin::new(BIN).env("BLAXEL_API_URL", &mock.url).run(&["count"]);
    assert_eq!((none.code, none.error_code()), (1, Some("no_credential")));
    assert!(mock.seen().is_empty(), "{:?}", mock.seen());
    // A region is sent where sandboxes are made; `auto` sends none.
    let plugin = plugin(&mock);
    create(&plugin);
    let made = mock.seen().into_iter().find(|r| r.method == "POST" && r.path() == "/sandboxes").unwrap().body;
    assert_eq!(made["spec"]["region"], "eu-lon-1");
}

#[test]
fn the_lifecycle_runs_as_the_spec_has_it() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let out = plugin.run(&["create", "--image", "pill-rust", "--thread", "thr_01ABC", "--project", "prj_9", "--size", "large", "--ttl", "3600"]);
    assert_eq!((out.code, out.json["state"].as_str(), out.json["image"].as_str()), (0, Some("running"), Some("large")), "{}", out.stdout);
    let id = out.json["id"].as_str().unwrap().to_owned();
    assert!(id.starts_with("pill-thr-01abc-") && id.len() <= 49, "{id}");
    let made = mock.seen().into_iter().find(|r| r.method == "POST" && r.path() == "/sandboxes").unwrap().body;
    assert_eq!(made["spec"]["runtime"]["memory"], 8192);
    assert_eq!(made["spec"]["runtime"]["image"], "blaxel/base-image:latest");
    assert_eq!(made["metadata"]["labels"]["pill-thread"], "thr_01ABC");
    assert_eq!(made["spec"]["lifecycle"]["expirationPolicies"][1], json!({ "type": "ttl-max-age", "value": "3600s", "action": "delete" }));
    assert!(made["spec"]["runtime"].get("envs").is_none(), "none of the account's environment");
    // A thread's sandbox (no `--ttl`) keeps its work 14 days idle.
    mock.forget();
    let thread_box = plugin.run(&["create", "--image", "default", "--thread", "thr_02"]);
    assert_eq!(thread_box.code, 0, "{}", thread_box.stdout);
    let made_thread = mock.seen().into_iter().find(|r| r.method == "POST" && r.path() == "/sandboxes").unwrap().body;
    assert_eq!(made_thread["spec"]["lifecycle"]["expirationPolicies"], json!([{ "type": "ttl-idle", "value": "14d", "action": "delete" }]));
    plugin.run(&["destroy", "--", thread_box.json["id"].as_str().unwrap()]);

    assert_eq!(plugin.run(&["status", "--", &id]).json, json!({ "id": id, "state": "running" }));
    let listed = plugin.run(&["list"]);
    assert_eq!(listed.json["sandboxes"].as_array().unwrap().len(), 1, "pill's alone: {}", listed.stdout);
    assert_eq!(listed.json["sandboxes"][0]["thread"], "thr_01ABC");
    assert_eq!((listed.json["sandboxes"][0]["vcpu"].as_u64(), listed.json["sandboxes"][0]["mem_gb"].as_u64()), (Some(4), Some(8)));
    state.lock().unwrap().bare_list = true;
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 1 }));

    // stop archives; resume unarchives and waits; kill archives too.
    assert_eq!(plugin.run(&["stop", "--", &id]).json["state"], "stopped");
    assert_eq!(plugin.run(&["status", "--", &id]).json["state"], "stopped");
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 0 }));
    assert_eq!(plugin.run(&["resume", "--", &id]).json, json!({ "id": id, "state": "running" }));
    assert!(mock.seen().iter().any(|r| r.path().ends_with("/unarchive")));
    mock.forget();
    assert_eq!(plugin.run(&["resume", "--", &id]).json["state"], "running");
    assert!(mock.seen().iter().any(|r| r.path() == "/health"), "a running sandbox is woken from standby");
    assert_eq!(plugin.run(&["kill", "--", &id]).json["state"], "stopped");

    assert_eq!(plugin.run(&["destroy", "--", &id]).json, json!({ "id": id, "state": "destroyed" }));
    assert_eq!(plugin.run(&["destroy", "--", &id]).code, 0);
    assert_eq!(plugin.run(&["kill", "--", &id]).json["state"], "stopped");
    assert_eq!(plugin.run(&["status", "--", &id]).error_code(), Some("not_found"));
    assert_eq!(plugin.run(&["stop", "--", &id]).error_code(), Some("not_found"));
}

#[test]
fn a_sandbox_blaxel_deleted_is_snapshot_expired_and_a_failed_create_is_cleaned_up() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().sandboxes.get_mut(&id).unwrap()["status"] = json!("TERMINATED");
    assert_eq!(plugin.run(&["resume", "--", &id]).error_code(), Some("snapshot_expired"));
    state.lock().unwrap().create_fails = true;
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_f"]);
    assert_eq!((out.code, out.error_code()), (1, Some("create_failed")), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("image pull failed"));
    assert!(mock.seen().iter().any(|r| r.method == "DELETE" && r.path().starts_with("/sandboxes/pill-thr-f-")), "a failed sandbox is deleted");
}

#[test]
fn a_used_up_quota_is_capacity_exhausted_whatever_its_status() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    for status in [403, 429, 400, 503] {
        state.lock().unwrap().create_refused = Some((status, "QUOTA_EXCEEDED"));
        let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
        assert_eq!((out.code, out.error_code()), (1, Some("capacity_exhausted")), "{status}: {}", out.stdout);
    }
    // Any other 403 is still a bad key.
    state.lock().unwrap().create_refused = Some((403, "FORBIDDEN"));
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "t"]).error_code(), Some("unauthorized"));
}

#[test]
fn stopping_a_sandbox_in_standby_is_stopped() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    {
        let mut s = state.lock().unwrap();
        s.archive_conflict = true;
        s.sandboxes.get_mut(&id).unwrap()["state"] = json!("STANDBY");
    }
    assert_eq!(plugin.run(&["stop", "--", &id]).json, json!({ "id": id, "state": "stopped" }));
}

#[test]
fn a_stale_archived_read_after_unarchive_is_waited_out() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    plugin.run(&["stop", "--", &id]);
    state.lock().unwrap().stale_reads = 2;
    let out = plugin.run(&["resume", "--", &id]);
    assert_eq!(out.json, json!({ "id": id, "state": "running" }), "{}", out.stdout);
}

#[test]
fn a_command_that_ends_before_its_stdin_is_written_still_answers() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().stdin_gone = true;
    let out = plugin.run_with(&["exec", "--", &id, "true"], Some(b"unread".as_slice()), &[]);
    assert_eq!((out.code, out.stderr.as_str()), (3, "warn"), "{}", out.stdout);
    assert!(out.stdout.starts_with("ran: true in /blaxel/work"), "{}", out.stdout);
}

#[test]
fn a_command_past_its_time_is_stopped_with_exit_124() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock).env("PILL_SANDBOX_BLAXEL_COMMAND_S", "1");
    let id = create(&plugin);
    state.lock().unwrap().processes_hang = true;
    let out = plugin.run(&["exec", "--", &id, "sleep", "999"]);
    assert_eq!(out.code, 124, "{}", out.stdout);
    assert_eq!(out.stdout, "partial");
    assert!(out.stderr.contains("ran past 1 s and was stopped"), "{}", out.stderr);
    let started = mock.seen().into_iter().find(|r| r.path() == "/process").unwrap().body;
    let name = started["name"].as_str().unwrap().to_owned();
    assert!(mock.seen().iter().any(|r| r.method == "DELETE" && r.path() == format!("/process/{name}")), "the command is stopped");
}

#[test]
fn blaxel_s_worded_errors_get_a_code() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().archive_conflict = true;
    let out = plugin.run(&["stop", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("http_409")), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("Sandbox is busy"));
}

#[test]
fn exec_runs_in_the_work_folder_and_feeds_stdin() {
    let (mock, _) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    let out = plugin.run_with(&["exec", "--", &id, "sh", "-c", "cat >> f"], Some(b"hello stdin".as_slice()), &[]);
    assert_eq!(out.code, 3, "{}", out.stdout);
    assert_eq!(out.stdout, "ran: sh -c 'cat >> f' in /blaxel/work\nstdin: hello stdin");
    assert_eq!(out.stderr, "warn");
    let seen = mock.seen();
    let started = seen.iter().find(|r| r.path() == "/process").unwrap();
    assert_eq!((started.body["waitForCompletion"].as_bool(), started.body["stdin"].as_bool()), (Some(false), Some(true)));
    let fed = seen.iter().find(|r| r.path().ends_with("/stdin") && r.method == "POST").unwrap();
    assert_eq!(fed.header("content-type"), Some("application/octet-stream"));
    assert!(seen.iter().any(|r| r.path().ends_with("/stdin") && r.method == "DELETE"), "stdin is closed");
    // No stdin: no pipe asked for.
    mock.forget();
    assert_eq!(plugin.run(&["exec", "--", &id, "true"]).code, 3);
    assert_eq!(mock.seen().iter().find(|r| r.path() == "/process").unwrap().body["stdin"], false);
}

#[test]
fn a_private_preview_carries_its_token_in_headers() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    // v1.4: it says when its token runs out, 30 days from now.
    let expires = out.json["expires_at"].as_i64().unwrap();
    let days_30 = pill_sandbox_sdk::util::now_s() + 30 * 86_400;
    assert!((days_30 - 60..=days_30).contains(&(expires / 1000)), "{expires}");
    assert_eq!(out.json, json!({ "url": "https://pill-p9487-abc.us-pdx-1.preview.bl.run", "port": 9487, "public": false, "headers": { "X-Blaxel-Preview-Token": PREVIEW_TOKEN }, "expires_at": expires, "lifetime": "ttl" }));
    let made = mock.seen().into_iter().find(|r| r.method == "POST" && r.path().ends_with("/previews")).unwrap();
    assert_eq!(made.body, json!({ "metadata": { "name": "pill-p9487" }, "spec": { "port": 9487, "public": false } }));
    // The preview's own origin, no path or query: the hub's paths go to the port as they are.
    let url = out.json["url"].as_str().unwrap();
    assert_eq!(url.matches('/').count(), 2, "{url}");
    assert!(!url.contains('?'), "{url}");
    let token = mock.seen().into_iter().find(|r| r.path().ends_with("/tokens")).unwrap();
    assert_eq!(token.body["spec"]["expiresAt"], pill_sandbox_blaxel::rfc3339(expires / 1000), "the time Blaxel was asked");
    // pill's older tokens of the preview are deleted once a new one is made;
    // the new one, and tokens pill did not make, are kept.
    state.lock().unwrap().tokens.splice(0..0, ["pill-older1".to_owned(), "someone-else".to_owned()]);
    // Asked again: the same preview, reused.
    let again = plugin.run(&["endpoint", "--", &id, "--port", "9487"]);
    assert_eq!((again.code, again.json["url"].as_str()), (0, out.json["url"].as_str()), "{}", again.stdout);
    let left = state.lock().unwrap().tokens.clone();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.contains(&"someone-else".to_owned()) && left.iter().any(|n| n.starts_with("pill-")) && !left.contains(&"pill-older1".to_owned()), "{left:?}");
}

#[test]
fn revoking_a_port_deletes_its_tokens_and_its_preview() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    let revoke = |args: &[&str]| plugin.run(&[&["endpoint-revoke"][..], args].concat());
    // Never opened: nothing to end, said so.
    let out = revoke(&["--port", "9487", "--", &id]);
    assert_eq!((out.code, &out.json), (0, &json!({ "port": 9487, "public": false, "revoked": true, "was_open": false })), "{}", out.stdout);
    for port in ["9487", "3000"] {
        assert_eq!(plugin.run(&["endpoint", "--port", port, "--", &id]).code, 0);
    }
    assert_eq!(plugin.run(&["endpoint", "--port", "9487", "--public", "--", &id]).code, 0);
    state.lock().unwrap().tokens.push("someone-else".to_owned());
    mock.forget();
    // The options after the id too.
    let out = revoke(&["--", &id, "--port", "9487"]);
    assert_eq!((out.code, &out.json), (0, &json!({ "port": 9487, "public": false, "revoked": true, "was_open": true })), "{}", out.stdout);
    let deleted: Vec<String> = mock.seen().into_iter().filter(|r| r.method == "DELETE").map(|r| r.path().to_owned()).collect();
    assert!(deleted.len() >= 2 && deleted.last().unwrap().ends_with("/previews/pill-p9487"), "the tokens, then the preview: {deleted:?}");
    assert!(deleted.iter().all(|p| p.contains("/previews/pill-p9487") && !p.contains("someone-else")), "{deleted:?}");
    // The port's private preview alone: another port's, and its public one, stay.
    let left: Vec<String> = state.lock().unwrap().previews.keys().cloned().collect();
    assert_eq!(left, ["pill-p3000", "pill-p9487-public"]);
    // Again: nothing was open, and still revoked.
    let out = revoke(&["--port", "9487", "--", &id]);
    assert_eq!((out.json["revoked"].as_bool(), out.json["was_open"].as_bool()), (Some(true), Some(false)), "{}", out.stdout);
    let out = revoke(&["--port", "9487", "--public", "--", &id]);
    assert_eq!((out.json["public"].as_bool(), out.json["was_open"].as_bool()), (Some(true), Some(true)), "{}", out.stdout);
    // A sandbox Blaxel does not have, or has deleted, is never a revoke that
    // worked: its links may be open where this key does not reach.
    let out = revoke(&["--port", "9487", "--", "pill-gone"]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_found")), "{}", out.stdout);
    assert!(out.json.get("revoked").is_none(), "{}", out.stdout);
    state.lock().unwrap().sandboxes.get_mut(&id).unwrap()["status"] = json!("TERMINATED");
    let out = revoke(&["--port", "9487", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_found")), "{}", out.stdout);
    assert_eq!(revoke(&["--port", "8080", "--", &id]).error_code(), Some("invalid_input"));
    assert_eq!(revoke(&["--", &id]).code, 2, "a port is always named");
}

#[test]
fn a_revoke_that_did_not_end_every_link_fails_and_shows_no_token() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock).env("PILL_SANDBOX_BLAXEL_DEADLINE_MS", "1500");
    let id = create(&plugin);
    assert_eq!(plugin.run(&["endpoint", "--port", "9487", "--", &id]).code, 0);
    state.lock().unwrap().token_delete_fails = true;
    let out = plugin.run(&["endpoint-revoke", "--port", "9487", "--", &id]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(out.json.get("revoked").is_none() && !out.stdout.contains("value-of-"), "{}", out.stdout);
    // Deleted, says Blaxel, and served all the same: never said revoked.
    {
        let mut s = state.lock().unwrap();
        s.token_delete_fails = false;
        s.delete_ignored = true;
    }
    let out = plugin.run(&["endpoint-revoke", "--port", "9487", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("timeout")), "{}", out.stdout);
    state.lock().unwrap().delete_ignored = false;
    // Nor does the preview's own delete or read show one, the tokens gone.
    for on in ["DELETE", "GET"] {
        {
            let mut s = state.lock().unwrap();
            s.tokens = vec!["pill-leaky".to_owned()];
            s.preview_fails_on = Some(on);
        }
        assert_eq!(state.lock().unwrap().previews.len(), 1, "the premise: the preview is there");
        let out = plugin.run(&["endpoint-revoke", "--port", "9487", "--", &id]);
        assert_eq!(out.code, 1, "{on}: {}", out.stdout);
        assert!(!out.stdout.contains("value-of-") && !out.stderr.contains("value-of-") && out.stdout.contains("[redacted]"), "{on}: {} {}", out.stdout, out.stderr);
        let mut s = state.lock().unwrap();
        s.preview_fails_on = None;
        s.previews.insert("pill-p9487".to_owned(), json!({ "metadata": { "name": "pill-p9487" }, "spec": { "port": 9487, "public": false } }));
    }
    let out = plugin.run(&["endpoint-revoke", "--port", "9487", "--", &id]);
    assert_eq!((out.code, out.json["revoked"].as_bool()), (0, Some(true)), "{}", out.stdout);
}

/// Being deleted is not deleted: a revoke is said to have worked only once
/// Blaxel no longer has the preview, and out of time first it has not.
#[test]
fn a_revoke_waits_until_blaxel_no_longer_has_the_preview() {
    let (mock, state) = blaxel();
    let id = create(&plugin(&mock));
    let open = || assert_eq!(plugin(&mock).run(&["endpoint", "--port", "9487", "--", &id]).code, 0);
    open();
    state.lock().unwrap().deleting_for = 4;
    let out = plugin(&mock).run(&["endpoint-revoke", "--port", "9487", "--", &id]);
    assert_eq!((out.code, out.json["was_open"].as_bool()), (0, Some(true)), "{}", out.stdout);
    {
        let s = state.lock().unwrap();
        assert!(s.deleting_for == 0 && s.previews.is_empty(), "waited out: {:?}", s.previews);
    }
    open();
    state.lock().unwrap().deleting_for = 1_000_000;
    let out = plugin(&mock).env("PILL_SANDBOX_BLAXEL_DEADLINE_MS", "1500").run(&["endpoint-revoke", "--port", "9487", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("timeout")), "{}", out.stdout);
    assert!(out.json.get("revoked").is_none(), "{}", out.stdout);
    // Ended and kept on record: deleted again, as a sandbox is.
    {
        let mut s = state.lock().unwrap();
        s.deleting_for = 0;
        s.previews.clear();
        s.ends_on_record = true;
    }
    open();
    let out = plugin(&mock).run(&["endpoint-revoke", "--port", "9487", "--", &id]);
    assert_eq!((out.code, out.json["revoked"].as_bool()), (0, Some(true)), "{}", out.stdout);
    assert!(state.lock().unwrap().previews.is_empty());
}

#[test]
fn a_port_just_revoked_gets_a_new_preview_once_blaxel_deleted_the_last() {
    let (mock, state) = blaxel();
    let id = create(&plugin(&mock));
    // Never the one going, on which a token would open nothing; one ended
    // and kept on record is deleted again.
    for (status, looks) in [("DELETING", 4), ("TERMINATED", 0)] {
        assert_eq!(plugin(&mock).run(&["endpoint", "--port", "9487", "--", &id]).code, 0);
        {
            let mut s = state.lock().unwrap();
            s.previews.get_mut("pill-p9487").unwrap()["status"] = json!(status);
            s.deleting_for = looks;
        }
        let out = plugin(&mock).run(&["endpoint", "--port", "9487", "--", &id]);
        assert_eq!((out.code, out.json["public"].as_bool()), (0, Some(false)), "{status}: {}", out.stdout);
        assert!(state.lock().unwrap().previews["pill-p9487"].get("status").is_none(), "{status}: made afresh");
    }
    // Neither made nor there until the time is up: asked again, never said
    // to be a sandbox or port that is not there.
    state.lock().unwrap().previews.clear();
    state.lock().unwrap().name_held = true;
    let out = plugin(&mock).env("PILL_SANDBOX_BLAXEL_DEADLINE_MS", "1500").run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("timeout")), "{}", out.stdout);
}

#[test]
fn blaxel_s_own_ports_are_refused_before_anything_is_asked() {
    let (mock, _) = blaxel();
    let plugin = plugin(&mock);
    for port in ["80", "443", "8080"] {
        let out = plugin.run(&["endpoint", "--port", port, "--", "pill-x"]);
        assert_eq!((out.code, out.error_code()), (2, Some("invalid_input")), "{port}: {}", out.stdout);
    }
    assert!(mock.seen().is_empty(), "{:?}", mock.seen());
}

#[test]
fn a_preview_that_is_not_private_gives_no_url() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().previews_public = true;
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_private")));
    assert!(!out.stdout.contains("preview.bl.run"), "{}", out.stdout);
    // `--public` asks for it, with no token.
    mock.forget();
    let out = plugin.run(&["endpoint", "--port", "5173", "--public", "--", &id]);
    assert_eq!((out.code, out.json["public"].as_bool()), (0, Some(true)), "{}", out.stdout);
    assert!(out.json.get("headers").is_none() && out.json.get("expires_at").is_none() && out.json.get("lifetime").is_none(), "{}", out.stdout);
    assert!(!mock.seen().iter().any(|r| r.path().ends_with("/tokens")));
}

#[test]
fn a_failure_after_the_token_was_made_never_shows_it() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().preview_read_leaks = true;
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("[redacted]"), "{}", out.stdout);
    // Where the SDK cuts an error at 500 characters: hidden before the cut.
    {
        let mut s = state.lock().unwrap();
        s.preview_read_pads = true;
        s.previews.clear();
        s.token_made = false;
    }
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(!out.stdout.contains(&PREVIEW_TOKEN[..5]), "{}", out.stdout);
}

#[test]
fn what_blaxel_has_not_is_said_plainly() {
    let (mock, _) = blaxel();
    let plugin = plugin(&mock);
    assert_eq!(plugin.run(&["warm", "list"]).code, 3);
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "t", "--from", "b"]).code, 2);
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "t", "--size", "medium"]).error_code(), Some("invalid_input"));
    let d = Plugin::new(BIN).run(&["describe"]);
    assert_eq!((d.code, d.json["name"].as_str()), (0, Some("blaxel.ai")));
    assert!(mock.seen().is_empty(), "{:?}", mock.seen());
}

/// Every byte value, `n` bytes long.
fn every_byte(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 256) as u8).collect()
}

#[test]
fn exec_output_is_read_raw_from_files_byte_for_byte() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    // Past Blaxel's 64 KiB record and its 128 KiB: binary, all 256 values.
    let (stdout, stderr) = (every_byte(262_144 + 7), [b"err\xff\x00".as_slice(), &every_byte(300)].concat());
    state.lock().unwrap().output = Some((stdout.clone(), stderr.clone(), 5));
    let input = every_byte(256);
    let out = plugin.run_with(&["exec", "--", &id, "cat"], Some(input.as_slice()), &[]);
    assert_eq!(out.code, 5, "{}", out.stderr);
    assert_eq!(out.raw_stdout.len(), stdout.len());
    assert!(out.raw_stdout == stdout, "stdout came back changed");
    assert_eq!(out.stderr, String::from_utf8_lossy(&stderr), "stderr apart from stdout");
    let seen = mock.seen();
    // The command's output went to a private folder of its own, the line
    // itself run unchanged after it, and its stdin fed whole.
    let started = seen.iter().find(|r| r.path() == "/process").unwrap();
    let command = started.body["command"].as_str().unwrap();
    let (dir, line) = command.split_once('\n').unwrap();
    assert_eq!(line, "cat");
    let folder = dir.strip_prefix("mkdir -m 700 '").and_then(|d| d.split('\'').next()).unwrap().to_owned();
    assert!(folder.starts_with("/tmp/.pill-exec-") && folder.len() == "/tmp/.pill-exec-".len() + 16, "{folder}");
    assert_eq!(dir, format!("mkdir -m 700 '{folder}' && exec >'{folder}/out' 2>'{folder}/err'"));
    assert_eq!(started.body["workingDir"], "/blaxel/work");
    let fed = seen.iter().find(|r| r.method == "POST" && r.path().ends_with("/stdin")).unwrap();
    assert!(fed.raw_body == input, "stdin went changed");
    // Read raw from the Data Plane's filesystem, then the folder removed.
    for file in ["out", "err"] {
        let read = seen.iter().find(|r| r.method == "GET" && r.path() == format!("/filesystem/{folder}/{file}")).unwrap_or_else(|| panic!("{file} not read"));
        assert_eq!(read.header("accept"), Some("application/octet-stream"));
    }
    assert!(seen.iter().any(|r| r.method == "DELETE" && r.target == format!("/filesystem/{folder}?recursive=true")));
    let s = state.lock().unwrap();
    assert_eq!(s.removed, vec![folder]);
    assert!(s.files.is_empty(), "{:?}", s.files.keys());
}

#[test]
fn large_text_output_is_whole_and_exit_zero_passes() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    let text: Vec<u8> = (1..=100_000).flat_map(|n| format!("{n}\n").into_bytes()).collect();
    state.lock().unwrap().output = Some((text.clone(), Vec::new(), 0));
    let out = plugin.run(&["exec", "--", &id, "seq", "1", "100000"]);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert!(out.raw_stdout == text, "{} of {} bytes", out.raw_stdout.len(), text.len());
    assert!(!out.stdout.contains("truncated"));
}

#[test]
fn output_past_4_mib_is_cut_there_with_a_note_never_held_whole() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    let most = pill_sandbox_blaxel::EXEC_OUTPUT_MOST;
    let big: Vec<u8> = (0..most + 300_000).map(|i| (i % 251) as u8).collect();
    state.lock().unwrap().output = Some((big.clone(), b"err".to_vec(), 0));
    let out = plugin.run(&["exec", "--", &id, "cat", "big"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.raw_stdout == big[..most], "{} bytes back, want the first {most}", out.raw_stdout.len());
    assert!(out.stderr.starts_with("err") && out.stderr.contains("pill-sandbox-blaxel: the command's output was cut at 4 MiB"), "{}", out.stderr);
}

#[test]
fn output_files_not_made_fall_back_to_the_record() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().no_output_files = true;
    let out = plugin.run(&["exec", "--", &id, "true"]);
    assert_eq!((out.code, out.stdout.as_str(), out.stderr.as_str()), (3, "ran: true in /blaxel/work\nstdin: ", "warn"));
}

#[test]
fn destroy_waits_until_blaxel_no_longer_has_it_deleting_again_once_terminated() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    mock.forget();
    assert_eq!(plugin.run(&["destroy", "--", &id]).json, json!({ "id": id, "state": "destroyed" }));
    assert!(!state.lock().unwrap().sandboxes.contains_key(&id), "a TERMINATED record is left behind");
    let deletes = mock.seen().iter().filter(|r| r.method == "DELETE" && r.path() == format!("/sandboxes/{id}")).count();
    assert!(deletes >= 2, "deleted again once TERMINATED: {deletes} DELETE(s)");
    assert!(mock.seen().iter().any(|r| r.method == "GET" && r.path() == format!("/sandboxes/{id}")), "looked at until gone");
    assert_eq!(plugin.run(&["status", "--", &id]).error_code(), Some("not_found"));
    // Found TERMINATED already (a destroy cut short before): deleted again.
    let other = create(&plugin);
    state.lock().unwrap().sandboxes.get_mut(&other).unwrap()["status"] = json!("TERMINATED");
    assert_eq!(plugin.run(&["destroy", "--", &other]).json["state"], "destroyed");
    assert!(!state.lock().unwrap().sandboxes.contains_key(&other));
}

#[test]
fn a_sandbox_being_deleted_or_deleted_is_not_found() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    for gone in ["DELETING", "TERMINATED", "DELETED"] {
        {
            let mut s = state.lock().unwrap();
            let sbx = s.sandboxes.get_mut(&id).unwrap();
            sbx["status"] = json!(gone);
            sbx["deletingFor"] = json!(99);
            sbx["state"] = json!("STANDBY");
        }
        let out = plugin.run(&["status", "--", &id]);
        assert_eq!((out.code, out.error_code()), (1, Some("not_found")), "{gone}: {}", out.stdout);
        assert!(!out.stdout.contains("stopped"), "{gone}: {}", out.stdout);
        assert_eq!(plugin.run(&["exec", "--", &id, "true"]).error_code(), Some("not_found"), "{gone}");
        assert_eq!(plugin.run(&["list"]).json["sandboxes"], json!([]), "{gone}");
    }
    // A stop on one is refused (`not_found`); a kill takes it as stopped.
    state.lock().unwrap().archive_disabled = true;
    assert_eq!(plugin.run(&["stop", "--", &id]).error_code(), Some("not_found"));
    assert_eq!(plugin.run(&["kill", "--", &id]).json["state"], "stopped");
}

#[test]
fn without_archive_stop_waits_for_standby_and_resume_wakes_it() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    {
        let mut s = state.lock().unwrap();
        s.archive_disabled = true;
        s.standby_in = Some(3);
        s.wake_lag = 2;
    }
    for command in ["stop", "kill"] {
        let out = plugin.run(&[command, "--", &id]);
        assert_eq!(out.json, json!({ "id": id, "state": "stopped" }), "{command}: {}", out.stdout);
        assert!(!mock.seen().iter().any(|r| r.path() == "/health" || r.path() == "/process"), "{command}: the Data Plane is left alone while it idles");
        assert_eq!(plugin.run(&["status", "--", &id]).json["state"], "stopped");
        assert_eq!(plugin.run(&["count"]).json, json!({ "active": 0 }));
        state.lock().unwrap().standby_in = None;
        // Resume wakes it and answers once Blaxel no longer says standby.
        let out = plugin.run(&["resume", "--", &id]);
        assert_eq!(out.json, json!({ "id": id, "state": "running" }), "{}", out.stdout);
        assert!(mock.seen().iter().any(|r| r.path() == "/health"));
        assert_eq!(plugin.run(&["status", "--", &id]).json["state"], "running");
        // Its work kept: the same sandbox runs commands again.
        assert_eq!(plugin.run(&["exec", "--", &id, "true"]).code, 3);
        mock.forget();
        state.lock().unwrap().standby_in = Some(3);
    }
    assert!(!mock.seen().iter().any(|r| r.path().ends_with("/unarchive")));
}

#[test]
fn a_stop_whose_standby_outlasts_the_call_is_sandbox_stopping() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock).env("PILL_SANDBOX_BLAXEL_STOP_WAIT_MS", "1500");
    let id = create(&plugin);
    state.lock().unwrap().archive_disabled = true;
    let out = plugin.run(&["stop", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("sandbox_stopping")), "{}", out.stdout);
    assert!(out.took < std::time::Duration::from_secs(10), "{:?}", out.took);
    assert_eq!(plugin.run(&["status", "--", &id]).json["state"], "running");
}

#[test]
fn blaxel_passes_the_sdk_conformance_checks() {
    let (mock, _) = blaxel();
    let plugin = plugin(&mock);
    conformance::ids_are_checked_first(&plugin, &mock, &["status", "stop", "kill", "destroy", "resume", "exec", "sync", "endpoint"]);
    conformance::refusals_are_json(&plugin, &mock, &["status", "--", "pill-x"], true);
    // `stop`, not `kill`: a kill takes a sandbox already gone (404) as stopped.
    conformance::refusals_are_json(&plugin, &mock, &["stop", "--", "pill-x"], true);
    conformance::broken_answers_are_json(&plugin, &mock, &["status", "--", "pill-x"]);
    conformance::broken_answers_are_json(&plugin, &mock, &["list"]);
    for args in [vec!["status", "--", "pill-x"], vec!["create", "--image", "default", "--thread", "t"], vec!["exec", "--", "pill-x", "true"], vec!["endpoint", "--port", "9487", "--", "pill-x"], vec!["count"]] {
        conformance::no_secret_is_echoed(&plugin, &mock, &args);
    }
    conformance::answers_within_its_time(&plugin, &mock, &["resume", "--", "pill-x"], 5);
    conformance::answers_within_its_time(&plugin, &mock, &["create", "--image", "default", "--thread", "t"], 5);
}

#[test]
fn a_failed_sandbox_that_cannot_be_deleted_is_starting() {
    let (mock, state) = blaxel();
    let plugin = plugin(&mock);
    let create = ["create", "--image", "default", "--thread", "thr_f"];
    {
        let mut s = state.lock().unwrap();
        (s.create_fails, s.delete_refused) = (true, Some(503));
    }
    let out = plugin.run(&create);
    let id = state.lock().unwrap().sandboxes.keys().next().unwrap().clone();
    assert_eq!((out.code, &out.json), (0, &json!({ "id": id, "state": "starting", "image": "default" })), "{}", out.stdout);
    assert!(out.stderr.contains("could not be deleted, and is said to be starting"), "{}", out.stderr);
    assert!(out.stderr.contains("image pull failed"), "{}", out.stderr);
    // One that cannot be looked at is deleted too, and kept when it cannot be.
    state.lock().unwrap().read_refused = Some(403);
    assert_eq!(plugin.run(&create).json["state"], "starting");
    state.lock().unwrap().delete_refused = None;
    mock.forget();
    let out = plugin.run(&create);
    assert_eq!((out.code, out.error_code()), (1, Some("unauthorized")), "{}", out.stdout);
    assert!(mock.seen().iter().any(|r| r.method == "DELETE"), "never left behind");
}
