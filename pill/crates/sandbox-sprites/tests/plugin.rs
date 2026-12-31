//! `pill-sandbox-sprites` run as pill runs it, against a stand-in Sprites 2
//! API (`pill_sandbox_sdk::testing`): the lifecycle, `endpoint`'s narrowed
//! token, faults, secret-echo traps, and the SDK's conformance checks.

use base64::Engine;
use pill_sandbox_sdk::testing::{conformance, Fault, MockApi, Plugin, Reply, Seen};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

const TOKEN: &str = "sprites_test_tok_7f6e5d4c";
const NARROWED: &str = "fm2_narrowed_service_proxy_91a2";
const BIN: &str = env!("CARGO_BIN_EXE_pill-sandbox-sprites");

#[derive(Default)]
struct State {
    sprites: BTreeMap<String, Value>,
    /// What `POST /exec` answers, as NDJSON lines, instead of running it.
    exec_lines: Option<Vec<Value>>,
    /// What an exec ran last, and the files written.
    files: BTreeMap<String, Vec<u8>>,
    /// `POST /v1/tokens/attenuate`: `None` narrows; else this status.
    attenuate_refused: Option<u16>,
    /// Attenuate answers the token it was sent, unchanged.
    attenuate_echoes: bool,
    /// Attenuate answers this token.
    attenuate_token: Option<String>,
    /// A service's `exposure` as Sprites reports it.
    exposure: Option<&'static str>,
    /// The service's read back fails with an error that holds the narrowed token.
    service_read_leaks: bool,
    /// ...with the token placed where the SDK cuts an error at 500 characters.
    service_read_pads: bool,
    /// The next exec fails (500) before it ran.
    exec_fails_once: bool,
    /// Creates are refused with this status and code.
    create_refused: Option<(u16, &'static str)>,
    /// The state a Sprite is made in (`running` when `None`).
    made_as: Option<&'static str>,
    /// Deletes, and a Sprite's reads, are refused with this status.
    delete_refused: Option<u16>,
    read_refused: Option<u16>,
    /// Stops and suspends get no answer, and do nothing.
    stop_unanswered: bool,
    /// Starts answer with an error event.
    start_fails: bool,
    /// `/home/sprite/.pill-stdin` is not made yet: a write into it with no
    /// parents made fails as Sprites' does (500), until an exec makes it.
    stdin_dir_missing: bool,
    /// Writes and execs seen while the folder was missing.
    stdin_dir_made_by: Option<String>,
    /// An exec's stdout is its stdin file's bytes alone (`cat`).
    exec_cats: bool,
    /// After a delete, a Sprite is still read this many times (in
    /// `delete_lingers_as`) before it answers 404, as Sprites 2's does.
    delete_lingers: u32,
    delete_lingers_as: Option<&'static str>,
    /// Sprites being deleted, and the reads each has left.
    deleting: BTreeMap<String, u32>,
    /// The organization's name in a service's URL (`acme` when `None`).
    org: Option<String>,
}

const STDIN_DIR: &str = "/home/sprite/.pill-stdin";

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn query_value<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|kv| kv.strip_prefix(key).and_then(|v| v.strip_prefix('=')))
}

fn ndjson(lines: &[Value]) -> Reply {
    let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
    Reply::raw(200, &body)
}

fn sprite(name: &str, status: &str, body: &Value) -> Value {
    json!({ "id": format!("id-{name}"), "name": name, "status": status, "labels": body["labels"], "config": body["config"], "created_at": "2026-12-16T00:00:00Z", "url": format!("https://{name}-acme.sprites.app"), "organization": "acme" })
}

fn handle(state: &Mutex<State>, req: &Seen) -> Reply {
    let mut s = state.lock().unwrap();
    let path = req.path().to_owned();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (req.method.as_str(), parts.as_slice()) {
        ("POST", ["v1", "sprites"]) => {
            if let Some((status, code)) = s.create_refused {
                return Reply::error(status, code, "no room");
            }
            let name = req.body["name"].as_str().unwrap_or("").to_owned();
            if s.sprites.contains_key(&name) {
                return Reply::error(409, "already_exists", "taken");
            }
            let mut made = sprite(&name, s.made_as.unwrap_or("running"), &req.body);
            if s.made_as.is_some() {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
                made["created_at_ms"] = json!(now);
                made["last_running_at"] = Value::Null;
            }
            s.sprites.insert(name, made.clone());
            Reply::json(201, made)
        }
        ("GET", ["v1", "sprites"]) => {
            let all: Vec<Value> = s.sprites.values().cloned().collect();
            Reply::json(200, json!({ "sprites": all, "has_more": false, "next_continuation_token": null, "running": 0, "warm": 0, "cold": 0, "suspended": 0 }))
        }
        ("GET", ["v1", "sprites", _]) if s.read_refused.is_some() => Reply::error(s.read_refused.unwrap(), "refused", "no"),
        ("DELETE", ["v1", "sprites", _]) if s.delete_refused.is_some() => Reply::error(s.delete_refused.unwrap(), "refused", "not now"),
        ("GET", ["v1", "sprites", name]) => {
            if let Some(left) = s.deleting.get_mut(*name) {
                if *left == 0 {
                    s.deleting.remove(*name);
                    s.sprites.remove(*name);
                } else {
                    *left -= 1;
                }
            }
            match s.sprites.get(*name) {
                Some(sp) => Reply::json(200, sp.clone()),
                None => Reply::error(404, "not_found", "no such sprite"),
            }
        }
        ("PUT", ["v1", "sprites", name]) => {
            let Some(sp) = s.sprites.get_mut(*name) else { return Reply::error(404, "not_found", "no such sprite") };
            sp["url_settings"] = req.body["url_settings"].clone();
            Reply::json(200, sp.clone())
        }
        ("DELETE", ["v1", "sprites", name]) => {
            let (lingers, lingers_as) = (s.delete_lingers, s.delete_lingers_as.unwrap_or("deleting"));
            if lingers == 0 {
                return match s.sprites.remove(*name) {
                    Some(_) => Reply::json(204, Value::Null),
                    None => Reply::error(404, "not_found", "no such sprite"),
                };
            }
            let Some(sp) = s.sprites.get_mut(*name) else { return Reply::error(404, "not_found", "no such sprite") };
            sp["status"] = json!(lingers_as);
            s.deleting.entry((*name).to_owned()).or_insert(lingers);
            Reply::json(204, Value::Null)
        }
        ("POST", ["v1", "sprites", _, "suspend" | "stop"]) if s.stop_unanswered => Reply::fault(Fault::Close),
        ("POST", ["v1", "sprites", name, action @ ("suspend" | "stop" | "start")]) => {
            let fails = s.start_fails;
            let Some(sp) = s.sprites.get_mut(*name) else { return Reply::error(404, "not_found", "no such sprite") };
            match *action {
                "start" if fails => ndjson(&[json!({ "type": "sprite_status", "accepted": "start" }), json!({ "type": "error", "error": { "code": "boot_failed", "message": "no machine", "details": {}, "request_id": null } })]),
                "start" => {
                    sp["status"] = json!("running");
                    ndjson(&[json!({ "type": "sprite_status", "accepted": "start" }), json!({ "type": "sprite_resumed", "status": "running" })])
                }
                "suspend" => {
                    sp["status"] = json!("suspended");
                    ndjson(&[json!({ "type": "sprite_status", "accepted": "suspend" }), json!({ "type": "sprite_stopped", "mode": "suspend" })])
                }
                _ => {
                    sp["status"] = json!("warm");
                    ndjson(&[json!({ "type": "sprite_status", "accepted": "stop" }), json!({ "type": "sprite_stopped", "mode": "warm" })])
                }
            }
        }
        ("PUT", ["v1", "sprites", name, "fs", "write"]) => {
            if !s.sprites.contains_key(*name) {
                return Reply::error(404, "not_found", "no such sprite");
            }
            let file = query_value(req.query(), "path").unwrap_or("").replace("%2F", "/");
            // As Sprites' own: a folder not there, with no parents made, is a 500.
            let parents = query_value(req.query(), "mkdirParents") != Some("false");
            if s.stdin_dir_missing && file.starts_with(&format!("{STDIN_DIR}/")) && !parents {
                return Reply::error(500, "internal_error", "Internal server error.");
            }
            let size = req.raw_body.len();
            s.files.insert(file.clone(), req.raw_body.clone());
            Reply::json(200, json!({ "path": file, "size": size, "mode": "0600" }))
        }
        ("POST", ["v1", "sprites", name, "exec"]) => {
            if !s.sprites.contains_key(*name) {
                return Reply::error(404, "not_found", "no such sprite");
            }
            if s.exec_fails_once {
                s.exec_fails_once = false;
                return Reply::error(500, "exec_unavailable", "try again");
            }
            if let Some(lines) = &s.exec_lines {
                return ndjson(lines);
            }
            // Echo the command and, when it reads a file, the file's bytes.
            let command = req.body["command"].as_str().unwrap_or("").to_owned();
            if command == format!("mkdir -p -m 700 {STDIN_DIR}") {
                s.stdin_dir_missing = false;
                s.stdin_dir_made_by = Some(command);
                return ndjson(&[json!({ "type": "exec", "exit_status": 0, "stdout": "", "stderr": "" })]);
            }
            let input = s.files.iter().find(|(f, _)| command.contains(f.as_str())).map(|(_, b)| b.clone()).unwrap_or_default();
            // A file the line removes is gone after.
            s.files.retain(|f, _| !command.contains(&format!("rm -f {f}")));
            let (stdout, stderr, exit) = if s.exec_cats { (input, b"warn".to_vec(), 0) } else { ([format!("ran: {command}\nstdin: ").into_bytes(), input].concat(), b"warn".to_vec(), 7) };
            // Text unless base64 is asked for, as Sprites 2 sends it.
            if req.body["output_encoding"] == "base64" {
                ndjson(&[json!({ "type": "exec_status" }), json!({ "type": "exec", "exit_status": exit, "encoding": "base64", "stdout": b64(&stdout), "stderr": b64(&stderr) })])
            } else {
                ndjson(&[json!({ "type": "exec_status" }), json!({ "type": "exec", "exit_status": exit, "stdout": String::from_utf8_lossy(&stdout), "stderr": String::from_utf8_lossy(&stderr) })])
            }
        }
        ("PUT", ["v1", "sprites", name, "services", service]) => {
            if !s.sprites.contains_key(*name) {
                return Reply::error(404, "not_found", "no such sprite");
            }
            let port = req.body["endpoint"]["port"].clone();
            let sp = s.sprites.get_mut(*name).unwrap();
            sp["services"][*service] = json!({ "endpoint": { "port": port, "protocol": "http" } });
            ndjson(&[json!({ "type": "service", "name": service })])
        }
        ("GET", ["v1", "sprites", name, "services", service]) => {
            if s.service_read_leaks {
                let pad = if s.service_read_pads { "x".repeat(495) } else { "could not read service for token ".into() };
                return Reply::error(500, "internal", &format!("{pad}{NARROWED}"));
            }
            let Some(sp) = s.sprites.get(*name) else { return Reply::error(404, "not_found", "no such sprite") };
            let auth = sp["url_settings"]["services"][*service]["auth"].as_str().unwrap_or("sprite");
            let exposure = s.exposure.unwrap_or(if auth == "public" { "public" } else { "authenticated" });
            Reply::json(200, json!({ "data": { "endpoint": sp["services"][*service]["endpoint"], "exposure": exposure, "public_url": format!("https://{service}--{name}--default--{}.sprites.app/", s.org.as_deref().unwrap_or("acme")) } }))
        }
        ("POST", ["v1", "tokens", "attenuate"]) => match s.attenuate_refused {
            Some(status) => Reply::error(status, "opaque_token", "this token cannot be narrowed"),
            None if s.attenuate_token.is_some() => Reply::json(200, json!({ "token": s.attenuate_token.clone() })),
            None if s.attenuate_echoes => Reply::json(200, json!({ "token": req.header("authorization").unwrap_or("").trim_start_matches("Bearer ") })),
            None => Reply::json(200, json!({ "token": NARROWED })),
        },
        _ => Reply::error(404, "not_found", "no such route"),
    }
}

fn sprites() -> (MockApi, Arc<Mutex<State>>) {
    let state = Arc::new(Mutex::new(State::default()));
    let shared = state.clone();
    let mock = MockApi::start(move |req| handle(&shared, req));
    (mock, state)
}

/// The plugin as pill runs it: its token a secret never printed, and the
/// narrowed token printed by a successful `endpoint` alone.
fn plugin(mock: &MockApi) -> Plugin {
    Plugin::new(BIN).env("SPRITES_API_URL", &mock.url).env("PILL_SANDBOX_SPRITES_POLL_MS", "10").secret("SPRITES_TOKEN", TOKEN).never_print_on_failure(NARROWED)
}

fn create(plugin: &Plugin) -> String {
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_01ABC", "--project", "prj_9"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    out.json["id"].as_str().unwrap().to_owned()
}

#[test]
fn every_request_says_the_api_version_and_carries_the_token() {
    let (mock, _) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    plugin.run(&["status", "--", &id]);
    plugin.run(&["exec", "--", &id, "true"]);
    let seen = mock.seen();
    assert!(seen.len() >= 3);
    for req in &seen {
        assert_eq!(req.header("sprites-api-version"), Some("2026-12-01"), "{} {}", req.method, req.target);
        assert_eq!(req.header("authorization"), Some(format!("Bearer {TOKEN}").as_str()), "{} {}", req.method, req.target);
    }
}

#[test]
fn the_lifecycle_runs_as_the_spec_has_it() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_01ABC", "--project", "prj_9", "--size", "large"]);
    assert_eq!((out.code, out.json["state"].as_str(), out.json["image"].as_str()), (0, Some("running"), Some("large")), "{}", out.stdout);
    let id = out.json["id"].as_str().unwrap().to_owned();
    // S3: `pill-` and 12 hex, no thread in it; the thread is a label.
    assert!(id.len() == 17 && id.starts_with("pill-") && id[5..].chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{id}");
    assert!(!id.contains("thr"), "{id}");
    let made = mock.seen().into_iter().find(|r| r.method == "POST" && r.path() == "/v1/sprites").unwrap().body;
    assert_eq!(made["config"]["max_cpus"], 8);
    assert_eq!(made["config"]["max_ram_gb"], 16);
    assert_eq!(made["url_settings"]["auth"], "sprite");
    assert_eq!(made["labels"], json!(["pill", "pill-thread-thr_01ABC", "pill-project-prj_9"]));

    assert_eq!(plugin.run(&["status", "--", &id]).json, json!({ "id": id, "state": "running" }));
    let listed = plugin.run(&["list"]);
    assert_eq!(listed.json["sandboxes"][0]["thread"], "thr_01ABC");
    assert_eq!(listed.json["sandboxes"][0]["vcpu"], 8);
    assert!(listed.json["next"].is_null());
    assert!(mock.seen().iter().any(|r| r.path() == "/v1/sprites" && r.query().contains("prefix=pill-")));
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 1 }));

    // stop suspends; kill stops now (force); resume starts it again.
    assert_eq!(plugin.run(&["stop", "--", &id]).json["state"], "stopped");
    assert_eq!(state.lock().unwrap().sprites[&id]["status"], "suspended");
    assert_eq!(plugin.run(&["status", "--", &id]).json["state"], "stopped");
    assert_eq!(plugin.run(&["resume", "--", &id]).json, json!({ "id": id, "state": "running" }));
    assert_eq!(plugin.run(&["kill", "--", &id]).json["state"], "stopped");
    let kill = mock.seen().into_iter().rev().find(|r| r.path().ends_with("/stop")).unwrap();
    assert_eq!(kill.body, json!({ "force": true }));
    assert_eq!(plugin.run(&["resume", "--", &id]).json["state"], "running");

    assert_eq!(plugin.run(&["destroy", "--", &id]).json, json!({ "id": id, "state": "destroyed" }));
    // Idempotent, and a kill of what is gone is stopped; anything else is not_found.
    assert_eq!(plugin.run(&["destroy", "--", &id]).code, 0);
    assert_eq!(plugin.run(&["kill", "--", &id]).json["state"], "stopped");
    let status = plugin.run(&["status", "--", &id]);
    assert_eq!((status.code, status.error_code()), (1, Some("not_found")));
    let resume = plugin.run(&["resume", "--", &id]);
    assert_eq!(resume.error_code(), Some("not_found"));
}

#[test]
fn exec_passes_output_exit_and_stdin_through() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    let out = plugin.run_with(&["exec", "--", &id, "sh", "-c", "cat >> f"], Some(b"hello stdin".as_slice()), &[]);
    assert_eq!(out.code, 7, "{}", out.stdout);
    // stdin is opened and its file removed before the command runs.
    assert!(out.stdout.contains(&format!("ran: {{ rm -f {STDIN_DIR}/")), "{}", out.stdout);
    assert!(out.stdout.contains(" && cd /home/sprite/work && sh -c 'cat >> f'; } < "), "{}", out.stdout);
    let file = out.stdout.split("} < ").nth(1).unwrap().split(' ').next().unwrap().to_owned();
    assert!(file.starts_with(&format!("{STDIN_DIR}/")), "{file}");
    assert!(out.stdout.contains(&format!("ran: {{ rm -f {file}; mkdir")), "{}", out.stdout);
    assert!(out.stdout.contains("stdin: hello stdin"), "{}", out.stdout);
    assert_eq!(out.stderr, "warn");
    let wrote = mock.seen().into_iter().find(|r| r.method == "PUT" && r.path().ends_with("/fs/write")).unwrap();
    assert_eq!((wrote.header("content-type"), wrote.raw_body.as_slice()), (Some("application/octet-stream"), b"hello stdin".as_slice()));
    let exec = mock.seen().into_iter().find(|r| r.path().ends_with("/exec")).unwrap();
    assert_eq!((exec.body["stream"].as_bool(), exec.body["timeout_ms"].as_u64()), (Some(false), Some(115_000)));
    assert_eq!(exec.body["output_encoding"], "base64");
    // The line removed its file: nothing is left.
    assert!(state.lock().unwrap().files.is_empty());
    // No stdin: nothing written, the command alone.
    mock.forget();
    let out = plugin.run(&["exec", "--", &id, "echo", "a b"]);
    assert!(out.stdout.contains("cd /home/sprite/work && echo 'a b'\n"), "{}", out.stdout);
    assert!(!mock.seen().iter().any(|r| r.path().ends_with("/fs/write")));
    // A command killed for its time: exit 124.
    state.lock().unwrap().exec_lines = Some(vec![json!({ "type": "exec_status" }), json!({ "type": "error", "error": { "code": "exec_timeout", "message": "killed", "details": {}, "request_id": null } })]);
    let out = plugin.run(&["exec", "--", &id, "sleep", "999"]);
    assert_eq!(out.code, 124);
    assert!(out.stderr.contains("ran past 115 s"));
    // An exec stream that ends early is an error, never a made-up exit.
    state.lock().unwrap().exec_lines = Some(vec![json!({ "type": "exec_status" })]);
    let out = plugin.run(&["exec", "--", &id, "true"]);
    assert_eq!((out.code, out.error_code()), (1, Some("bad_answer")));
}

fn packed_work() -> String {
    use base64::Engine;
    let mut tar = Vec::new();
    let content = b"synced!";
    let mut header = [0u8; 512];
    header[..8].copy_from_slice(b"note.txt");
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    header[124..136].copy_from_slice(format!("{:011o}\0", content.len()).as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    tar.extend_from_slice(&header);
    tar.extend_from_slice(content);
    tar.resize(tar.len().div_ceil(512) * 512, 0);
    tar.resize(tar.len() + 1024, 0);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    base64::engine::general_purpose::STANDARD.encode(gz.finish().unwrap())
}

#[test]
fn a_failed_exec_removes_its_stdin_file() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().exec_fails_once = true;
    let out = plugin.run_with(&["exec", "--", &id, "cat"], Some(b"secret input".as_slice()), &[]);
    assert_eq!((out.code, out.error_code()), (1, Some("exec_unavailable")), "{}", out.stdout);
    let execs: Vec<String> = mock.seen().into_iter().filter(|r| r.path().ends_with("/exec")).map(|r| r.body["command"].as_str().unwrap_or("").to_owned()).collect();
    assert_eq!(execs.len(), 2, "{execs:?}");
    let file = execs[0].split("} < ").nth(1).unwrap().split(' ').next().unwrap();
    assert!(file.starts_with(&format!("{STDIN_DIR}/")), "{file}");
    assert_eq!(execs[1], format!("rm -f {file}"));
    assert!(state.lock().unwrap().files.is_empty(), "the stdin file was left");
}

#[test]
fn binary_stdin_and_output_come_back_byte_for_byte() {
    // X2: every byte value through stdin, `cat`, and stdout; never lossy.
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().exec_cats = true;
    let all: Vec<u8> = (0..=255u8).cycle().take(256 * 1024).collect();
    let out = plugin.run_with(&["exec", "--", &id, "cat"], Some(all.as_slice()), &[]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.raw_stdout.len(), all.len());
    assert!(out.raw_stdout == all, "stdout changed");
    assert_eq!(out.stderr, "warn");
    // A note pill-sandbox-sprites adds goes after the command's own stderr.
    state.lock().unwrap().exec_lines = Some(vec![json!({ "type": "exec", "exit_status": 0, "encoding": "base64", "stdout": b64(&[0, 255, 128]), "stderr": b64(b"e\xff"), "truncated": true })]);
    let out = plugin.run(&["exec", "--", &id, "true"]);
    assert_eq!((out.code, out.raw_stdout.as_slice()), (0, [0u8, 255, 128].as_slice()));
    assert!(out.stderr.starts_with('e') && out.stderr.contains("output was cut at 4 MiB"), "{}", out.stderr);
}

#[test]
fn stdin_goes_to_a_folder_sprite_makes_and_owns() {
    // S1: `fs/write` writes as root; the folder is `sprite`'s (made by an
    // exec, as `sprite`, 0700) and the file 0644 in it, no parents made.
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().stdin_dir_missing = true;
    let out = plugin.run_with(&["exec", "--", &id, "cat"], Some(b"secret input".as_slice()), &[]);
    assert_eq!(out.code, 7, "{}", out.stdout);
    assert!(out.stdout.contains("stdin: secret input"), "{}", out.stdout);
    assert_eq!(state.lock().unwrap().stdin_dir_made_by.as_deref(), Some("mkdir -p -m 700 /home/sprite/.pill-stdin"));
    let seen = mock.seen();
    let writes: Vec<&Seen> = seen.iter().filter(|r| r.method == "PUT" && r.path().ends_with("/fs/write")).collect();
    assert_eq!(writes.len(), 2, "written once more after the folder was made");
    for w in &writes {
        let path = query_value(w.query(), "path").unwrap().replace("%2F", "/");
        assert!(path.starts_with(&format!("{STDIN_DIR}/")) && !path.starts_with("/tmp"), "{path}");
        assert_eq!((query_value(w.query(), "mode"), query_value(w.query(), "mkdirParents")), (Some("0644"), Some("false")), "{}", w.target);
    }
    assert!(state.lock().unwrap().files.is_empty(), "the stdin file was left");
    // The folder there: one write, no folder made again.
    mock.forget();
    state.lock().unwrap().stdin_dir_made_by = None;
    plugin.run_with(&["exec", "--", &id, "cat"], Some(b"more".as_slice()), &[]);
    assert_eq!(mock.seen().iter().filter(|r| r.path().ends_with("/fs/write")).count(), 1);
    assert!(state.lock().unwrap().stdin_dir_made_by.is_none());
    assert!(state.lock().unwrap().files.is_empty());
}

#[test]
fn a_sprite_being_deleted_is_not_found_and_destroy_waits_until_it_is_gone() {
    // X3: Sprites 2 takes a delete (204) and reads the Sprite `deleting`
    // for a second or two before it answers 404.
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().sprites.get_mut(&id).unwrap()["status"] = json!("deleting");
    let status = plugin.run(&["status", "--", &id]);
    assert_eq!((status.code, status.error_code()), (1, Some("not_found")), "{}", status.stdout);
    assert!(plugin.run(&["list"]).json["sandboxes"].as_array().unwrap().is_empty());
    state.lock().unwrap().sprites.get_mut(&id).unwrap()["status"] = json!("running");
    // A delete that lingers, even read as `running` (as Sprites' first
    // reads after the delete can be): destroy looks until the 404.
    for lingers_as in ["deleting", "running"] {
        let id = create(&plugin);
        {
            let mut s = state.lock().unwrap();
            s.delete_lingers = 3;
            s.delete_lingers_as = Some(lingers_as);
        }
        mock.forget();
        let out = plugin.run(&["destroy", "--", &id]);
        assert_eq!(out.json, json!({ "id": id, "state": "destroyed" }), "{lingers_as}: {}", out.stdout);
        let reads = mock.seen().iter().filter(|r| r.method == "GET" && r.path() == format!("/v1/sprites/{id}")).count();
        assert_eq!(reads, 4, "{lingers_as}: looked until it was gone");
        assert!(!state.lock().unwrap().sprites.contains_key(&id));
        let after = plugin.run(&["status", "--", &id]);
        assert_eq!(after.error_code(), Some("not_found"), "{lingers_as}");
    }
}

#[test]
fn a_delete_that_never_finishes_is_not_destroyed() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock).env("PILL_SANDBOX_SPRITES_DEADLINE_MS", "1500");
    let id = create(&plugin);
    {
        let mut s = state.lock().unwrap();
        s.delete_lingers = u32::MAX;
        s.delete_lingers_as = Some("running");
    }
    let out = plugin.run(&["destroy", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("timeout")), "{}", out.stdout);
    assert!(out.took < std::time::Duration::from_secs(5), "{:?}", out.took);
    // Still `deleting` when the time is up: destroyed (status says not_found).
    state.lock().unwrap().delete_lingers_as = Some("deleting");
    let id = create(&plugin);
    let out = plugin.run(&["destroy", "--", &id]);
    assert_eq!(out.json, json!({ "id": id, "state": "destroyed" }), "{}", out.stdout);
}

#[test]
fn a_create_whose_answer_never_comes_is_starting_never_an_orphan() {
    let (mock, _) = sprites();
    let plugin = plugin(&mock);
    mock.always(Reply::fault(Fault::Stall(std::time::Duration::from_secs(30))));
    let out = plugin.run_with(&["create", "--image", "default", "--thread", "thr_slow"], None, &[("PILL_SANDBOX_TIMEOUT_S", "5")]);
    mock.clear();
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("starting")), "{}", out.stdout);
    assert!(out.json["id"].as_str().unwrap().starts_with("pill-"), "{}", out.stdout);
    assert!(out.took <= conformance::answer_budget(5), "{:?}", out.took);
    // The same name was looked for after the create got no answer.
    let seen = mock.seen();
    let made = seen.iter().find(|r| r.method == "POST" && r.path() == "/v1/sprites").unwrap().body["name"].as_str().unwrap().to_owned();
    assert!(seen.iter().any(|r| r.method == "GET" && r.path() == format!("/v1/sprites/{made}")), "{seen:?}");
}

#[test]
fn sync_unpacks_the_work_folder() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().exec_lines = Some(vec![json!({ "type": "exec", "exit_status": 0, "stdout": packed_work(), "stderr": "" })]);
    let to = std::env::temp_dir().join(format!("pill-sprites-sync-{}", std::process::id()));
    let out = plugin.run(&["sync", "--to", to.to_str().unwrap(), "--", &id]);
    assert_eq!((out.code, out.json["files"].as_u64()), (0, Some(1)), "{}", out.stdout);
    assert_eq!(std::fs::read_to_string(to.join("note.txt")).unwrap(), "synced!");
    let _ = std::fs::remove_dir_all(&to);
    // Output cut at Sprites' limit is a failed sync, never a short tree.
    state.lock().unwrap().exec_lines = Some(vec![json!({ "type": "exec", "exit_status": 0, "stdout": "H4sI", "stderr": "", "truncated": true })]);
    assert_eq!(plugin.run(&["sync", "--to", "/tmp/pill-sprites-never", "--", &id]).error_code(), Some("sync_failed"));
}

#[test]
fn a_private_endpoint_carries_a_narrowed_token_in_its_headers() {
    let (mock, _) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json["url"], format!("https://p9487--{id}--default--acme.sprites.app/"));
    assert_eq!((out.json["port"].as_u64(), out.json["public"].as_bool()), (Some(9487), Some(false)));
    assert_eq!(out.json["headers"], json!({ "Authorization": format!("Bearer {NARROWED}") }));
    let seen = mock.seen();
    let service = seen.iter().find(|r| r.method == "PUT" && r.path().ends_with("/services/p9487")).unwrap();
    assert_eq!(service.body["endpoint"], json!({ "port": 9487, "protocol": "http" }));
    let settings = seen.iter().find(|r| r.method == "PUT" && r.path() == format!("/v1/sprites/{id}")).unwrap();
    assert_eq!(settings.body, json!({ "url_settings": { "services": { "p9487": { "auth": "sprite" } } } }), "url_settings in a request of its own");
    let narrowed = seen.iter().find(|r| r.path() == "/v1/tokens/attenuate").unwrap();
    assert_eq!(narrowed.body, json!({ "sprites": { id.as_str(): ["proxy"] }, "privileges": ["service.proxy"], "ttl": 2_592_000 }));
    // Options after the id too.
    assert_eq!(plugin.run(&["endpoint", "--", &id, "--port", "9487"]).code, 0);
}

#[test]
fn a_service_url_past_dns_s_63_character_label_is_refused_plainly() {
    // S3: `SERVICE--NAME--default--ORG` is one DNS label. An organization
    // of 27 characters fits; 28 cannot resolve and is said so, with no URL.
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().org = Some("o".repeat(27));
    let out = plugin.run(&["endpoint", "--port", "65535", "--", &id]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let host = out.json["url"].as_str().unwrap().trim_start_matches("https://").split('.').next().unwrap().to_owned();
    assert_eq!(host.len(), 63, "{host}");
    state.lock().unwrap().org = Some("o".repeat(28));
    let out = plugin.run(&["endpoint", "--port", "65535", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("bad_answer")), "{}", out.stdout);
    let said = out.json["error"]["message"].as_str().unwrap();
    assert!(said.contains("64 characters") && said.contains("63"), "{said}");
    assert!(!out.stdout.contains("https://"), "{}", out.stdout);
}

#[test]
fn list_and_count_keep_to_sprites_with_the_pill_label() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    // Named like pill's, without the `pill` label: never pill's.
    let stranger = sprite("pill-0123456789ab", "running", &json!({ "labels": ["someone-else"], "config": {} }));
    state.lock().unwrap().sprites.insert("pill-0123456789ab".into(), stranger);
    let listed = plugin.run(&["list"]);
    let ids: Vec<&str> = listed.json["sandboxes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec![id.as_str()]);
    assert_eq!(listed.json["sandboxes"][0]["thread"], "thr_01ABC");
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 1 }));
}

#[test]
fn a_token_sprites_cannot_narrow_fails_closed_and_is_never_a_header() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    // An opaque token (400), or an API without the call (404): never the
    // provider's own token in `headers`, which the runner would catch.
    for status in [400, 404] {
        state.lock().unwrap().attenuate_refused = Some(status);
        let out = plugin.run(&["endpoint", "--port", "3000", "--", &id]);
        assert_eq!((out.code, out.error_code()), (1, Some("not_private")), "{status}: {}", out.stdout);
        assert!(!out.stdout.contains("sprites.app"), "{}", out.stdout);
    }
    // `--public` needs no token, and still works.
    let out = plugin.run(&["endpoint", "--port", "5173", "--public", "--", &id]);
    assert_eq!((out.code, out.json["public"].as_bool()), (0, Some(true)), "{}", out.stdout);
    // Any other refusal is the API's error.
    state.lock().unwrap().attenuate_refused = Some(403);
    let out = plugin.run(&["endpoint", "--port", "3000", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("unauthorized")));
}

#[test]
fn a_narrowed_token_that_is_the_provider_s_own_is_refused() {
    let (mock, state) = sprites();
    state.lock().unwrap().attenuate_echoes = true;
    let plugin = plugin(&mock);
    let id = create(&plugin);
    let out = plugin.run(&["endpoint", "--port", "3000", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_private")), "{}", out.stdout);
}

/// A Fly.io macaroon with a discharge part: attenuation re-signs the
/// first (permission) part and keeps the discharge part as it is.
const FLY: &str = "FlyV1 fm2_permA_0001,fm2_dischB_0002";

fn fly_plugin(mock: &MockApi) -> Plugin {
    Plugin::new(BIN)
        .env("SPRITES_API_URL", &mock.url)
        .env("PILL_SANDBOX_SPRITES_POLL_MS", "10")
        .secret("SPRITES_TOKEN", FLY)
        .never_print("fm2_permA_0001")
        .never_print_on_failure("fm2_dischB_0002")
        .never_print_on_failure("fm2_permC_0003")
}

#[test]
fn a_narrowed_fly_macaroon_keeps_its_discharge_part_in_the_header() {
    let (mock, state) = sprites();
    let plugin = fly_plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().attenuate_token = Some("fm2_permC_0003,fm2_dischB_0002".into());
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    // Intact (no `[redacted]`), in the credential's own scheme; the
    // permission part of the credential never shown.
    assert_eq!(out.json["headers"], json!({ "Authorization": "FlyV1 fm2_permC_0003,fm2_dischB_0002" }));
    // Every other answer hides every part, the discharge one included.
    let failed = plugin.run(&["status", "--", "pill-none"]);
    assert_eq!(failed.code, 1);
}

#[test]
fn a_narrowed_fly_macaroon_that_keeps_the_permission_part_is_refused() {
    let (mock, state) = sprites();
    let plugin = fly_plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().attenuate_token = Some("fm2_permA_0001,fm2_dischB_0002".into());
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_private")), "{}", out.stdout);
    state.lock().unwrap().attenuate_token = Some("fm2_permA_0001,fm2_other".into());
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_private")), "{}", out.stdout);
}

#[test]
fn a_port_asked_private_that_is_not_gives_no_url() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().exposure = Some("public");
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_private")));
    assert!(!out.stdout.contains("sprites.app"), "{}", out.stdout);
    // `--public` asks for it, and says so.
    state.lock().unwrap().exposure = None;
    mock.forget();
    let out = plugin.run(&["endpoint", "--port", "5173", "--public", "--", &id]);
    assert_eq!((out.code, out.json["public"].as_bool()), (0, Some(true)), "{}", out.stdout);
    assert!(out.json.get("headers").is_none());
    assert!(!mock.seen().iter().any(|r| r.path() == "/v1/tokens/attenuate"), "a public port needs no token");
    // Asked public, still authenticated: `public` says what it is, with the token it needs.
    state.lock().unwrap().exposure = Some("authenticated");
    let out = plugin.run(&["endpoint", "--port", "5173", "--public", "--", &id]);
    assert_eq!((out.code, out.json["public"].as_bool()), (0, Some(false)), "{}", out.stdout);
    assert_eq!(out.json["headers"], json!({ "Authorization": format!("Bearer {NARROWED}") }));
}

#[test]
fn a_failure_after_the_token_was_made_never_shows_it() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    state.lock().unwrap().service_read_leaks = true;
    // The runner fails the test if the narrowed token is printed.
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!(out.code, 1);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("[redacted]"), "{}", out.stdout);
    // Where the SDK cuts an error at 500 characters: hidden before the cut,
    // so not even the token's first characters are left.
    state.lock().unwrap().service_read_pads = true;
    let out = plugin.run(&["endpoint", "--port", "9487", "--", &id]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(!out.stdout.contains(&NARROWED[..5]), "{}", out.stdout);
}

#[test]
fn a_full_plan_is_capacity_exhausted() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    for code in ["org_limit_exceeded", "concurrent_sprite_limit_exceeded"] {
        state.lock().unwrap().create_refused = Some((429, code));
        let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
        assert_eq!((out.code, out.error_code()), (1, Some("capacity_exhausted")), "{code}");
    }
    state.lock().unwrap().create_refused = Some((429, "rate_limited"));
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "t"]).error_code(), Some("rate_limited"));
    state.lock().unwrap().create_refused = Some((403, "sprite_spend_limit_reached"));
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "t"]).error_code(), Some("sprite_spend_limit_reached"));
}

#[test]
fn a_start_that_fails_is_resume_failed() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let id = create(&plugin);
    plugin.run(&["stop", "--", &id]);
    state.lock().unwrap().start_fails = true;
    let out = plugin.run(&["resume", "--", &id]);
    assert_eq!((out.code, out.error_code()), (1, Some("resume_failed")), "{}", out.stdout);
}

#[test]
fn what_sprites_has_not_and_a_missing_token_are_said_plainly() {
    let (mock, _) = sprites();
    let plugin = plugin(&mock);
    let warm = plugin.run(&["warm", "list"]);
    assert_eq!((warm.code, warm.error_code()), (3, Some("unsupported")));
    for bad in [vec!["create", "--image", "default", "--thread", "t", "--from", "base"], vec!["create", "--image", "default", "--thread", "t", "--size", "huge"]] {
        assert_eq!(plugin.run(&bad).code, 2, "{bad:?}");
    }
    let bare = Plugin::new(BIN).env("SPRITES_API_URL", &mock.url);
    assert_eq!(bare.run(&["status", "--", "pill-x"]).error_code(), Some("no_credential"));
    // describe needs neither the network nor a token.
    let d = Plugin::new(BIN).env("SPRITES_API_URL", "http://127.0.0.1:9").run(&["describe"]);
    assert_eq!((d.code, d.json["name"].as_str()), (0, Some("sprites.dev")));
    assert!(mock.seen().is_empty(), "{:?}", mock.seen());
}

#[test]
fn a_fly_macaroon_is_sent_as_flyv1_and_hidden_bare_too() {
    let (mock, _) = sprites();
    let plugin = Plugin::new(BIN).env("SPRITES_API_URL", &mock.url).secret("PILL_SANDBOX_CREDENTIAL", "FlyV1 fm2_macaroon_secret_part").never_print("fm2_macaroon_secret_part");
    plugin.run(&["status", "--", "pill-x"]);
    assert_eq!(mock.seen()[0].header("authorization"), Some("FlyV1 fm2_macaroon_secret_part"));
    conformance::no_secret_is_echoed(&plugin, &mock, &["status", "--", "pill-x"]);
}

#[test]
fn sprites_passes_the_sdk_conformance_checks() {
    let (mock, _) = sprites();
    let plugin = plugin(&mock);
    conformance::ids_are_checked_first(&plugin, &mock, &["status", "stop", "kill", "destroy", "resume", "exec", "sync", "endpoint"]);
    conformance::refusals_are_json(&plugin, &mock, &["status", "--", "pill-x"], true);
    conformance::refusals_are_json(&plugin, &mock, &["stop", "--", "pill-x"], true);
    conformance::broken_answers_are_json(&plugin, &mock, &["status", "--", "pill-x"]);
    conformance::broken_answers_are_json(&plugin, &mock, &["exec", "--", "pill-x", "true"]);
    for args in [vec!["status", "--", "pill-x"], vec!["create", "--image", "default", "--thread", "t"], vec!["exec", "--", "pill-x", "true"], vec!["endpoint", "--port", "9487", "--", "pill-x"], vec!["list"]] {
        conformance::no_secret_is_echoed(&plugin, &mock, &args);
    }
    conformance::answers_within_its_time(&plugin, &mock, &["resume", "--", "pill-x"], 5);
    conformance::answers_within_its_time(&plugin, &mock, &["create", "--image", "default", "--thread", "t"], 5);
}

#[test]
fn a_stalled_api_is_a_json_error_for_short_calls() {
    let (mock, _) = sprites();
    let plugin = plugin(&mock).env("PILL_SANDBOX_SPRITES_DEADLINE_MS", "1500");
    mock.always(Reply::fault(Fault::Stall(std::time::Duration::from_secs(10))));
    let out = plugin.run(&["destroy", "--", "pill-x"]);
    assert!(out.code != 0 && out.error_code().is_some() && out.took < std::time::Duration::from_secs(5), "{:?} {}", out.took, out.stdout);
    mock.clear();
}

#[test]
fn a_sprite_still_booting_is_starting_never_stopped() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock).env("PILL_SANDBOX_SPRITES_CREATE_WAIT_MS", "1500");
    // Sprites names no booting state: one not up yet reads `cold`.
    state.lock().unwrap().made_as = Some("cold");
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("starting")), "{}", out.stdout);
    let id = out.json["id"].as_str().unwrap().to_owned();
    assert_eq!(plugin.run(&["status", "--", &id]).json, json!({ "id": id, "state": "starting" }));
    assert_eq!(plugin.run(&["count"]).json["active"], 1);
    // Once it ran, `cold` is stopped.
    state.lock().unwrap().sprites.get_mut(&id).unwrap()["last_running_at"] = json!("2026-12-16T00:00:01Z");
    assert_eq!(plugin.run(&["status", "--", &id]).json["state"], "stopped");
    assert_eq!(plugin.run(&["count"]).json["active"], 0);
}

#[test]
fn a_stop_with_no_answer_is_never_stopped_for_a_sprite_still_booting() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock).env("PILL_SANDBOX_SPRITES_CREATE_WAIT_MS", "1500");
    {
        let mut s = state.lock().unwrap();
        (s.made_as, s.stop_unanswered) = (Some("cold"), true);
    }
    let id = plugin.run(&["create", "--image", "default", "--thread", "t"]).json["id"].as_str().unwrap().to_owned();
    for command in ["stop", "kill"] {
        let out = plugin.run(&[command, "--", &id]);
        assert_eq!((out.code, out.error_code()), (1, Some("network")), "{command}: {}", out.stdout);
    }
    // One that ran and reads `cold` did stop, whatever became of the answer.
    state.lock().unwrap().sprites.get_mut(&id).unwrap()["last_running_at"] = json!("2026-12-16T00:00:01Z");
    for command in ["stop", "kill"] {
        assert_eq!(plugin.run(&[command, "--", &id]).json, json!({ "id": id, "state": "stopped" }), "{command}");
    }
}

#[test]
fn a_failed_sprite_that_cannot_be_deleted_is_starting() {
    let (mock, state) = sprites();
    let plugin = plugin(&mock);
    let create = ["create", "--image", "default", "--thread", "t"];
    state.lock().unwrap().made_as = Some("error");
    let out = plugin.run(&create);
    assert_eq!((out.code, out.error_code()), (1, Some("create_failed")), "{}", out.stdout);
    assert!(state.lock().unwrap().sprites.is_empty(), "deleted");
    state.lock().unwrap().delete_refused = Some(503);
    let out = plugin.run(&create);
    let id = state.lock().unwrap().sprites.keys().next().unwrap().clone();
    assert_eq!((out.code, &out.json), (0, &json!({ "id": id, "state": "starting", "image": "default" })), "{}", out.stdout);
    assert!(out.stderr.contains("could not be deleted, and is said to be starting"), "{}", out.stderr);
    // One that cannot be looked at is deleted too, and kept when it cannot be.
    {
        let mut s = state.lock().unwrap();
        s.sprites.clear();
        (s.made_as, s.read_refused) = (Some("cold"), Some(403));
    }
    assert_eq!(plugin.run(&create).json["state"], "starting");
    {
        let mut s = state.lock().unwrap();
        s.sprites.clear();
        s.delete_refused = None;
    }
    let out = plugin.run(&create);
    assert_eq!((out.code, out.error_code()), (1, Some("unauthorized")), "{}", out.stdout);
    assert!(state.lock().unwrap().sprites.is_empty(), "never left behind");
}
