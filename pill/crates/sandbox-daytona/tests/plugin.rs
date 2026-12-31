//! `pill-sandbox-daytona` run as pill runs it, against a stand-in Daytona:
//! its Platform API, a toolbox proxy, preview URLs and faults on demand.

use base64::Engine;
use pill_sandbox_sdk::protocol::Describe;
use pill_sandbox_sdk::testing::{conformance, MockApi, Plugin, Reply, Seen};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const BIN: &str = env!("CARGO_BIN_EXE_pill-sandbox-daytona");
const KEY: &str = "dtn_test_0123456789abcdef";
const PREVIEW_TOKEN: &str = "dtnpv_preview_token_5678";

#[derive(Default)]
struct World {
    sandboxes: BTreeMap<String, Value>,
    n: u32,
    /// The stand-in's own address, for the toolbox proxy it names.
    url: String,
    /// The state a sandbox is made in, turning `started` when looked at.
    made_state: Option<String>,
    /// Make the first sandbox asked for, then answer 502 as if lost.
    lose_first_create: bool,
    preview_token: Option<String>,
    tgz: Vec<u8>,
    /// Files uploaded through the toolbox, by path, and the last stdin a
    /// command read.
    files: BTreeMap<String, Vec<u8>>,
    stdin_read: Vec<u8>,
    /// `exec`'s own folders (`/tmp/pill-exec-*`) still in the sandbox.
    dirs: std::collections::BTreeSet<String>,
    /// Deleted as Daytona deletes: `destroying` (and `desiredState:
    /// destroyed`) for a look, then gone.
    delete_later: bool,
    /// The first sandbox asked for is lost, never made; the first label
    /// look fails; the label filter is ignored; making the work folder fails.
    drop_first_create: bool,
    fail_first_lookup: bool,
    ignore_labels: bool,
    mkdir_fails: bool,
    /// A sandbox's look refused with this status, this many times (`u32::MAX`: always).
    get_refused: Option<(u16, u32)>,
    /// Deletes are refused with this status.
    delete_refused: Option<u16>,
}

type Shared = Arc<Mutex<World>>;

fn sandbox(id: &str, state: &str, labels: Value) -> Value {
    json!({ "id": id, "name": id, "state": state, "public": false, "createdAt": "2026-12-16T10:00:00Z", "cpu": 2, "memory": 4, "labels": labels })
}

fn decode(raw: &str) -> String {
    let b = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            out.push(u8::from_str_radix(&raw[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn query_value<'a>(req: &'a Seen, name: &str) -> Option<&'a str> {
    req.query().split('&').find_map(|kv| kv.strip_prefix(name).and_then(|v| v.strip_prefix('=')))
}

/// `sh -c '<script>'` back to its script.
fn script_of(command: &str) -> String {
    let quoted = command.strip_prefix("sh -c '").and_then(|c| c.strip_suffix('\'')).unwrap_or_else(|| panic!("not one sh -c line: {command}"));
    quoted.replace(r"'\''", "'")
}

fn handle(world: &Shared, req: &Seen) -> Reply {
    let mut w = world.lock().unwrap();
    let path = req.path().to_owned();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (req.method.as_str(), parts.as_slice()) {
        ("POST", ["sandbox"]) => {
            if std::mem::take(&mut w.drop_first_create) {
                return Reply::raw(502, "bad gateway");
            }
            w.n += 1;
            let id = format!("sb-{}", w.n);
            let state = w.made_state.clone().unwrap_or_else(|| "creating".into());
            let made = sandbox(&id, &state, req.body["labels"].clone());
            w.sandboxes.insert(id, made.clone());
            if std::mem::take(&mut w.lose_first_create) {
                return Reply::raw(502, "bad gateway");
            }
            Reply::json(200, made)
        }
        ("GET", ["sandbox"]) => {
            let wanted: Value = serde_json::from_str(&decode(query_value(req, "labels").unwrap_or("%7B%7D"))).unwrap();
            if wanted.get("pill_create").is_some() && std::mem::take(&mut w.fail_first_lookup) {
                return Reply::json(500, json!({ "statusCode": 500, "message": "list failed", "error": "Internal Server Error" }));
            }
            let ignore = w.ignore_labels;
            let all: Vec<Value> = w.sandboxes.values().filter(|s| ignore || wanted.as_object().unwrap().iter().all(|(k, v)| s["labels"][k] == *v)).cloned().collect();
            match query_value(req, "cursor") {
                Some("p2") => Reply::json(200, json!({ "items": all[all.len() / 2..], "nextCursor": null })),
                _ if all.len() > 1 => Reply::json(200, json!({ "items": all[..all.len() / 2], "nextCursor": "p2" })),
                _ => Reply::json(200, json!({ "items": all, "nextCursor": null })),
            }
        }
        ("GET", ["sandbox", id]) if w.get_refused.is_some_and(|(_, left)| left > 0) => {
            let (status, left) = w.get_refused.as_mut().unwrap();
            let status = *status;
            *left = left.saturating_sub(if *left == u32::MAX { 0 } else { 1 });
            let _ = id;
            Reply::json(status, json!({ "statusCode": status, "message": "refused", "error": "Refused" }))
        }
        ("GET", ["sandbox", id]) => match w.sandboxes.get_mut(*id) {
            Some(s) => {
                let shown = s.clone();
                if matches!(s["state"].as_str(), Some("creating" | "starting" | "pending_build" | "building_snapshot")) {
                    s["state"] = json!("started");
                }
                if s["desiredState"] == "destroyed" {
                    w.sandboxes.remove(*id);
                }
                Reply::json(200, shown)
            }
            None => Reply::json(404, json!({ "statusCode": 404, "message": "Sandbox not found", "error": "Not Found" })),
        },
        ("DELETE", ["sandbox", _]) if w.delete_refused.is_some() => Reply::json(w.delete_refused.unwrap(), json!({ "statusCode": 500, "message": "not now", "error": "Refused" })),
        ("DELETE", ["sandbox", id]) if w.delete_later && w.sandboxes.contains_key(*id) => {
            let s = w.sandboxes.get_mut(*id).unwrap();
            s["state"] = json!("destroying");
            s["desiredState"] = json!("destroyed");
            Reply::json(200, s.clone())
        }
        ("DELETE", ["sandbox", id]) => match w.sandboxes.remove(*id) {
            Some(s) => Reply::json(200, s),
            None => Reply::json(404, json!({ "statusCode": 404, "message": "Sandbox not found", "error": "Not Found" })),
        },
        ("POST", ["sandbox", id, verb @ ("start" | "stop")]) => {
            let Some(s) = w.sandboxes.get_mut(*id) else { return Reply::json(404, json!({ "statusCode": 404, "message": "Sandbox not found", "error": "Not Found" })) };
            let next = match (*verb, s["state"].as_str().unwrap_or("")) {
                ("stop", "stopped") => return Reply::json(400, json!({ "statusCode": 400, "message": "Sandbox is already stopped", "error": "Bad Request" })),
                ("stop", _) => "stopped",
                ("start", "stopped" | "paused" | "archived") => "starting",
                _ => return Reply::json(409, json!({ "statusCode": 409, "message": "State change in progress", "error": "Conflict" })),
            };
            s["state"] = json!(next);
            Reply::json(200, s.clone())
        }
        ("POST", ["sandbox", id, "last-activity"]) if w.sandboxes.contains_key(*id) => Reply::raw(201, ""),
        ("GET", ["sandbox", id, "toolbox-proxy-url"]) => {
            if !w.sandboxes.contains_key(*id) {
                return Reply::json(404, json!({ "statusCode": 404, "message": "Sandbox not found", "error": "Not Found" }));
            }
            Reply::json(200, json!({ "url": format!("{}/toolbox", w.url) }))
        }
        ("GET", ["sandbox", id, "ports", port, "preview-url"]) => {
            if !w.sandboxes.contains_key(*id) {
                return Reply::json(404, json!({ "statusCode": 404, "message": "Sandbox not found", "error": "Not Found" }));
            }
            let token = w.preview_token.clone().unwrap_or_else(|| PREVIEW_TOKEN.into());
            Reply::json(200, json!({ "sandboxId": id, "url": format!("https://{port}-{id}.proxy.daytona.work"), "token": token }))
        }
        ("POST", ["toolbox", id, "process", "execute"]) => {
            if !w.sandboxes.contains_key(*id) {
                return Reply::json(404, json!({ "statusCode": 404, "message": "Sandbox not found", "error": "Not Found" }));
            }
            let script = script_of(req.body["command"].as_str().unwrap_or(""));
            execute(&mut w, &script)
        }
        ("POST", ["toolbox", id, "files", "upload"]) => {
            if !w.sandboxes.contains_key(*id) {
                return Reply::json(404, json!({ "statusCode": 404, "message": "Sandbox not found", "error": "Not Found" }));
            }
            let path = decode(query_value(req, "path").unwrap());
            let boundary = req.header("content-type").unwrap().strip_prefix("multipart/form-data; boundary=").unwrap().to_owned();
            let raw = &req.raw_body;
            let start = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            let end = raw.len() - format!("\r\n--{boundary}--\r\n").len();
            w.files.insert(path, raw[start..end].to_vec());
            Reply::raw(200, "")
        }
        _ => Reply::json(404, json!({ "statusCode": 404, "message": "Cannot route", "error": "Not Found" })),
    }
}

/// A framed command's output as the plugin's wrapper prints it in a real
/// shell: stdout and stderr in base64 (GNU's lines of 76) after the
/// marker's lines.
fn frame(marker: &str, stdout: &[u8], stderr: &[u8]) -> String {
    let b64 = |t: &[u8]| {
        let all = base64::engine::general_purpose::STANDARD.encode(t);
        all.as_bytes().chunks(76).map(|c| format!("{}\n", std::str::from_utf8(c).unwrap())).collect::<String>()
    };
    format!("\n{marker}-o\n{}{marker}-e\n{}{marker}-z\n", b64(stdout), b64(stderr))
}

/// `d=<dir>; ` and the rest of a framed script.
fn framed_dir(script: &str) -> Option<(String, &str)> {
    let rest = script.strip_prefix("d=/tmp/pill-exec-")?;
    let (tag, rest) = rest.split_once("; ")?;
    Some((format!("/tmp/pill-exec-{tag}"), rest))
}

fn execute(w: &mut World, script: &str) -> Reply {
    let b64 = base64::engine::general_purpose::STANDARD;
    let ok = |result: String| Reply::json(200, json!({ "exitCode": 0, "result": result }));
    if let Some((dir, rest)) = framed_dir(script) {
        // What a command stopped by its timeout left behind, read back.
        if let Some(print) = rest.strip_prefix(r#"[ -d "$d" ] || exit 0; printf '\n%s\n' "#) {
            let marker = print.split_once("-o;").unwrap().0;
            return ok(if w.dirs.remove(&dir) { frame(marker, b"partial", b"") } else { String::new() });
        }
        // A member's command, stdout and stderr written to files in `dir`
        // (made here, or by the plugin first with stdin in it).
        let rest = match rest.strip_prefix(r#"mkdir -m 700 "$d" || exit 125; "#) {
            Some(rest) => {
                assert!(w.dirs.insert(dir.clone()), "{dir} made twice");
                rest
            }
            None => {
                assert!(w.dirs.contains(&dir), "{dir} used before it was made");
                rest
            }
        };
        let rest = rest.strip_prefix("( ").expect("the framed command");
        let (inner, tail) = rest.split_once(r#" ) >"$d/o" 2>"$d/e"; c=$?; printf '\n%s\n' "#).expect("the frame wrapper");
        let marker = tail.split_once("-o;").unwrap().0;
        assert!(tail.ends_with(r#"-z; rm -rf "$d"; exit $c"#), "{tail}");
        if inner.contains("sleep 999") {
            // Daytona kills it and answers no output: its files stay.
            return Reply::json(408, json!({ "statusCode": 408, "message": "command execution timeout", "code": "PROCESS_EXECUTION_TIMEOUT" }));
        }
        if inner.contains("pill-e2e-unframed") {
            // An answer that lost its frame, its files gone: nothing to read back.
            w.dirs.remove(&dir);
            return ok("pill-out-garbled-o\nAAAA".into());
        }
        let (stdout, stderr, code) = member(w, &dir, inner);
        w.dirs.remove(&dir);
        return Reply::json(200, json!({ "exitCode": code, "result": frame(marker, &stdout, &stderr) }));
    }
    if script == r#"mkdir -p "${HOME:-/tmp}/work""# {
        if w.mkdir_fails {
            return Reply::json(200, json!({ "exitCode": 1, "result": "mkdir: read-only file system" }));
        }
        return ok(String::new());
    }
    if let Some(dir) = script.strip_prefix("mkdir -m 700 ") {
        assert!(dir.starts_with("/tmp/pill-exec-") && w.dirs.insert(dir.to_owned()), "{script}");
        return ok(String::new());
    }
    if let Some(dir) = script.strip_prefix("rm -rf ") {
        w.dirs.remove(dir);
        return ok(String::new());
    }
    if script.starts_with("rm -f /tmp/pill-") {
        return ok(String::new());
    }
    if script.contains("tar -C \"$d\" -czf") {
        assert!(script.contains("umask 077"), "{script}");
        return ok(if w.tgz.is_empty() { "none\n".into() } else { format!("  {}\n", w.tgz.len()) });
    }
    if let Some(rest) = script.strip_prefix("tail -c +") {
        let from: usize = rest.split(' ').next().unwrap().parse().unwrap();
        let piece = &w.tgz[(from - 1).min(w.tgz.len())..(from - 1 + 512 * 1024).min(w.tgz.len())];
        return ok(b64.encode(piece));
    }
    panic!("a script the stand-in does not know: {script}")
}

/// Every byte value, as a command printing binary prints them.
fn every_byte() -> Vec<u8> {
    (0..=255u8).cycle().take(3 * 256 + 7).collect()
}

/// A member's command as the stand-in runs it: stdout, stderr, exit code.
fn member(w: &mut World, dir: &str, inner: &str) -> (Vec<u8>, Vec<u8>, i64) {
    let mut line = inner;
    if let Some(rest) = inner.strip_prefix("exec < ") {
        let (file, after) = rest.split_once(" && rm -f ").unwrap();
        assert_eq!(file, format!("{dir}/in"), "stdin is in the command's own folder");
        w.stdin_read = w.files.remove(file).expect("stdin uploaded before it is read");
        line = after.split_once(" && ").unwrap().1;
    }
    if line.ends_with(r#"sh -c 'echo out; echo err >&2; exit 7'"#) {
        return (b"out\n".to_vec(), b"err\n".to_vec(), 7);
    }
    if line.ends_with("&& binary") {
        return (every_byte(), b"\xff\xfe err \x80\n".to_vec(), 3);
    }
    if line.ends_with("&& cat") {
        return (w.stdin_read.clone(), Vec::new(), 0);
    }
    (format!("ran: {line}").into_bytes(), Vec::new(), if line.contains("exit 7") { 7 } else { 0 })
}

fn daytona() -> (MockApi, Plugin, Shared) {
    let world: Shared = Arc::default();
    let shared = world.clone();
    let mock = MockApi::start(move |req| handle(&shared, req));
    world.lock().unwrap().url = mock.url.clone();
    let plugin = Plugin::new(BIN).env("DAYTONA_API_URL", &mock.url).env("PILL_SANDBOX_DAYTONA_POLL_MS", "10").secret("DAYTONA_API_KEY", KEY).never_print_on_failure(PREVIEW_TOKEN);
    (mock, plugin, world)
}

fn with_sandbox(world: &Shared, id: &str, state: &str) {
    world.lock().unwrap().sandboxes.insert(id.into(), sandbox(id, state, json!({ "pill": "1", "pill_thread": "thr_1", "pill_project": "prj_1" })));
}

fn seen(mock: &MockApi, method: &str, path_end: &str) -> Vec<Seen> {
    mock.seen().into_iter().filter(|r| r.method == method && r.path().ends_with(path_end)).collect()
}

fn entry(out: &mut Vec<u8>, name: &str, kind: u8, data: &[u8]) {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..107].copy_from_slice(b"0000644");
    h[108..115].copy_from_slice(b"0000000");
    h[116..123].copy_from_slice(b"0000000");
    h[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
    h[136..147].copy_from_slice(b"00000000000");
    h[156] = kind;
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    out.extend_from_slice(&h);
    out.extend_from_slice(data);
    out.resize(out.len() + (512 - data.len() % 512) % 512, 0);
}

fn packed(entries: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut tar = Vec::new();
    entries(&mut tar);
    tar.resize(tar.len() + 1024, 0);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    gz.finish().unwrap()
}

fn noise(len: usize) -> Vec<u8> {
    let mut x: u64 = 0x2545_F491_4F6C_DD1D;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn scratch(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("pill-sandbox-daytona-{name}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn describe_answers_v1_2_without_a_key_or_the_network() {
    let out = Plugin::new(BIN).run(&["describe"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let d: Describe = serde_json::from_value(out.json.clone()).unwrap();
    assert_eq!((d.api, d.name.as_str(), d.secrets.clone()), (1, "daytona.io", vec!["DAYTONA_API_KEY".to_owned()]));
    assert_eq!(d.create, ["project", "ttl", "isolated", "os", "size", "vcpu", "ram_gb"]);
    // v1.3: Macs (on v2 keys), a day's lease at least, Xcode and the iOS Simulator, no fixed size.
    assert_eq!(out.json["resources"]["macos"], json!({ "min_lease_hours": 24, "xcode_preinstalled": true }));
    let r = d.resources.unwrap();
    let sizes: Vec<(&str, u32, u32)> = r.sizes.iter().map(|s| (s.name.as_str(), s.vcpu, s.ram_gb.whole_gib().unwrap())).collect();
    assert_eq!(sizes, [("small", 1, 2), ("default", 2, 4), ("large", 4, 8), ("xlarge", 8, 16)]);
    // An unsized create gets Daytona's default snapshot: 1 vCPU / 1 GiB, live.
    assert_eq!((r.default_vcpu, r.default_ram_gb, r.max_vcpu, r.max_ram_gb), (Some(1), Some(pill_sandbox_sdk::RamGb::gib(1)), Some(8), Some(16)));
    assert!(out.json["resources"].get("gpus").is_none(), "CPU-only");
    let fields: Vec<&String> = out.json["fields"].as_object().unwrap().keys().collect();
    assert_eq!(fields, ["active_count", "age", "image", "live_sandboxes", "owning_thread", "resources", "stop_action", "warm_bases"]);
    assert_eq!(out.json["capabilities"], json!({ "endpoint": true, "resume": true, "renew": true }));
}

#[test]
fn a_full_lifecycle_through_the_toolbox() {
    let (mock, plugin, world) = daytona();
    let out = plugin.run(&["create", "--image", "pill-rust", "--thread", "thr_1", "--project", "prj_1", "--size", "large", "--ttl", "3600", "--isolated"]);
    assert_eq!((out.code, out.json["state"].as_str(), out.json["image"].as_str()), (0, Some("running"), Some("large")), "{}", out.stdout);
    let id = out.json["id"].as_str().unwrap().to_owned();
    let create = &seen(&mock, "POST", "/sandbox")[0];
    assert_eq!(create.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    let labels = &create.body["labels"];
    assert_eq!((labels["pill"].as_str(), labels["pill_thread"].as_str(), labels["pill_project"].as_str()), (Some("1"), Some("thr_1"), Some("prj_1")));
    assert!(labels["pill_create"].as_str().is_some_and(|t| t.len() >= 16));
    assert_eq!((create.body["public"].clone(), create.body["cpu"].clone(), create.body["memory"].clone(), create.body["autoStopInterval"].clone()), (json!(false), json!(4), json!(8), json!(60)));
    // Sized: built from Daytona's base image, never beside a snapshot (which refuses a size).
    assert_eq!((create.body["disk"].clone(), create.body["buildInfo"].clone()), (json!(10), json!({ "dockerfileContent": "FROM daytonaio/sandbox:0.11.0\n" })));
    assert!(create.body.get("snapshot").is_none() && create.body.get("env").is_none() && create.body.get("secrets").is_none());
    let mkdir = seen(&mock, "POST", "/process/execute").pop().unwrap();
    assert_eq!(mkdir.path(), format!("/toolbox/{id}/process/execute"));
    assert_eq!(mkdir.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    assert_eq!(mkdir.body["command"], r#"sh -c 'mkdir -p "${HOME:-/tmp}/work"'"#);

    assert_eq!(plugin.run(&["status", "--", &id]).json, json!({ "id": id, "state": "running" }));

    let ran = plugin.run(&["exec", "--", &id, "sh", "-c", "echo 'hi there'; exit 7"]);
    assert_eq!(ran.code, 7);
    assert!(ran.stdout.contains(r#"cd "${HOME:-/tmp}/work" && sh -c 'echo '\''hi there'\''; exit 7'"#), "{}", ran.stdout);
    // stdout and stderr apart, as the hub's checks want them.
    let split = plugin.run(&["exec", "--", &id, "sh", "-c", "echo out; echo err >&2; exit 7"]);
    assert_eq!((split.stdout.as_str(), split.stderr.as_str(), split.code), ("out\n", "err\n", 7));
    // stdin goes up through the Files API, never in a command line.
    let secret = b"PILL_LINK_SECRET=s3cr3t-link-value\n";
    let fed = plugin.run_with(&["exec", "--", &id, "cat"], Some(secret), &[]);
    assert_eq!((fed.code, fed.raw_stdout.as_slice()), (0, &secret[..]), "{}", fed.stderr);
    assert_eq!(world.lock().unwrap().stdin_read, secret);
    // 256 KiB of noise through `cat` comes back byte for byte.
    let big = noise(256 * 1024);
    let staged = plugin.run_with(&["exec", "--", &id, "cat"], Some(&big), &[]);
    assert_eq!(staged.code, 0, "{}", staged.stderr);
    assert!(staged.raw_stdout == big, "cat's {} bytes came back as {} other bytes", big.len(), staged.raw_stdout.len());
    assert_eq!(world.lock().unwrap().stdin_read, big);
    let uploads = seen(&mock, "POST", "/files/upload");
    assert_eq!(uploads.len(), 2);
    assert!(uploads.iter().all(|u| u.header("authorization") == Some(format!("Bearer {KEY}").as_str()) && decode(query_value(u, "path").unwrap()).starts_with("/tmp/pill-exec-")));
    let b64 = base64::engine::general_purpose::STANDARD;
    for r in seen(&mock, "POST", "/process/execute") {
        let command = r.body["command"].as_str().unwrap();
        assert!(!command.contains("s3cr3t-link-value") && !command.contains(&b64.encode(secret)), "stdin in a command line: {command}");
    }
    assert!(world.lock().unwrap().files.is_empty(), "stdin left behind");
    // Daytona's own timeout (408, no output): exit 124, with what it had
    // written read back from its files.
    let slow = plugin.run(&["exec", "--", &id, "sleep", "999"]);
    assert_eq!((slow.code, slow.stdout.as_str()), (124, "partial"));
    assert!(slow.stderr.contains("ran past"), "{}", slow.stderr);
    assert!(world.lock().unwrap().dirs.is_empty(), "exec's folders left behind: {:?}", world.lock().unwrap().dirs);

    let to = scratch("sync");
    assert_eq!(plugin.run(&["sync", "--to", to.to_str().unwrap(), "--", &id]).json, json!({ "bytes": 0, "files": 0, "skipped": 0 }));
    let data = noise(700_000);
    world.lock().unwrap().tgz = packed(|t| {
        entry(t, "./src/main.rs", b'0', b"fn main() {}\n");
        entry(t, "./blob.bin", b'0', &data);
    });
    let synced = plugin.run(&["sync", "--to", to.to_str().unwrap(), "--", &id]);
    assert_eq!((synced.code, synced.json["files"].as_u64()), (0, Some(2)), "{}", synced.stdout);
    assert_eq!(std::fs::read(to.join("blob.bin")).unwrap(), data);
    let last = seen(&mock, "POST", "/process/execute").pop().unwrap();
    assert!(script_of(last.body["command"].as_str().unwrap()).starts_with("rm -f /tmp/pill-sync-"), "the packed file is removed");

    assert_eq!(plugin.run(&["stop", "--", &id]).json, json!({ "id": id, "state": "stopped" }));
    assert_eq!(plugin.run(&["stop", "--", &id]).json["state"], "stopped", "already stopped is stopped");
    assert_eq!(plugin.run(&["status", "--", &id]).json["state"], "stopped");
    assert_eq!(plugin.run(&["resume", "--", &id]).json, json!({ "id": id, "state": "running" }));
    assert_eq!(seen(&mock, "POST", "/start").len(), 1);
    let again = plugin.run(&["resume", "--", &id]);
    assert_eq!((again.json["state"].as_str(), again.stderr.as_str()), (Some("running"), ""));
    assert_eq!(seen(&mock, "POST", "/start").len(), 1, "running is running");
    assert_eq!(seen(&mock, "POST", &format!("/sandbox/{id}/last-activity")).len(), 1, "its idle timer started again, once found running and not once woken");
    assert_eq!(plugin.run(&["kill", "--", &id]).json["state"], "stopped");
    assert_eq!(seen(&mock, "POST", "/stop").last().unwrap().query(), "force=true");
    assert_eq!(plugin.run(&["destroy", "--", &id]).json, json!({ "id": id, "state": "destroyed" }));
    assert_eq!(plugin.run(&["destroy", "--", &id]).json["state"], "destroyed");
    assert_eq!(plugin.run(&["kill", "--", &id]).json["state"], "stopped");
    assert_eq!(plugin.run(&["stop", "--", &id]).error_code(), Some("not_found"));
}

#[test]
fn a_json_credential_names_the_api_region_and_snapshot() {
    let (mock, _plugin, _world) = daytona();
    let cred = json!({ "api_key": KEY, "url": mock.url, "target": "eu", "snapshot": "pill-base" }).to_string();
    let plugin = Plugin::new(BIN).env("PILL_SANDBOX_DAYTONA_POLL_MS", "10").secret("PILL_SANDBOX_CREDENTIAL", &cred).never_print(KEY);
    let out = plugin.run(&["create", "--image", "default", "--thread", "t", "--size", "xlarge"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert!(out.json.get("image").is_none(), "started from the snapshot: {}", out.json);
    let body = seen(&mock, "POST", "/sandbox").pop().unwrap().body;
    assert_eq!((body["snapshot"].clone(), body["target"].clone()), (json!("pill-base"), json!("eu")));
    for key in ["cpu", "memory", "disk"] {
        assert!(body.get(key).is_none(), "{key} beside a snapshot: {body}");
    }
    let broken = Plugin::new(BIN).secret("DAYTONA_API_KEY", r#"{"url": "https://daytona.example", "secretish": "abcdefgh"}"#).run(&["status", "--", "sb-1"]);
    assert_eq!((broken.code, broken.error_code()), (1, Some("no_credential")));
}

#[test]
fn a_lost_create_answer_is_found_by_its_label_not_made_twice() {
    let (mock, plugin, world) = daytona();
    world.lock().unwrap().lose_first_create = true;
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.json["id"].as_str()), (0, Some("sb-1")), "{}", out.stdout);
    assert_eq!(seen(&mock, "POST", "/sandbox").len(), 1);
    assert_eq!(world.lock().unwrap().sandboxes.len(), 1);
    let lookup = seen(&mock, "GET", "/sandbox").pop().unwrap();
    assert!(decode(query_value(&lookup, "labels").unwrap()).contains("pill_create"), "{}", lookup.target);
}

#[test]
fn a_look_that_fails_never_makes_a_second_sandbox() {
    let (mock, plugin, world) = daytona();
    // The answer is lost and the first look fails: looked for again, found.
    world.lock().unwrap().lose_first_create = true;
    world.lock().unwrap().fail_first_lookup = true;
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.json["id"].as_str()), (0, Some("sb-1")), "{}", out.stdout);
    assert_eq!(seen(&mock, "POST", "/sandbox").len(), 1);
    assert_eq!(world.lock().unwrap().sandboxes.len(), 1);
    // Never made: asked again only after two looks that found none.
    mock.forget();
    world.lock().unwrap().sandboxes.clear();
    world.lock().unwrap().drop_first_create = true;
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(seen(&mock, "POST", "/sandbox").len(), 2);
    assert_eq!(seen(&mock, "GET", "/sandbox").len(), 2);
    assert_eq!(world.lock().unwrap().sandboxes.len(), 1);
}

#[test]
fn a_refused_look_at_a_new_sandbox_never_leaves_it_behind() {
    let (mock, plugin, world) = daytona();
    world.lock().unwrap().get_refused = Some((429, 2));
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert!(seen(&mock, "DELETE", "").is_empty());
    world.lock().unwrap().get_refused = Some((429, u32::MAX));
    let out = plugin.clone().env("PILL_SANDBOX_DAYTONA_CREATE_WAIT_MS", "2000").run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("starting")), "{}", out.stdout);
    let id = out.json["id"].as_str().unwrap().to_owned();
    assert!(world.lock().unwrap().sandboxes.contains_key(&id));
    world.lock().unwrap().get_refused = Some((403, u32::MAX));
    mock.forget();
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.error_code()), (1, Some("unauthorized")), "{}", out.stdout);
    assert_eq!((seen(&mock, "POST", "/sandbox").len(), seen(&mock, "DELETE", "").len()), (1, 1), "{:?}", mock.seen());
}

#[test]
fn a_create_that_fails_late_still_deletes_its_sandbox() {
    let (mock, plugin, world) = daytona();
    world.lock().unwrap().mkdir_fails = true;
    let late = plugin.clone().env("PILL_SANDBOX_DAYTONA_DEADLINE_MS", "1");
    let out = late.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("create_failed"), "{}", out.stdout);
    assert_eq!(seen(&mock, "DELETE", "/sandbox/sb-1").len(), 1, "{:?}", mock.seen());
    assert!(world.lock().unwrap().sandboxes.is_empty(), "the sandbox was left running");
    world.lock().unwrap().mkdir_fails = false;
    mock.forget();
    let short = plugin.clone().env("PILL_SANDBOX_DAYTONA_CREATE_WAIT_MS", "3000");
    let out = short.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    assert!(seen(&mock, "POST", "/process/execute").is_empty(), "{:?}", mock.seen());
}

#[test]
fn a_create_that_fails_is_told_and_cleaned_up() {
    let (mock, plugin, world) = daytona();
    world.lock().unwrap().made_state = Some("build_failed".into());
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("create_failed"), "{}", out.stdout);
    assert!(world.lock().unwrap().sandboxes.is_empty(), "the failed sandbox was left behind");
    mock.forget();
    for (args, code) in [(vec!["--size", "huge"], "invalid_input"), (vec!["--vcpu", "9"], "invalid_input"), (vec!["--size", "small", "--ram-gb", "2"], "invalid_input"), (vec!["--gpu", "h100"], "bad_args"), (vec!["--from", "x"], "bad_args")] {
        let mut all = vec!["create", "--image", "default", "--thread", "t"];
        all.extend_from_slice(&args);
        let out = plugin.run(&all);
        assert_eq!((out.code, out.error_code()), (2, Some(code)), "{args:?}: {}", out.stdout);
    }
    assert!(mock.seen().is_empty(), "{:?}", mock.seen());
}

#[test]
fn endpoint_answers_its_preview_token_as_headers() {
    let (mock, plugin, world) = daytona();
    with_sandbox(&world, "sb-9", "started");
    let out = plugin.run(&["endpoint", "--port", "9487", "--", "sb-9"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(
        out.json,
        json!({ "url": "https://9487-sb-9.proxy.daytona.work", "port": 9487, "public": false, "headers": { "X-Daytona-Preview-Token": PREVIEW_TOKEN, "X-Daytona-Skip-Preview-Warning": "true" } })
    );
    mock.forget();
    for port in ["2280", "22222", "33333"] {
        let out = plugin.run(&["endpoint", "--port", port, "--", "sb-9"]);
        assert_eq!((out.code, out.error_code()), (2, Some("invalid_input")), "{port}");
    }
    let public = plugin.run(&["endpoint", "--port", "3000", "--public", "--", "sb-9"]);
    assert_eq!((public.code, public.error_code()), (3, Some("unsupported")));
    assert!(mock.seen().is_empty(), "{:?}", mock.seen());
    // A public sandbox: its preview has a token all the same, and its URL
    // is never handed on as private.
    world.lock().unwrap().sandboxes.get_mut("sb-9").unwrap()["public"] = json!(true);
    let open = plugin.run(&["endpoint", "--port", "9487", "--", "sb-9"]);
    assert_eq!(open.error_code(), Some("not_private"));
    assert!(!open.stdout.contains("https://9487"), "{}", open.stdout);
    assert!(seen(&mock, "GET", "/preview-url").is_empty(), "{:?}", mock.seen());
    // No token: not private either.
    world.lock().unwrap().sandboxes.get_mut("sb-9").unwrap()["public"] = json!(false);
    world.lock().unwrap().preview_token = Some(String::new());
    assert_eq!(plugin.run(&["endpoint", "--port", "9487", "--", "sb-9"]).error_code(), Some("not_private"));
}

#[test]
fn a_preview_token_is_never_on_a_failure() {
    let world: Shared = Arc::default();
    with_sandbox(&world, "sb-1", "started");
    let shared = world.clone();
    let mock = MockApi::start(move |req| match req.path() {
        "/sandbox/sb-1/ports/9487/preview-url" => Reply::json(200, json!({ "url": format!("javascript:{PREVIEW_TOKEN}"), "token": PREVIEW_TOKEN })),
        "/sandbox/sb-1/ports/9488/preview-url" => Reply::json(500, json!({ "statusCode": 500, "message": format!("failed at https://x/?_token={PREVIEW_TOKEN}"), "error": "Internal Server Error" })),
        _ => handle(&shared, req),
    });
    let plugin = Plugin::new(BIN).env("DAYTONA_API_URL", &mock.url).secret("DAYTONA_API_KEY", KEY).never_print_on_failure(PREVIEW_TOKEN);
    assert_eq!(plugin.run(&["endpoint", "--port", "9487", "--", "sb-1"]).error_code(), Some("bad_answer"));
    let out = plugin.run(&["endpoint", "--port", "9488", "--", "sb-1"]);
    assert_eq!((out.code, out.error_code()), (1, Some("http_500")), "{}", out.stdout);
}

#[test]
fn resume_fails_cleanly() {
    let (mock, plugin, world) = daytona();
    assert_eq!(plugin.run(&["resume", "--", "sb-gone"]).error_code(), Some("not_found"));
    with_sandbox(&world, "sb-d", "destroyed");
    assert_eq!(plugin.run(&["resume", "--", "sb-d"]).error_code(), Some("not_found"));
    with_sandbox(&world, "sb-e", "error");
    assert_eq!(plugin.run(&["resume", "--", "sb-e"]).error_code(), Some("resume_failed"));
    with_sandbox(&world, "sb-w", "restoring");
    let out = plugin.run_with(&["resume", "--", "sb-w"], None, &[("PILL_SANDBOX_TIMEOUT_S", "5")]);
    assert_eq!(out.json, json!({ "id": "sb-w", "state": "starting" }));
    assert!(seen(&mock, "POST", "/start").is_empty());
}

#[test]
fn list_and_count_are_pill_s_active_sandboxes_page_by_page() {
    let (mock, plugin, world) = daytona();
    for (id, state) in [("sb-a", "started"), ("sb-b", "stopped"), ("sb-c", "creating"), ("sb-d", "archived")] {
        with_sandbox(&world, id, state);
    }
    world.lock().unwrap().sandboxes.insert("other".into(), sandbox("other", "started", json!({ "team": "x" })));
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 2 }));
    // A server that ignored the label filter still never shows another's.
    world.lock().unwrap().ignore_labels = true;
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 2 }));
    world.lock().unwrap().ignore_labels = false;
    let first = plugin.run(&["list"]);
    assert_eq!(first.json["next"], "p2");
    assert_eq!(first.json["sandboxes"], json!([{ "id": "sb-a", "thread": "thr_1", "project": "prj_1", "up_s": first.json["sandboxes"][0]["up_s"], "vcpu": 2, "mem_gb": 4 }]));
    let second = plugin.run(&["list", "--cursor", "p2", "--project", "prj_1"]);
    assert_eq!(second.json["sandboxes"].as_array().unwrap().len(), 1);
    let asked = seen(&mock, "GET", "/sandbox").pop().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&decode(query_value(&asked, "labels").unwrap())).unwrap(), json!({ "pill": "1", "pill_project": "prj_1" }));
}

#[test]
fn keys_and_addresses() {
    let (mock, _plugin, world) = daytona();
    with_sandbox(&world, "sb-1", "started");
    let none = Plugin::new(BIN).env("DAYTONA_API_URL", &mock.url).run(&["status", "--", "sb-1"]);
    assert_eq!((none.code, none.error_code()), (1, Some("no_credential")));
    let clear = Plugin::new(BIN).env("DAYTONA_API_URL", "http://daytona.example/api").secret("DAYTONA_API_KEY", KEY).run(&["status", "--", "sb-1"]);
    assert_eq!(clear.error_code(), Some("internal"));
    assert!(mock.seen().is_empty());
    assert_eq!(Plugin::new(BIN).run(&["warm", "list"]).code, 3);
    assert_eq!(Plugin::new(BIN).run(&["zap"]).error_code(), Some("unknown_command"));
}

#[test]
fn daytona_passes_the_sdk_conformance_checks() {
    let (mock, plugin, world) = daytona();
    with_sandbox(&world, "sbx_1", "stopped");
    conformance::ids_are_checked_first(&plugin, &mock, &["status", "stop", "kill", "destroy", "resume", "exec", "sync", "endpoint"]);
    // `resume` looks again through a moment's trouble, and `create` looks
    // for a sandbox whose answer was lost, until their time is up: a short
    // time keeps the faults below quick.
    let quick = plugin.clone().env("PILL_SANDBOX_DAYTONA_RESUME_WAIT_MS", "1500").env("PILL_SANDBOX_DAYTONA_CREATE_WAIT_MS", "2500");
    for args in [&["status", "--", "sbx_1"][..], &["create", "--image", "default", "--thread", "t"], &["resume", "--", "sbx_1"], &["stop", "--", "sbx_1"], &["endpoint", "--port", "9487", "--", "sbx_1"]] {
        let plugin = if matches!(args[0], "resume" | "create") { &quick } else { &plugin };
        conformance::refusals_are_json(plugin, &mock, args, true);
        conformance::broken_answers_are_json(plugin, &mock, args);
        conformance::no_secret_is_echoed(plugin, &mock, args);
    }
    for args in [&["destroy", "--", "sbx_1"][..], &["exec", "--", "sbx_1", "echo", "x"], &["list"], &["count"]] {
        conformance::no_secret_is_echoed(&plugin, &mock, args);
    }
    conformance::answers_within_its_time(&plugin, &mock, &["resume", "--", "sbx_1"], 5);
    conformance::answers_within_its_time(&plugin, &mock, &["create", "--image", "default", "--thread", "t"], 5);
}

#[test]
fn an_answer_without_its_frame_is_bad_answer_never_the_command_s_output() {
    let (_mock, plugin, world) = daytona();
    with_sandbox(&world, "sb-1", "started");
    let out = plugin.run(&["exec", "--", "sb-1", "pill-e2e-unframed"]);
    assert_eq!((out.code, out.error_code()), (1, Some("bad_answer")), "{}", out.stdout);
    assert!(!out.stdout.contains("pill-out-garbled"), "frame text passed off as output: {}", out.stdout);
    assert!(world.lock().unwrap().dirs.is_empty(), "its folder is removed");
}

#[test]
fn exec_passes_binary_output_through_byte_for_byte() {
    let (mock, plugin, world) = daytona();
    with_sandbox(&world, "sb-1", "started");
    // Every byte value on stdout, bytes that are not UTF-8 on stderr, apart, with the exit code.
    let out = plugin.run(&["exec", "--", "sb-1", "binary"]);
    assert_eq!(out.code, 3, "{}", out.stderr);
    assert!(out.raw_stdout == every_byte(), "stdout came back as {:?}", &out.raw_stdout[..out.raw_stdout.len().min(32)]);
    assert_eq!(out.stderr, String::from_utf8_lossy(b"\xff\xfe err \x80\n"), "stderr is the command's alone");
    // Non-UTF-8 stdin through `cat`: the same bytes back.
    let every: Vec<u8> = (0..=255u8).rev().cycle().take(64 * 1024).collect();
    let cat = plugin.run_with(&["exec", "--", "sb-1", "cat"], Some(&every), &[]);
    assert_eq!(cat.code, 0, "{}", cat.stderr);
    assert!(cat.raw_stdout == every, "cat's {} bytes came back as {} other bytes", every.len(), cat.raw_stdout.len());
    assert!(world.lock().unwrap().dirs.is_empty() && world.lock().unwrap().files.is_empty(), "exec left files behind");
    // stdout and stderr each in their own file, never on Daytona's pipe.
    for r in seen(&mock, "POST", "/process/execute") {
        let script = script_of(r.body["command"].as_str().unwrap());
        assert!(script.starts_with("d=/tmp/pill-exec-") || script.starts_with("mkdir -m 700 /tmp/pill-exec-"), "{script}");
    }
}

#[test]
fn a_base_tier_create_asks_daytona_s_default_and_no_size() {
    let (mock, plugin, _world) = daytona();
    for image in ["default", "pill-rust"] {
        mock.forget();
        let out = plugin.run(&["create", "--image", image, "--thread", "thr_1", "--project", "prj_1", "--ttl", "3600"]);
        assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
        // Daytona's default snapshot is `default`: said, so the hub warns a job that asked for `pill-rust`.
        assert_eq!(out.json["image"], "default", "started from Daytona's default snapshot: {}", out.json);
        let body = seen(&mock, "POST", "/sandbox").pop().unwrap().body;
        // A size beside Daytona's default snapshot is refused (400): none is sent.
        for key in ["cpu", "memory", "disk", "buildInfo", "snapshot"] {
            assert!(body.get(key).is_none(), "{key} on a base-tier create: {body}");
        }
        assert_eq!((body["labels"]["pill_thread"].clone(), body["autoStopInterval"].clone()), (json!("thr_1"), json!(60)));
    }
    // Asked a size, by name or as vCPUs and memory: built at it.
    for (args, cpu, memory, disk, image) in [(&["--size", "default"][..], 2, 4, 8, Some("default")), (&["--vcpu", "4", "--ram-gb", "8"], 4, 8, 10, Some("large")), (&["--vcpu", "3"], 3, 6, 10, None)] {
        let mut all = vec!["create", "--image", "default", "--thread", "t"];
        all.extend_from_slice(args);
        let out = plugin.run(&all);
        assert_eq!((out.code, out.json["image"].as_str()), (0, image), "{args:?}: {}", out.stdout);
        let body = seen(&mock, "POST", "/sandbox").pop().unwrap().body;
        assert_eq!((body["cpu"].clone(), body["memory"].clone(), body["disk"].clone()), (json!(cpu), json!(memory), json!(disk)), "{args:?}");
        assert_eq!(body["buildInfo"], json!({ "dockerfileContent": "FROM daytonaio/sandbox:0.11.0\n" }), "{args:?}");
        assert!(body.get("snapshot").is_none(), "{args:?}: {body}");
    }
}

/// A thread's sandbox (made with no `--ttl`) stops once idle a day, never
/// at Daytona's own 15-minute default: a live thread's outbound connections
/// and background work never count as activity there.
#[test]
fn a_thread_s_sandbox_with_no_ttl_stops_once_idle_a_day() {
    let (mock, plugin, _world) = daytona();
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_1"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    let body = seen(&mock, "POST", "/sandbox").pop().unwrap().body;
    assert_eq!((body["labels"]["pill_thread"].clone(), body["autoStopInterval"].clone()), (json!("thr_1"), json!(1440)));
    mock.forget();
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_1", "--ttl", "600"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(seen(&mock, "POST", "/sandbox").pop().unwrap().body["autoStopInterval"], json!(10), "a `--ttl` still says it");
}

#[test]
fn a_deleted_sandbox_is_not_found_never_stopped() {
    let (mock, plugin, world) = daytona();
    for (id, state) in [("sb-d", "destroyed"), ("sb-g", "destroying")] {
        with_sandbox(&world, id, state);
        let out = plugin.run(&["status", "--", id]);
        assert_eq!((out.code, out.error_code()), (1, Some("not_found")), "{state}: {}", out.stdout);
        assert_eq!(plugin.run(&["resume", "--", id]).error_code(), Some("not_found"), "{state}");
    }
    with_sandbox(&world, "sb-a", "started");
    world.lock().unwrap().sandboxes.get_mut("sb-a").unwrap()["desiredState"] = json!("destroyed");
    assert_eq!(plugin.run(&["status", "--", "sb-a"]).error_code(), Some("not_found"));
    assert_eq!(plugin.run(&["status", "--", "sb-none"]).error_code(), Some("not_found"));
    // Daytona deletes after it answers: `destroy` waits until it is gone, so
    // the next look finds nothing.
    world.lock().unwrap().delete_later = true;
    with_sandbox(&world, "sb-1", "started");
    mock.forget();
    assert_eq!(plugin.run(&["destroy", "--", "sb-1"]).json, json!({ "id": "sb-1", "state": "destroyed" }));
    assert!(!world.lock().unwrap().sandboxes.contains_key("sb-1"), "destroy answered before the sandbox was gone");
    assert_eq!(seen(&mock, "DELETE", "/sandbox/sb-1").len(), 1);
    assert!(!seen(&mock, "GET", "/sandbox/sb-1").is_empty());
    assert_eq!(plugin.run(&["status", "--", "sb-1"]).error_code(), Some("not_found"));
    assert_eq!(plugin.run(&["destroy", "--", "sb-1"]).json["state"], "destroyed");
}

// ---------------------------------------------------------------- v2

/// A stand-in Daytona v2: a global API (`home`) and a region's own (`eu`),
/// sharing one world; each holds its own sandboxes.
#[derive(Default)]
struct V2World {
    sandboxes: BTreeMap<String, (String, Value)>,
    n: u32,
    urls: BTreeMap<String, String>,
    regions: Option<Value>,
    reservations: Vec<Value>,
    catalog: Option<Value>,
    mac_refused: Option<(u16, String)>,
    files: BTreeMap<String, Vec<u8>>,
    stdin_read: Vec<u8>,
    dirs: std::collections::BTreeSet<String>,
    tgz: Vec<u8>,
    /// Processes still running, by id: their stdout pages.
    slow: BTreeMap<String, u32>,
    /// `/wait`s asked of each process.
    waits: BTreeMap<String, u32>,
    /// `GET /reservations` refused with this status.
    reservations_fail: Option<u16>,
    /// The next create is made, then its answer lost with this status.
    create_lost_once: Option<u16>,
    /// The status a new sandbox is made in (else `pending`).
    made_status: Option<String>,
    /// Deletes are refused with this status.
    delete_refused: Option<u16>,
    /// Ports made public already, by hand.
    public_ports: std::collections::BTreeSet<u16>,
    /// The region's API refuses every search.
    eu_search_fails: bool,
}

type V2Shared = Arc<Mutex<V2World>>;

fn v2_sandbox(id: &str, status: &str, class: &str, labels: Value, toolbox: &str) -> Value {
    json!({ "id": id, "name": id, "status": status, "class": class, "cpu": if class == "macos" { 5.0 } else { 1.0 }, "memory_mib": if class == "macos" { 12288 } else { 4096 },
        "created_at": "2026-12-16T10:00:00Z", "labels": labels, "toolbox_proxy_url": toolbox, "persistent": true })
}

fn v2_error(status: u16, code: &str, message: &str) -> Reply {
    Reply::json(status, json!({ "code": code, "message": message, "source": "DAYTONA_API" }))
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

fn v2_handle(world: &V2Shared, at: &str, req: &Seen) -> Reply {
    let mut w = world.lock().unwrap();
    let path = req.path().to_owned();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let here = |w: &V2World, id: &str| w.sandboxes.get(id).filter(|(a, _)| a == at).is_some();
    let not_found = || v2_error(404, "NOT_FOUND", "sandbox not found");
    match (req.method.as_str(), parts.as_slice()) {
        ("GET", ["regions"]) => match &w.regions {
            Some(r) if at == "home" => Reply::json(200, r.clone()),
            _ => not_found(),
        },
        ("GET", ["sandboxes"]) => v2_error(410, "GONE", "GET /sandboxes is not served on this deployment; use GET /sandboxes/search"),
        ("GET", ["sandboxes", "search"]) if at == "eu" && w.eu_search_fails => v2_error(503, "SEARCH_UNAVAILABLE", "search is down here"),
        ("GET", ["sandboxes", "search"]) => {
            let wanted: Value = serde_json::from_str(&decode(query_value(req, "labels").unwrap_or("%7B%7D"))).unwrap();
            let all: Vec<Value> = w.sandboxes.values().filter(|(a, s)| a == at && wanted.as_object().unwrap().iter().all(|(k, v)| s["labels"][k] == *v)).map(|(_, s)| s.clone()).collect();
            // Two to a page; the global API answers for every region too.
            let all: Vec<Value> = if at == "home" { w.sandboxes.values().filter(|(_, s)| wanted.as_object().unwrap().iter().all(|(k, v)| s["labels"][k] == *v)).map(|(_, s)| s.clone()).collect() } else { all };
            let from: usize = query_value(req, "cursor").map(|c| c.parse().unwrap()).unwrap_or(0);
            let page: Vec<Value> = all.iter().skip(from).take(2).cloned().collect();
            let next = if from + 2 < all.len() { json!((from + 2).to_string()) } else { Value::Null };
            Reply::json(200, json!({ "sandboxes": page, "next_cursor": next, "total": all.len() }))
        }
        ("POST", ["sandboxes"]) | ("POST", ["sandboxes", "macos"]) => {
            let mac = parts.len() == 2;
            if mac {
                if let Some((status, code)) = w.mac_refused.clone() {
                    return v2_error(status, &code, "refused");
                }
            }
            // The same idempotency key: the same sandbox.
            let key = req.header("idempotency-key").unwrap_or("").to_owned();
            if let Some((_, s)) = w.sandboxes.values().find(|(_, s)| s["labels"]["pill_create"] == key) {
                return Reply::json(202, s.clone());
            }
            w.n += 1;
            let id = format!("sb-{}", w.n);
            let toolbox = format!("{}/toolbox", w.urls[at]);
            let status = w.made_status.clone().unwrap_or_else(|| "pending".into());
            let made = v2_sandbox(&id, &status, if mac { "macos" } else { "linux" }, req.body["labels"].clone(), &toolbox);
            w.sandboxes.insert(id, (at.to_owned(), made.clone()));
            if let Some(lost) = w.create_lost_once.take() {
                return v2_error(lost, "INTERNAL_SERVER_ERROR", "the answer was lost");
            }
            Reply::json(202, json!({ "id": made["id"], "status": status, "toolbox_proxy_url": toolbox }))
        }
        ("GET", ["sandboxes", id]) => {
            if !here(&w, id) {
                return not_found();
            }
            let (_, s) = w.sandboxes.get_mut(*id).unwrap();
            let shown = s.clone();
            match s["status"].as_str().unwrap() {
                "pending" | "booting" => s["status"] = json!("running"),
                "deleting" => {
                    w.sandboxes.remove(*id);
                }
                _ => {}
            }
            Reply::json(200, shown)
        }
        ("DELETE", ["sandboxes", _]) if w.delete_refused.is_some() => v2_error(w.delete_refused.unwrap(), "refused", "not now"),
        ("DELETE", ["sandboxes", id]) => {
            if !here(&w, id) {
                return not_found();
            }
            w.sandboxes.get_mut(*id).unwrap().1["status"] = json!("deleting");
            Reply::json(202, json!({ "id": id, "status": "deleting" }))
        }
        ("POST", ["sandboxes", id, verb]) if ["stop", "start", "resume"].contains(verb) => {
            if !here(&w, id) {
                return not_found();
            }
            let s = &mut w.sandboxes.get_mut(*id).unwrap().1;
            let next = match (*verb, s["status"].as_str().unwrap()) {
                ("stop", "running") => "stopped",
                ("start", "stopped") => "booting",
                ("resume", "paused") => "running",
                _ => return v2_error(409, "CONFLICT", "not in a state for that"),
            };
            s["status"] = json!(next);
            Reply::json(202, json!({ "id": id, "status": next }))
        }
        ("GET", ["sandboxes", id, "ports", port]) => {
            if !here(&w, id) {
                return not_found();
            }
            let port: u16 = port.parse().unwrap();
            if w.public_ports.contains(&port) {
                Reply::json(200, json!({ "port": port, "public": true }))
            } else {
                v2_error(404, "NOT_FOUND", "port not exposed")
            }
        }
        ("POST", ["sandboxes", id, "ports", port, "preview-url"]) => {
            if !here(&w, id) {
                return not_found();
            }
            Reply::json(201, json!({ "url": format!("https://{port}-{id}.preview.daytona.com/"), "token": PREVIEW_TOKEN }))
        }
        ("GET", ["reservations"]) if w.reservations_fail.is_some() => v2_error(w.reservations_fail.unwrap(), "SERVICE_UNAVAILABLE", "reservations are down"),
        ("GET", ["reservations"]) => Reply::json(200, json!({ "reservations": if at == "eu" { w.reservations.clone() } else { Vec::new() }, "next_cursor": null })),
        ("GET", ["mac-models"]) => Reply::json(200, json!({ "mac_models": [
            { "id": "m4-10c-16g", "cores": 10, "memory_mib": 16384, "default_size": { "cores": 10, "memory_mib": 16384, "disk_mib": 81920 } },
            { "id": "m4-10c-24g", "cores": 10, "memory_mib": 24576, "default_size": { "cores": 5, "memory_mib": 12288, "disk_mib": 154624 } }
        ] })),
        ("GET", ["mac-catalog"]) => match &w.catalog {
            Some(c) if at == "eu" => Reply::json(200, c.clone()),
            Some(_) => Reply::json(200, json!({ "regions": [] })),
            None => not_found(),
        },
        ("POST", ["toolbox", id, "processes"]) => {
            if !here(&w, id) {
                return not_found();
            }
            assert_eq!(query_value(req, "logs"), Some("base64"), "{}", req.target);
            assert!(query_value(req, "waitMs").is_some() && req.body["kind"] == "exec" && req.body["stdin"] == "closed", "{:?}", req.body);
            let script = script_of(req.body["shellCommand"].as_str().unwrap());
            v2_execute(&mut w, &script)
        }
        ("GET", ["toolbox", _id, "processes", pid, "wait"]) => {
            assert!(w.slow.contains_key(*pid));
            let n = w.waits.entry((*pid).to_owned()).or_insert(0);
            *n += 1;
            // The wait's own time up, the process still running: said as `timed_out`, no exit code.
            if *pid == "proc-wexp" && *n == 1 {
                return Reply::json(200, json!({ "exitCode": null, "reason": "timed_out", "signal": null }));
            }
            Reply::json(200, json!({ "exitCode": 0, "reason": "exited", "signal": null }))
        }
        ("GET", ["toolbox", _id, "processes", pid]) => {
            assert!(w.slow.contains_key(*pid));
            Reply::json(200, json!({ "id": pid, "state": "running", "stdin": "closed" }))
        }
        ("GET", ["toolbox", _id, "processes", pid, "logs"]) => {
            assert_eq!(query_value(req, "encoding"), Some("base64"));
            let page = match query_value(req, "cursor") {
                None => json!({ "frames": [{ "channel": "stdout", "data": b64(b"part1 "), "cursor": "c1" }], "eof": false, "nextCursor": "c1" }),
                Some("c1") => json!({ "frames": [{ "channel": "stdout", "data": b64(b"part2\n"), "cursor": "c2" }, { "channel": "stderr", "data": b64(b"slow err"), "cursor": "c3" }], "eof": true, "nextCursor": "c3" }),
                other => panic!("an unknown cursor {other:?}"),
            };
            w.slow.remove(*pid);
            Reply::json(200, page)
        }
        ("POST", ["toolbox", id, "files", "upload"]) => {
            if !here(&w, id) {
                return not_found();
            }
            let path = decode(query_value(req, "path").unwrap());
            let boundary = req.header("content-type").unwrap().strip_prefix("multipart/form-data; boundary=").unwrap().to_owned();
            let raw = &req.raw_body;
            let start = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            let end = raw.len() - format!("\r\n--{boundary}--\r\n").len();
            w.files.insert(path, raw[start..end].to_vec());
            Reply::raw(200, "")
        }
        _ => v2_error(404, "NOT_FOUND", "cannot route"),
    }
}

/// A process that ended: its output as base64 frames, inline.
fn ended(stdout: &[u8], stderr: &[u8], code: i64) -> Reply {
    let mut frames = Vec::new();
    for (i, piece) in stdout.chunks(100).enumerate() {
        frames.push(json!({ "channel": "stdout", "data": b64(piece), "cursor": format!("o{i}") }));
    }
    if !stderr.is_empty() {
        frames.push(json!({ "channel": "stderr", "data": b64(stderr), "cursor": "e" }));
    }
    frames.push(json!({ "channel": "setup", "data": b64(b"not the command's"), "cursor": "s" }));
    Reply::json(201, json!({ "id": "proc-1", "state": "terminal", "exitCode": code, "reason": "exited", "stdin": "closed", "logs": { "frames": frames, "eof": true, "nextCursor": "z" } }))
}

fn v2_execute(w: &mut V2World, script: &str) -> Reply {
    if script == r#"mkdir -p "${HOME:-/tmp}/work""# {
        return ended(b"", b"", 0);
    }
    if let Some(dir) = script.strip_prefix("mkdir -m 700 ") {
        assert!(dir.starts_with("/tmp/pill-exec-") && w.dirs.insert(dir.to_owned()), "{script}");
        return ended(b"", b"", 0);
    }
    if let Some(dir) = script.strip_prefix("rm -rf ") {
        w.dirs.remove(dir);
        return ended(b"", b"", 0);
    }
    if script.starts_with("rm -f /tmp/pill-") {
        return ended(b"", b"", 0);
    }
    if script.contains("COPYFILE_DISABLE=1 tar -C \"$d\" -czf") {
        assert!(script.contains("umask 077") && script.ends_with("wc -c < \"$f\" | tr -d ' '"), "{script}");
        return ended(if w.tgz.is_empty() { b"none\n".to_vec() } else { format!("{}\n", w.tgz.len()).into_bytes() }.as_slice(), b"", 0);
    }
    if let Some(rest) = script.strip_prefix("tail -c +") {
        let from: usize = rest.split(' ').next().unwrap().parse().unwrap();
        let piece = &w.tgz[(from - 1).min(w.tgz.len())..(from - 1 + 512 * 1024).min(w.tgz.len())];
        return ended(b64(piece).as_bytes(), b"", 0);
    }
    // A member's command: never framed on v2, its output is apart already.
    assert!(!script.contains("pill-out-"), "no frame on v2: {script}");
    let mut line = script;
    if let Some(rest) = script.strip_prefix("exec < ") {
        let (file, after) = rest.split_once(" && rm -f ").unwrap();
        assert!(w.dirs.iter().any(|d| file == format!("{d}/in")), "stdin is in the command's own folder: {file}");
        w.stdin_read = w.files.remove(file).expect("stdin uploaded before it is read");
        line = after.split_once(" && ").unwrap().1;
    }
    let line = line.strip_prefix(r#"mkdir -p "${HOME:-/tmp}/work" && cd "${HOME:-/tmp}/work" && "#).unwrap_or_else(|| panic!("not in the work folder: {script}"));
    match line {
        "sh -c 'echo out; echo err >&2; exit 7'" => ended(b"out\n", b"err\n", 7),
        "binary" => ended(&every_byte(), b"\xff\xfe err \x80\n", 3),
        "cat" => ended(&w.stdin_read.clone(), b"", 0),
        "slow" | "wait-expiry" => {
            let pid = if line == "slow" { "proc-slow" } else { "proc-wexp" };
            w.slow.insert(pid.into(), 0);
            Reply::json(201, json!({ "id": pid, "state": "running", "stdin": "closed", "logs": { "frames": [], "eof": false } }))
        }
        "signaled" => Reply::json(201, json!({ "id": "p-sig", "state": "terminal", "exitCode": null, "reason": "signaled", "signal": "SIGKILL", "stdin": "closed", "logs": { "frames": [{ "channel": "stdout", "data": b64(b"before kill"), "cursor": "a" }], "eof": true } })),
        // A macOS v2 daemon's frames: URL-safe base64, unpadded (`hi_mac\n`; 0xfb 0xff 0xfe).
        "mac-logs" => Reply::json(201, json!({ "id": "p-mac", "state": "terminal", "exitCode": 0, "reason": "exited", "stdin": "closed", "logs": { "frames": [
            { "channel": "stdout", "data": "aGlfbWFjCg", "cursor": "a" },
            { "channel": "stderr", "data": "-__-", "cursor": "b" },
            { "channel": "stdout", "data": "+//+", "cursor": "c" }
        ], "eof": true } })),
        "lost" => Reply::json(201, json!({ "id": "p-lost", "state": "terminal", "exitCode": null, "reason": "lost", "stdin": "closed", "logs": { "frames": [], "eof": true } })),
        "proc-timeout" => Reply::json(201, json!({ "id": "p-to", "state": "terminal", "exitCode": null, "reason": "timed_out", "stdin": "closed", "logs": { "frames": [{ "channel": "stdout", "data": b64(b"partial"), "cursor": "a" }], "eof": true } })),
        other => ended(format!("ran: {other}").as_bytes(), b"", 0),
    }
}

/// A v2 Daytona (`home`) with a region's own API (`eu`) beside it.
fn daytona_v2() -> (MockApi, MockApi, Plugin, V2Shared) {
    let world: V2Shared = Arc::default();
    let (a, b) = (world.clone(), world.clone());
    let home = MockApi::start(move |req| v2_handle(&a, "home", req));
    let eu = MockApi::start(move |req| v2_handle(&b, "eu", req));
    {
        let mut w = world.lock().unwrap();
        w.urls.insert("home".into(), home.url.clone());
        w.urls.insert("eu".into(), eu.url.clone());
        w.regions = Some(json!({ "regions": [
            { "id": "earth", "available": true },
            { "id": "eu-central-fra-1", "available": true, "parent_region_ids": ["eu-central", "eu", "earth"], "api_base_url": eu.url }
        ], "default_region_id": "eu-central-fra-1" }));
    }
    let plugin = Plugin::new(BIN)
        .env("DAYTONA_API_URL", &home.url)
        .env("PILL_SANDBOX_DAYTONA_API_VERSION", "v2")
        .env("PILL_SANDBOX_DAYTONA_POLL_MS", "10")
        .secret("DAYTONA_API_KEY", KEY)
        .never_print_on_failure(PREVIEW_TOKEN);
    (home, eu, plugin, world)
}

fn put_v2(world: &V2Shared, at: &str, id: &str, status: &str, class: &str) {
    let mut w = world.lock().unwrap();
    let toolbox = format!("{}/toolbox", w.urls[at]);
    let s = v2_sandbox(id, status, class, json!({ "pill": "1", "pill_thread": "thr_1", "pill_project": "prj_1" }), &toolbox);
    w.sandboxes.insert(id.into(), (at.into(), s));
}

#[test]
fn which_daytona_is_said_by_api_version_then_address() {
    // A loopback address is v0 unless told: the v0 stand-in answers.
    let (mock, plugin, world) = daytona();
    with_sandbox(&world, "sb-1", "started");
    assert_eq!(plugin.run(&["status", "--", "sb-1"]).json["state"], "running");
    assert!(seen(&mock, "GET", "/sandbox/sb-1").len() == 1 && seen(&mock, "GET", "/sandboxes/sb-1").is_empty());
    // Told v2 (the environment, or the credential's own `api_version`): v2's paths.
    let (home, _eu, v2, world) = daytona_v2();
    put_v2(&world, "home", "sb-9", "running", "linux");
    assert_eq!(v2.run(&["status", "--", "sb-9"]).json, json!({ "id": "sb-9", "state": "running" }));
    let cred = json!({ "api_key": KEY, "url": home.url, "api_version": "v2" }).to_string();
    let by_cred = Plugin::new(BIN).env("PILL_SANDBOX_DAYTONA_POLL_MS", "10").secret("DAYTONA_API_KEY", &cred).never_print(KEY);
    assert_eq!(by_cred.run(&["status", "--", "sb-9"]).json["state"], "running");
    assert_eq!(seen(&home, "GET", "/sandboxes/sb-9").len(), 2);
    let bad = Plugin::new(BIN).env("DAYTONA_API_URL", &home.url).env("PILL_SANDBOX_DAYTONA_API_VERSION", "v9").secret("DAYTONA_API_KEY", KEY).run(&["count"]);
    assert_eq!(bad.error_code(), Some("no_credential"));
}

#[test]
fn a_v0_key_refuses_a_mac_and_says_what_to_get() {
    let (mock, plugin, _world) = daytona();
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_1", "--os", "macos"]);
    assert_eq!((out.code, out.error_code()), (3, Some("unsupported")), "{}", out.stdout);
    assert!(out.stdout.contains("Daytona v2 project API key from app.daytona.com"), "{}", out.stdout);
    assert!(mock.seen().is_empty(), "nothing asked of Daytona");
    // `--os` is linux or macos; a Mac never takes a named size.
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "t", "--os", "windows"]).error_code(), Some("invalid_input"));
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "t", "--os", "macos", "--size", "large"]).error_code(), Some("invalid_input"));
    // `--os linux` on v0: as before.
    let linux = plugin.run(&["create", "--image", "default", "--thread", "t", "--os", "LINUX"]);
    assert_eq!(linux.json["state"], "running", "{}", linux.stdout);
}

#[test]
fn a_v2_linux_sandbox_through_its_life() {
    let (home, eu, plugin, world) = daytona_v2();
    let out = plugin.run(&["create", "--image", "pill-rust", "--thread", "thr_1", "--project", "prj_1", "--size", "large", "--ttl", "3600"]);
    assert_eq!((out.code, out.json["state"].as_str(), out.json["image"].as_str()), (0, Some("running"), Some("large")), "{}", out.stdout);
    let id = out.json["id"].as_str().unwrap().to_owned();
    let create = &seen(&home, "POST", "/sandboxes")[0];
    let tag = create.body["idempotency_key"].as_str().unwrap().to_owned();
    assert_eq!(create.header("idempotency-key"), Some(tag.as_str()));
    assert_eq!((create.body["persistent"].clone(), create.body["lifecycle_policy"].clone()), (json!(true), json!({ "idle_expiry_seconds": 3600, "on_idle_timeout": "stop" })));
    assert_eq!((create.body["cpu"].clone(), create.body["memory_mib"].clone(), create.body["disk_mib"].clone()), (json!(2.0), json!(8192), json!(10240)));
    assert_eq!(create.body["labels"]["pill_create"].as_str(), Some(tag.as_str()));
    assert!(eu.seen().iter().all(|r| r.method == "GET"), "made where it was asked");
    let mkdir = seen(&home, "POST", "/processes").pop().unwrap();
    assert_eq!(mkdir.path(), format!("/toolbox/{id}/processes"));
    assert_eq!(mkdir.body["shellCommand"], r#"sh -c 'mkdir -p "${HOME:-/tmp}/work"'"#);

    assert_eq!(plugin.run(&["status", "--", &id]).json, json!({ "id": id, "state": "running" }));
    // stdout and stderr apart and byte for byte, the exit code, no frame.
    let out = plugin.run(&["exec", "--", &id, "sh", "-c", "echo out; echo err >&2; exit 7"]);
    assert_eq!((out.code, out.stdout.as_str(), out.stderr.as_str()), (7, "out\n", "err\n"));
    let out = plugin.run(&["exec", "--", &id, "binary"]);
    assert_eq!(out.code, 3);
    assert!(out.raw_stdout == every_byte());
    assert_eq!(out.stderr, String::from_utf8_lossy(b"\xff\xfe err \x80\n"));
    // stdin uploaded into its own folder, read, the folder removed.
    let input: Vec<u8> = (0..=255u8).rev().collect();
    let out = plugin.run_with(&["exec", "--", &id, "cat"], Some(&input), &[]);
    assert!(out.code == 0 && out.raw_stdout == input, "{}", out.stderr);
    assert!(world.lock().unwrap().dirs.is_empty() && world.lock().unwrap().files.is_empty());
    // A process still running: waited for, its logs read page by page.
    let out = plugin.run(&["exec", "--", &id, "slow"]);
    assert_eq!((out.code, out.stdout.as_str(), out.stderr.as_str()), (0, "part1 part2\n", "slow err"));
    assert_eq!(seen(&home, "GET", "/wait").len(), 1);
    // sync: packed with a Mac's tools in mind, read back, unpacked.
    world.lock().unwrap().tgz = packed(|t| entry(t, "out/a.txt", b'0', b"hello"));
    let to = scratch("v2-sync");
    let out = plugin.run(&["sync", "--to", to.to_str().unwrap(), "--", &id]);
    assert_eq!((out.code, out.json["files"].as_u64()), (0, Some(1)), "{}", out.stdout);
    assert_eq!(std::fs::read(to.join("out/a.txt")).unwrap(), b"hello");
    // endpoint: a private preview's token as headers, never v2's own ports.
    let out = plugin.run(&["endpoint", "--port", "3000", "--", &id]);
    assert_eq!(out.json["url"], format!("https://3000-{id}.preview.daytona.com/"));
    assert_eq!(out.json["headers"]["X-Daytona-Preview-Token"], PREVIEW_TOKEN);
    for port in ["2281", "22220"] {
        assert_eq!(plugin.run(&["endpoint", "--port", port, "--", &id]).error_code(), Some("invalid_input"), "{port}");
    }
    // list and count: `/sandboxes/search`, never `GET /sandboxes` (410 on v2).
    put_v2(&world, "eu", "sb-eu", "running", "macos");
    put_v2(&world, "home", "sb-stopped", "stopped", "linux");
    let list = plugin.run(&["list"]);
    let ids: Vec<&str> = list.json["sandboxes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [id.as_str(), "sb-eu"], "each once, across the global and the region's answers: {}", list.stdout);
    let mac = list.json["sandboxes"].as_array().unwrap().iter().find(|s| s["id"] == "sb-eu").unwrap().clone();
    assert_eq!((mac["vcpu"].clone(), mac["mem_gb"].clone(), mac["thread"].clone()), (json!(5), json!(12), json!("thr_1")));
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 2 }));
    assert!(home.seen().iter().chain(eu.seen().iter()).all(|r| !(r.method == "GET" && r.path() == "/sandboxes")), "never GET /sandboxes");
    // stop, resume, destroy.
    assert_eq!(plugin.run(&["stop", "--", &id]).json["state"], "stopped");
    assert_eq!(plugin.run(&["stop", "--", &id]).json["state"], "stopped", "stopped already: stopped");
    assert_eq!(plugin.run(&["resume", "--", &id]).json["state"], "running");
    assert_eq!(seen(&home, "POST", "/start").len(), 1);
    assert!(seen(&home, "POST", "/reset-idle-timer").is_empty(), "woken: its idle timer starts by itself");
    // Running: its idle timer started again; refused (the stand-in knows no
    // such path), it is running all the same, and warned of.
    let again = plugin.run(&["resume", "--", &id]);
    assert_eq!(again.json, json!({ "id": id, "state": "running" }));
    assert!(again.stderr.starts_with("warning: the sandbox's idle timer was not started again: daytona.io answered 404"), "{}", again.stderr);
    assert_eq!(seen(&home, "POST", &format!("/sandboxes/{id}/reset-idle-timer")).len(), 1);
    assert_eq!(plugin.run(&["destroy", "--", &id]).json["state"], "destroyed");
    assert_eq!(plugin.run(&["status", "--", &id]).error_code(), Some("not_found"));
    assert_eq!(plugin.run(&["destroy", "--", &id]).json["state"], "destroyed", "gone already: destroyed");
    assert_eq!(plugin.run(&["kill", "--", &id]).json["state"], "stopped");
}

#[test]
fn a_sandbox_in_a_region_is_found_at_the_region_s_api() {
    let (home, eu, plugin, world) = daytona_v2();
    put_v2(&world, "eu", "sb-eu", "paused", "macos");
    assert_eq!(plugin.run(&["status", "--", "sb-eu"]).json["state"], "stopped");
    assert_eq!(seen(&home, "GET", "/sandboxes/sb-eu").len(), 1);
    assert!(!seen(&eu, "GET", "/sandboxes/sb-eu").is_empty());
    // Paused: resumed (its memory kept), at the region's API.
    assert_eq!(plugin.run(&["resume", "--", "sb-eu"]).json["state"], "running");
    assert_eq!(seen(&eu, "POST", "/resume").len(), 1);
    let out = plugin.run(&["exec", "--", "sb-eu", "echo", "hi"]);
    assert_eq!(out.stdout, "ran: echo hi");
    assert_eq!(seen(&eu, "POST", "/processes").len(), 1, "through the toolbox it names");
}

fn mac_create(plugin: &Plugin) -> pill_sandbox_sdk::testing::Out {
    plugin.run(&["create", "--image", "default", "--thread", "thr_1", "--project", "prj_1", "--os", "macos"])
}

#[test]
fn a_mac_goes_under_a_reservation_with_room_before_a_new_one() {
    let (home, eu, plugin, world) = daytona_v2();
    world.lock().unwrap().reservations = vec![
        json!({ "id": "res_full", "status": "active", "model": "m4-10c-24g", "region_id": "eu-central-fra-1", "capacity": { "cores": 10, "memory_mib": 24576, "disk_mib": 343040 }, "resources_used": { "cores": 10, "memory_mib": 24576, "disk_mib": 309248 }, "slots_used": 2 }),
        json!({ "id": "res_half", "status": "active", "model": "m4-10c-24g", "region_id": "eu-central-fra-1", "capacity": { "cores": 10, "memory_mib": 24576, "disk_mib": 343040 }, "resources_used": { "cores": 5, "memory_mib": 12288, "disk_mib": 154624 }, "slots_used": 1 }),
    ];
    let out = mac_create(&plugin);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert!(out.json.get("image").is_none(), "a Mac is no Linux size");
    assert!(seen(&home, "POST", "/sandboxes/macos").is_empty(), "made at the region's API");
    let made = &seen(&eu, "POST", "/sandboxes/macos")[0];
    assert_eq!((made.body["reservation"].clone(), made.body["region_id"].clone(), made.body["image"].clone()), (json!("res_half"), json!("eu-central-fra-1"), json!("base-macos")));
    assert!(made.body.get("auto_renew").is_none() && made.body.get("cores").is_none(), "{:?}", made.body);
    assert_eq!((made.body["persistent"].clone(), made.body["lifecycle_policy"]["on_idle_timeout"].clone()), (json!(true), json!("stop")));
    assert!(made.header("idempotency-key").is_some());
    assert!(seen(&eu, "GET", "/mac-catalog").is_empty(), "no new lease looked for");
}

#[test]
fn a_new_mac_is_leased_where_the_cheapest_is_and_never_renewed() {
    let (_home, eu, plugin, world) = daytona_v2();
    world.lock().unwrap().catalog = Some(json!({ "regions": [{ "id": "eu-central-fra-1", "default_model": "m4-10c-16g", "models": [
        { "model": "m4-10c-16g", "available": 0, "price": { "cents_per_hour": 134.92, "period_cents": 3239, "currency": "usd", "period_seconds": 86400 } },
        { "model": "m4-10c-24g", "available": 1, "price": { "cents_per_hour": 147.88, "period_cents": 3550, "currency": "usd", "period_seconds": 86400 } }
    ] }] }));
    let out = plugin.run(&["create", "--image", "my-xcode-image", "--thread", "thr_1", "--os", "macos", "--vcpu", "6", "--ram-gb", "16"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    let made = &seen(&eu, "POST", "/sandboxes/macos")[0];
    assert_eq!((made.body["reservation"].clone(), made.body["auto_renew"].clone(), made.body["region_id"].clone()), (json!("new"), json!(false), json!("eu-central-fra-1")));
    assert_eq!((made.body["image"].clone(), made.body["cores"].clone(), made.body["memory_mib"].clone()), (json!("my-xcode-image"), json!(6), json!(16384)));
    // None on offer that fits: capacity, so pill tries the next provider.
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_1", "--os", "macos", "--ram-gb", "48"]);
    assert_eq!((out.code, out.error_code()), (1, Some("capacity_exhausted")), "{}", out.stdout);
    assert!(out.stdout.contains("no Daytona macOS machines with any cores and 48 GiB are currently available across regions"), "{}", out.stdout);
}

#[test]
fn a_mac_the_organization_cannot_have_is_said_plainly() {
    let (_home, _eu, plugin, world) = daytona_v2();
    world.lock().unwrap().mac_refused = Some((403, "FEATURE_NOT_ENABLED".into()));
    let out = mac_create(&plugin);
    assert_eq!((out.code, out.error_code()), (1, Some("unsupported")), "{}", out.stdout);
    assert!(out.stdout.contains("FEATURE_NOT_ENABLED") && out.stdout.contains("turned on by Daytona"), "{}", out.stdout);
    world.lock().unwrap().mac_refused = Some((402, "INSUFFICIENT_BALANCE".into()));
    assert_eq!(mac_create(&plugin).error_code(), Some("payment_required"));
    world.lock().unwrap().mac_refused = Some((409, "NO_MAC_AVAILABLE".into()));
    assert_eq!(mac_create(&plugin).error_code(), Some("capacity_exhausted"));
    assert!(world.lock().unwrap().sandboxes.is_empty(), "nothing left behind");
}

#[test]
fn daytona_v2_passes_the_sdk_conformance_checks() {
    let (home, _eu, plugin, world) = daytona_v2();
    // One API alone, so every fault below is the one asked.
    world.lock().unwrap().regions = None;
    put_v2(&world, "home", "sbx_1", "stopped", "linux");
    conformance::ids_are_checked_first(&plugin, &home, &["status", "stop", "kill", "destroy", "resume", "exec", "sync", "endpoint"]);
    let quick = plugin.clone().env("PILL_SANDBOX_DAYTONA_RESUME_WAIT_MS", "1500").env("PILL_SANDBOX_DAYTONA_CREATE_WAIT_MS", "2500");
    for args in [&["status", "--", "sbx_1"][..], &["create", "--image", "default", "--thread", "t"], &["resume", "--", "sbx_1"], &["stop", "--", "sbx_1"], &["endpoint", "--port", "9487", "--", "sbx_1"]] {
        let plugin = if matches!(args[0], "resume" | "create") { &quick } else { &plugin };
        conformance::refusals_are_json(plugin, &home, args, true);
        conformance::broken_answers_are_json(plugin, &home, args);
        conformance::no_secret_is_echoed(plugin, &home, args);
    }
    for args in [&["destroy", "--", "sbx_1"][..], &["exec", "--", "sbx_1", "echo", "x"], &["list"], &["count"]] {
        conformance::no_secret_is_echoed(&plugin, &home, args);
    }
    conformance::answers_within_its_time(&plugin, &home, &["resume", "--", "sbx_1"], 5);
    conformance::answers_within_its_time(&plugin, &home, &["create", "--image", "default", "--thread", "t"], 5);
}

#[test]
fn reservations_that_cannot_be_read_never_buy_a_new_mac() {
    let (home, eu, plugin, world) = daytona_v2();
    world.lock().unwrap().catalog = Some(json!({ "regions": [{ "id": "eu-central-fra-1", "models": [{ "model": "m4-10c-24g", "available": 3, "price": { "period_cents": 3550 } }] }] }));
    for status in [503, 429, 500] {
        world.lock().unwrap().reservations_fail = Some(status);
        let out = mac_create(&plugin);
        assert_ne!(out.code, 0, "{status}: {}", out.stdout);
        assert!(out.stdout.contains("reservations could not be read, so no new Mac is leased"), "{status}: {}", out.stdout);
    }
    let posts = seen(&home, "POST", "/sandboxes/macos").len() + seen(&eu, "POST", "/sandboxes/macos").len();
    assert_eq!(posts, 0, "not one Mac bought while the reservations are unknown");
    assert!(seen(&eu, "GET", "/mac-catalog").is_empty() && world.lock().unwrap().sandboxes.is_empty());
    // A region that keeps none (404) is passed over: then a new lease, as before.
    world.lock().unwrap().reservations_fail = Some(404);
    let out = mac_create(&plugin);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    assert_eq!(seen(&eu, "POST", "/sandboxes/macos")[0].body["reservation"], "new");
}

#[test]
fn a_lost_create_answer_is_asked_again_under_the_same_key() {
    let (home, _eu, plugin, world) = daytona_v2();
    world.lock().unwrap().create_lost_once = Some(500);
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_1"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    let posts = seen(&home, "POST", "/sandboxes");
    assert_eq!(posts.len(), 2, "asked again once");
    let keys: Vec<&str> = posts.iter().map(|p| p.header("idempotency-key").unwrap()).collect();
    assert_eq!(keys[0], keys[1], "under the same key");
    assert_eq!(posts[0].body, posts[1].body);
    assert_eq!(world.lock().unwrap().sandboxes.len(), 1, "made once");
}

#[test]
fn a_mac_that_fails_to_start_is_deleted_where_it_was_made() {
    let (home, eu, plugin, world) = daytona_v2();
    world.lock().unwrap().catalog = Some(json!({ "regions": [{ "id": "eu-central-fra-1", "models": [{ "model": "m4-10c-24g", "available": 1, "price": { "period_cents": 3550 } }] }] }));
    world.lock().unwrap().made_status = Some("failed".into());
    let out = mac_create(&plugin);
    assert_eq!((out.code, out.error_code()), (1, Some("create_failed")), "{}", out.stdout);
    assert!(out.stdout.contains("reservation stays the organization's"), "{}", out.stdout);
    assert_eq!(seen(&eu, "DELETE", "/sandboxes/sb-1").len(), 1, "deleted at the region's API");
    assert!(seen(&home, "DELETE", "/sandboxes/sb-1").is_empty());
    assert!(world.lock().unwrap().sandboxes.is_empty(), "nothing left behind");
}

#[test]
fn a_process_s_end_is_told_as_the_spec_has_it() {
    let (home, _eu, plugin, world) = daytona_v2();
    put_v2(&world, "home", "sb-p", "running", "linux");
    // Killed by a signal, no exit code: 137, what it printed kept.
    let out = plugin.run(&["exec", "--", "sb-p", "signaled"]);
    assert_eq!((out.code, out.stdout.as_str()), (137, "before kill"));
    // Lost: never an exit code made up.
    assert_eq!(plugin.run(&["exec", "--", "sb-p", "lost"]).error_code(), Some("bad_answer"));
    // Its own time up: 124, as `timeout` has it, said on stderr.
    let out = plugin.run(&["exec", "--", "sb-p", "proc-timeout"]);
    assert_eq!((out.code, out.stdout.as_str()), (124, "partial"));
    assert!(out.stderr.contains("was stopped"), "{}", out.stderr);
    // A wait that ran out while it still ran: looked at, waited for again, then its logs.
    let out = plugin.run(&["exec", "--", "sb-p", "wait-expiry"]);
    assert_eq!((out.code, out.stdout.as_str(), out.stderr.as_str()), (0, "part1 part2\n", "slow err"));
    assert_eq!(world.lock().unwrap().waits.get("proc-wexp"), Some(&2));
    assert_eq!(seen(&home, "GET", "/processes/proc-wexp").len(), 1, "the process looked at once between its waits");
}

#[test]
fn a_macos_daemon_s_unpadded_url_safe_logs_come_back_byte_for_byte() {
    let (_home, _eu, plugin, world) = daytona_v2();
    put_v2(&world, "home", "sb-m", "running", "macos");
    let out = plugin.run(&["exec", "--", "sb-m", "mac-logs"]);
    assert!(out.raw_stdout == b"hi_mac\n\xfb\xff\xfe", "{:?} {}", out.raw_stdout, out.stderr);
    assert_eq!((out.code, out.stderr.as_str()), (0, String::from_utf8_lossy(&[0xfb, 0xff, 0xfe]).as_ref()));
}

/// `GET /mac-catalog` as Daytona's US West answers it live: each offer's
/// model an object, read by its id, its own cores and memory deciding
/// when `/mac-models` does not list it.
#[test]
fn a_catalog_s_object_models_are_leased_by_their_id() {
    let (_home, eu, plugin, world) = daytona_v2();
    world.lock().unwrap().catalog = Some(json!({ "regions": [{ "id": "eu-central-fra-1", "models": [
        { "model": { "id": "m4pro-12c-48g", "cores": 12, "memory_mib": 49152, "default_size": { "cores": 6, "memory_mib": 24576, "disk_mib": 104448 } }, "available": 17, "price": { "period_cents": 6941 } }
    ] }] }));
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_1", "--os", "macos", "--vcpu", "12", "--ram-gb", "48"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    let made = &seen(&eu, "POST", "/sandboxes/macos")[0];
    assert_eq!((made.body["reservation"].clone(), made.body["region_id"].clone()), (json!("new"), json!("eu-central-fra-1")));
    // Its inline 48 GiB holds no 64: none on offer, never a lease that cannot hold it.
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_1", "--os", "macos", "--ram-gb", "64"]);
    assert_eq!((out.code, out.error_code()), (1, Some("capacity_exhausted")), "{}", out.stdout);
    assert_eq!(seen(&eu, "POST", "/sandboxes/macos").len(), 1);
}

#[test]
fn a_target_is_read_through_the_regions_parents() {
    let (home, eu, _plugin, world) = daytona_v2();
    // The cheaper Mac is in Ashburn; `earth` and `eu` hold Frankfurt (its parents, as `/regions` says them).
    world.lock().unwrap().catalog = Some(json!({ "regions": [
        { "id": "us-east-ash-1", "models": [{ "model": "m4-10c-16g", "available": 2, "price": { "period_cents": 3239 } }] },
        { "id": "eu-central-fra-1", "models": [{ "model": "m4-10c-24g", "available": 1, "price": { "period_cents": 3550 } }] }
    ] }));
    for target in ["earth", "eu"] {
        let cred = json!({ "api_key": KEY, "url": home.url, "api_version": "v2", "target": target }).to_string();
        let plugin = Plugin::new(BIN).env("PILL_SANDBOX_DAYTONA_POLL_MS", "10").secret("DAYTONA_API_KEY", &cred).never_print(KEY);
        let out = mac_create(&plugin);
        assert_eq!(out.json["state"], "running", "{target}: {}", out.stdout);
        let made = seen(&eu, "POST", "/sandboxes/macos").pop().unwrap();
        assert_eq!(made.body["region_id"], "eu-central-fra-1", "{target}");
    }
}

#[test]
fn a_port_made_public_by_hand_is_never_handed_out_as_private() {
    let (_home, _eu, plugin, world) = daytona_v2();
    put_v2(&world, "home", "sb-e", "running", "linux");
    world.lock().unwrap().public_ports.insert(8080);
    let out = plugin.run(&["endpoint", "--port", "8080", "--", "sb-e"]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_private")), "{}", out.stdout);
    assert!(!out.stdout.contains(PREVIEW_TOKEN) && !out.stdout.contains("preview.daytona.com"));
    assert_eq!(plugin.run(&["endpoint", "--port", "3000", "--", "sb-e"]).json["port"], 3000, "one not exposed yet: private, as asked");
}

#[test]
fn a_region_s_search_that_fails_never_fails_the_count() {
    let (_home, _eu, plugin, world) = daytona_v2();
    put_v2(&world, "home", "sb-a", "running", "linux");
    put_v2(&world, "eu", "sb-b", "running", "macos");
    world.lock().unwrap().eu_search_fails = true;
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 2 }), "the global answer holds both");
    let ids: Vec<String> = plugin.run(&["list"]).json["sandboxes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_owned()).collect();
    assert_eq!(ids, ["sb-a", "sb-b"]);
}

#[test]
fn a_failed_sandbox_that_cannot_be_deleted_is_starting() {
    let create = ["create", "--image", "default", "--thread", "t"];
    let (mock, plugin, world) = daytona();
    for (made, mkdir_fails) in [(Some("build_failed"), false), (None, true)] {
        {
            let mut w = world.lock().unwrap();
            (w.made_state, w.mkdir_fails, w.delete_refused) = (made.map(str::to_owned), mkdir_fails, Some(500));
            w.sandboxes.clear();
        }
        mock.forget();
        let out = plugin.run(&create);
        let id = world.lock().unwrap().sandboxes.keys().next().unwrap().clone();
        assert_eq!((out.code, &out.json), (0, &json!({ "id": id, "state": "starting", "image": "default" })), "{}", out.stdout);
        assert!(out.stderr.contains("could not be deleted, and is said to be starting"), "{}", out.stderr);
        assert_eq!(seen(&mock, "DELETE", &format!("/sandbox/{id}")).len(), 1);
    }
    let (home, _eu, plugin, world) = daytona_v2();
    {
        let mut w = world.lock().unwrap();
        (w.made_status, w.delete_refused) = (Some("failed".into()), Some(500));
    }
    let out = plugin.run(&create);
    assert_eq!((out.code, &out.json), (0, &json!({ "id": "sb-1", "state": "starting", "image": "default" })), "{}", out.stdout);
    assert!(out.stderr.contains("could not be deleted, and is said to be starting"), "{}", out.stderr);
    assert_eq!(seen(&home, "DELETE", "/sandboxes/sb-1").len(), 1);
}
