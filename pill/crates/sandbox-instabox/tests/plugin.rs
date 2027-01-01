//! `pill-sandbox-instabox` run as pill runs it, against a stand-in
//! instabox.sh: its async operations, exec, ports and faults on demand.

use base64::Engine;
use pill_sandbox_sdk::protocol::Describe;
use pill_sandbox_sdk::testing::{conformance, Fault, MockApi, Plugin, Reply, Seen};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_pill-sandbox-instabox");
const KEY: &str = "ibk_test_0123456789abcdef";
const PORT_TOKEN: &str = "ibp_porttoken_abcdef123456";
const ROTATED: &str = "ibp_rotated_9876543210zyx";
/// Raw bytes of each stream a command's own answer carries.
const EXEC_PIECE: usize = pill_sandbox_instabox::EXEC_PIECE;
const OUTPUT_MOST: usize = pill_sandbox_instabox::OUTPUT_MOST;

/// The stand-in's world: its sandboxes, operations, a published port, the
/// work tree a sandbox packs, and stdin staged to it.
#[derive(Default)]
struct World {
    machines: BTreeMap<String, Value>,
    ops: BTreeMap<String, Value>,
    n: u32,
    /// How an operation ends: `succeeded` unless a test says otherwise.
    op_end: Option<Value>,
    /// The state a create leaves its sandbox in, once its operation ends.
    made_state: Option<String>,
    /// The template a sandbox made says it is of.
    template: Option<Value>,
    published: bool,
    /// What a publish answers as its access (a port asked private that is not).
    access_override: Option<String>,
    /// The packed work tree `sync` reads back.
    tgz: Vec<u8>,
    staged: Vec<u8>,
    /// Making the work folder exits 1; staging stdin exits 1.
    mkdir_fails: bool,
    stage_fails: bool,
    /// A sandbox's look refused with this status, this many times (`u32::MAX`: always).
    get_refused: Option<(u16, u32)>,
    /// Files in the sandbox: a command's output files.
    files: BTreeMap<String, Vec<u8>>,
    /// Private ports' tokens kept in the sandbox, by port.
    kept: BTreeMap<String, String>,
    /// A publication's id, new with every rotation.
    publication: u32,
    /// A deleted sandbox stays `deleting` for this many looks before it is gone.
    deleting_looks: Option<u32>,
    /// How many looks at an Android sandbox's phone find it not booted yet.
    boot_looks: u32,
}

type Shared = Arc<Mutex<World>>;

fn machine(id: &str, state: &str, ready: bool) -> Value {
    json!({ "id": id, "name": format!("pill-{id}"), "state": state, "createdAt": "2026-12-16T10:00:00Z", "runtime": { "ready": ready },
            "spec": { "vcpus": 4, "memMiB": 8192 }, "metadata": { "pill": "1", "pill.thread": "thr_1", "pill.project": "prj_1" } })
}

fn op(w: &mut World, machine: &str, kind: &str) -> Reply {
    w.n += 1;
    let id = format!("op_{}", w.n);
    let queued = json!({ "id": id, "machineId": machine, "type": kind, "state": "queued" });
    w.ops.insert(id, queued.clone());
    Reply::json(202, queued)
}

fn handle(world: &Shared, req: &Seen) -> Reply {
    let mut w = world.lock().unwrap();
    let path = req.path().to_owned();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match (req.method.as_str(), parts.as_slice()) {
        ("POST", ["v1", "machines"]) => {
            w.n += 1;
            let id = format!("m_new{}", w.n);
            let state = w.made_state.clone().unwrap_or_else(|| "running".into());
            let ready = state == "running";
            let mut made = machine(&id, &state, ready);
            if let Some(template) = &w.template {
                made["template"] = template.clone();
            }
            w.machines.insert(id.clone(), made);
            op(&mut w, &id, "create")
        }
        ("GET", ["v1", "machines"]) => {
            let all: Vec<Value> = w.machines.values().cloned().collect();
            if req.query().contains("cursor=p2") {
                Reply::json(200, json!({ "machines": all[all.len() / 2..], "nextCursor": null }))
            } else if all.len() > 1 {
                Reply::json(200, json!({ "machines": all[..all.len() / 2], "nextCursor": "p2" }))
            } else {
                Reply::json(200, json!({ "machines": all, "nextCursor": null }))
            }
        }
        ("GET", ["v1", "machines", id]) => {
            if let Some((status, left)) = w.get_refused.as_mut().filter(|(_, left)| *left > 0) {
                let status = *status;
                *left = left.saturating_sub(if *left == u32::MAX { 0 } else { 1 });
                return Reply::error(status, &format!("e_{status}"), "refused");
            }
            // Being deleted: `deleting` for a few looks, then gone.
            if let (Some(left), Some(m)) = (w.deleting_looks, w.machines.get(*id).filter(|m| m["state"] == "deleting").cloned()) {
                if left == 0 {
                    w.machines.remove(*id);
                    return Reply::error(404, "not_found", "machine not found");
                }
                w.deleting_looks = Some(left - 1);
                return Reply::json(200, m);
            }
            match w.machines.get_mut(*id) {
                // A sandbox starting is running, ready, once looked at.
                Some(m) if m["state"] == "starting" => {
                    m["state"] = json!("running");
                    m["runtime"]["ready"] = json!(true);
                    Reply::json(200, m.clone())
                }
                Some(m) => Reply::json(200, m.clone()),
                None => Reply::error(404, "not_found", "no such sandbox"),
            }
        }
        ("DELETE", ["v1", "machines", id]) => {
            if req.header("x-confirm-delete") != Some(id) {
                return Reply::error(409, "delete_confirmation_required", "confirm it");
            }
            if w.deleting_looks.is_some() {
                let Some(m) = w.machines.get_mut(*id) else { return Reply::error(404, "not_found", "no such sandbox") };
                m["state"] = json!("deleting");
                return op(&mut w, id, "delete");
            }
            if w.machines.remove(*id).is_none() {
                return Reply::error(404, "not_found", "no such sandbox");
            }
            op(&mut w, id, "delete")
        }
        ("POST", ["v1", "machines", id, verb @ ("stop" | "start" | "suspend" | "resume")]) => {
            let Some(m) = w.machines.get_mut(*id) else { return Reply::error(404, "not_found", "no such sandbox") };
            let now = m["state"].as_str().unwrap_or("").to_owned();
            let next = match (*verb, now.as_str()) {
                ("stop", "suspended") if req.body["discardMemory"] != true => return Reply::error(409, "operation_conflict", "resume it first"),
                ("stop", _) => ("stopped", false),
                ("suspend", _) => ("suspended", false),
                ("start", "stopped") | ("resume", "suspended") => ("running", true),
                _ => return Reply::error(409, "operation_conflict", "not allowed"),
            };
            m["state"] = json!(next.0);
            m["runtime"]["ready"] = json!(next.1);
            op(&mut w, id, verb)
        }
        ("GET", ["v1", "operations", id]) => {
            let Some(queued) = w.ops.get(*id).cloned() else { return Reply::error(404, "not_found", "no such operation") };
            let mut done = queued.clone();
            match w.op_end.clone() {
                Some(end) => {
                    done["state"] = end["state"].clone();
                    done["error"] = end["error"].clone();
                }
                None => done["state"] = json!("succeeded"),
            }
            if let Some(m) = w.machines.get(queued["machineId"].as_str().unwrap_or("")) {
                done["machine"] = m.clone();
            }
            Reply::json(200, done)
        }
        ("POST", ["v1", "machines", id, "exec"]) => {
            if !w.machines.contains_key(*id) {
                return Reply::error(404, "not_found", "no such sandbox");
            }
            exec(&mut w, &req.body)
        }
        ("POST", ["v1", "machines", id, "ports"]) => {
            if !w.machines.contains_key(*id) {
                return Reply::error(404, "not_found", "no such sandbox");
            }
            let port = req.body["port"].as_u64().unwrap_or(0);
            let url = format!("https://{port}-new1.instabox.dev");
            let access = w.access_override.clone().unwrap_or_else(|| req.body["access"].as_str().unwrap_or("public").to_owned());
            if access == "public" {
                return Reply::json(201, json!({ "access": "public", "url": url, "port": port }));
            }
            let (status, token) = match (w.published, req.body["rotateToken"] == true) {
                (false, _) => (201, Some(PORT_TOKEN)),
                (true, true) => (200, Some(ROTATED)),
                (true, false) => (200, None),
            };
            if token.is_some() {
                w.publication += 1;
            }
            w.published = true;
            let mut answer = json!({ "id": format!("pp_{}", w.publication), "access": "private", "url": url, "port": port });
            if let Some(token) = token {
                answer["token"] = json!(token);
                answer["tokenUrl"] = json!(format!("{url}/?_token={token}"));
            }
            Reply::json(status, answer)
        }
        _ => Reply::error(404, "not_found", "no such route"),
    }
}

/// What a member's command does in the stand-in: its stdout, stderr and
/// exit code, or `None` when it runs past its time.
fn member(w: &World, inner: &str, stdin: Option<&str>) -> Option<(Vec<u8>, Vec<u8>, i32)> {
    if inner.contains("sleep 999") {
        return None;
    }
    let exit = ["exit 5", "exit 7"].iter().find(|e| inner.contains(*e)).map(|e| e[5..].parse().unwrap()).unwrap_or(0);
    if inner.starts_with("exec < /tmp/pill-stdin-") {
        // `cat` of the staged stdin: its bytes as they are, and a stderr
        // that is not UTF-8 either.
        return Some((w.staged.clone(), b"err \xff\x00 out".to_vec(), exit));
    }
    if let Some(at) = inner.find("print-noise-") {
        let len: usize = inner[at + "print-noise-".len()..].split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap();
        return Some((noise(len), b"noisy".to_vec(), exit));
    }
    Some((format!("ran: {inner}\nstdin: {}", stdin.unwrap_or("")).into_bytes(), b"err out".to_vec(), exit))
}

/// What `report_line` prints for the files `o` and `e` of `tag`: their
/// sizes and first piece in base64, wrapped as `base64` wraps it, the files
/// removed when read whole.
fn report(w: &mut World, tag: &str, x: i32, motd: &str) -> Reply {
    let (o, e) = (format!("/tmp/pill-out-{tag}"), format!("/tmp/pill-err-{tag}"));
    let (out, err) = (w.files.get(&o).cloned().unwrap_or_default(), w.files.get(&e).cloned().unwrap_or_default());
    let wrapped = |bytes: &[u8]| -> String {
        let text = base64::engine::general_purpose::STANDARD.encode(&bytes[..bytes.len().min(EXEC_PIECE)]);
        text.as_bytes().chunks(76).map(|c| String::from_utf8(c.to_vec()).unwrap() + "\n").collect()
    };
    let stdout = format!("{motd}\npill-exec-{tag} {x} {} {}\n{}pill-exec-{tag}-end\n", out.len(), err.len(), wrapped(&out));
    let stderr = format!("\npill-exec-{tag}-err\n{}pill-exec-{tag}-end\n", wrapped(&err));
    if out.len() <= EXEC_PIECE && err.len() <= EXEC_PIECE {
        w.files.remove(&o);
        w.files.remove(&e);
    }
    Reply::json(200, json!({ "exitCode": x, "stdout": stdout, "stderr": stderr, "timedOut": false, "truncated": false }))
}

/// A command run by the stand-in: pill's own housekeeping as instabox.sh
/// would run it, and a member's command as the shell would run its line.
fn exec(w: &mut World, body: &Value) -> Reply {
    // pill's housekeeping comes as `argv: [sh, -c, line]`, a member's
    // command as `cmd`; every one stays out of the history.
    assert_eq!(body["noHistory"], true, "{body}");
    let housekeeping = body["argv"][2].as_str();
    if let Some(line) = housekeeping {
        assert_eq!((body["argv"][0].as_str(), body["argv"][1].as_str(), body.get("cmd")), (Some("sh"), Some("-c"), None), "{body}");
        assert!(!line.contains("&& cd") || line.starts_with("d="), "a member's command run as housekeeping: {line}");
    }
    let cmd = housekeeping.or(body["cmd"].as_str()).unwrap_or("");
    let stdin = body["stdin"].as_str();
    // A login profile that talks: housekeeping finds its marks anyway.
    let motd = "Welcome to instabox";
    let ok = |stdout: String| Reply::json(200, json!({ "exitCode": 0, "stdout": format!("{motd}\n{stdout}"), "stderr": "" }));
    let b64 = base64::engine::general_purpose::STANDARD;
    if let Some(rest) = cmd.strip_prefix("o=/tmp/pill-out-") {
        let tag = rest.split(';').next().unwrap().to_owned();
        if housekeeping.is_some() {
            // A command stopped for running too long: its files read back.
            assert!(cmd.contains("x=124;"), "{cmd}");
            return report(w, &tag, 124, motd);
        }
        let inner = cmd.split_once("|| exit 1; ( ").unwrap().1.split_once(" ) >| \"$o\" 2>| \"$e\"; x=$?; ").unwrap().0;
        assert!(cmd.ends_with("exit $x"), "{cmd}");
        if inner.contains("pill-e2e-unframed") {
            // An answer cut before its frame: the frame's text alone, never the command's output.
            w.files.insert(format!("/tmp/pill-out-{tag}"), b"x".to_vec());
            w.files.insert(format!("/tmp/pill-err-{tag}"), Vec::new());
            return Reply::json(200, json!({ "exitCode": 0, "stdout": format!("{motd}\npill-exec-{tag} 0 1 0\nZmFr"), "stderr": "", "timedOut": false, "truncated": true }));
        }
        let ran = member(w, inner, stdin);
        let (out, err, x) = ran.clone().unwrap_or((b"partial".to_vec(), Vec::new(), 124));
        w.files.insert(format!("/tmp/pill-out-{tag}"), out);
        w.files.insert(format!("/tmp/pill-err-{tag}"), err);
        if ran.is_none() {
            // Killed with its shell: nothing framed, the files left.
            return Reply::json(200, json!({ "exitCode": 124, "timedOut": true, "stdout": "", "stderr": "" }));
        }
        return report(w, &tag, x, motd);
    }
    if cmd == "mkdir -p \"${HOME:-/tmp}/work\"" {
        if w.mkdir_fails {
            return Reply::json(200, json!({ "exitCode": 1, "stdout": "", "stderr": "read-only file system" }));
        }
        return ok(String::new());
    }
    if cmd == "docker exec instabox-android getprop sys.boot_completed" {
        if w.boot_looks > 0 {
            w.boot_looks -= 1;
            return Reply::json(200, json!({ "exitCode": 1, "stdout": "", "stderr": "Error response from daemon: No such container: instabox-android" }));
        }
        return ok("1\n".into());
    }
    if let Some(files) = cmd.strip_prefix("rm -f ") {
        for f in files.split(' ') {
            w.files.remove(f);
        }
        return ok(String::new());
    }
    if cmd.starts_with(&format!("umask 077 && {} >> /tmp/pill-stdin-", pill_sandbox_instabox::B64_DECODE)) {
        if w.stage_fails {
            return Reply::json(200, json!({ "exitCode": 1, "stdout": "", "stderr": "disk full" }));
        }
        w.staged.extend(b64.decode(stdin.unwrap_or("")).unwrap());
        return ok(String::new());
    }
    if let Some(rest) = cmd.strip_prefix("cat \"${HOME:-/tmp}/.pill/ports/") {
        let port = rest.split('"').next().unwrap();
        return ok(w.kept.get(port).cloned().unwrap_or_default());
    }
    if let Some(rest) = cmd.strip_prefix("umask 077 && mkdir -p \"${HOME:-/tmp}/.pill/ports\" && cat >| \"${HOME:-/tmp}/.pill/ports/") {
        let port = rest.split('"').next().unwrap();
        w.kept.insert(port.to_owned(), stdin.unwrap_or("").to_owned());
        return ok(String::new());
    }
    if cmd.contains("tar -C \"$d\" -czf") {
        return ok(if w.tgz.is_empty() { "pill-sync-size:none\n".into() } else { format!("pill-sync-size:{}\n", w.tgz.len()) });
    }
    if let Some(rest) = cmd.strip_prefix("echo pill-sync-begin; tail -c +") {
        // `tail -c +<from> <file> | head -c <len> | base64 && echo pill-sync-end`
        let words: Vec<&str> = rest.split(' ').collect();
        let (from, file, len): (usize, &str, usize) = (words[0].parse().unwrap(), words[1], words[5].parse().unwrap());
        let all = if file.starts_with("/tmp/pill-sync-") { w.tgz.clone() } else { w.files.get(file).cloned().unwrap_or_default() };
        let piece = &all[(from - 1).min(all.len())..(from - 1 + len).min(all.len())];
        // Wrapped at 76 characters, as base64 prints it.
        let text: Vec<String> = b64.encode(piece).as_bytes().chunks(76).map(|c| String::from_utf8(c.to_vec()).unwrap()).collect();
        return ok(format!("pill-sync-begin\n{}\npill-sync-end\n", text.join("\n")));
    }
    Reply::error(500, "internal", &format!("the stand-in does not know this command: {cmd}"))
}

fn instabox() -> (MockApi, Plugin, Shared) {
    let world: Shared = Arc::default();
    let shared = world.clone();
    let mock = MockApi::start(move |req| handle(&shared, req));
    let plugin = Plugin::new(BIN).env("INSTABOX_API_URL", &mock.url).env("PILL_SANDBOX_INSTABOX_POLL_MS", "10").secret("INSTABOX_API_KEY", KEY).never_print_on_failure(PORT_TOKEN).never_print_on_failure(ROTATED);
    (mock, plugin, world)
}

fn with_machine(world: &Shared, id: &str, state: &str) {
    world.lock().unwrap().machines.insert(id.into(), machine(id, state, state == "running"));
}

fn seen(mock: &MockApi, method: &str, path_end: &str) -> Vec<Seen> {
    mock.seen().into_iter().filter(|r| r.method == method && r.path().ends_with(path_end)).collect()
}

/// A ustar entry: `kind` b'0' file, b'5' folder.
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

/// Bytes that do not compress: a packed tree past one piece of `sync`.
fn noise(len: usize) -> Vec<u8> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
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
    let dir = std::env::temp_dir().join(format!("pill-sandbox-instabox-{name}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn describe_answers_v1_7_without_a_key_or_the_network() {
    let out = Plugin::new(BIN).run(&["describe"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let d: Describe = serde_json::from_value(out.json.clone()).unwrap();
    assert_eq!((d.api, d.name.as_str(), d.setup_url.as_deref()), (1, "instabox.sh", Some("https://dashboard.instabox.sh/api-keys")));
    assert_eq!(d.create, ["project", "ttl", "isolated", "size", "vcpu", "ram_gb", "gpu", "os", "endpoint_port"]);
    let r = d.resources.unwrap();
    let sizes: Vec<(&str, u32, u32)> = r.sizes.iter().map(|s| (s.name.as_str(), s.vcpu, s.ram_gb.whole_gib().unwrap())).collect();
    assert_eq!(sizes, [("small", 2, 4), ("default", 4, 8), ("large", 8, 16), ("xlarge", 16, 32)]);
    assert_eq!((r.default_vcpu, r.default_ram_gb), (Some(4), Some(pill_sandbox_sdk::RamGb::gib(8))));
    assert_eq!(r.gpus, ["T4", "RTX4090", "L4", "RTX5090", "A100", "PRO6000", "H100"], "cheapest first");
    // v1.3: its Macs, 12c/24G with the Command Line Tools, leased a day at least.
    assert_eq!(out.json["resources"]["templates"], json!(["t3os", "agent-browser", "universal", "omarchy", "minimal", "android", "t3"]));
    assert_eq!(out.json["fields"]["image"], true);
    assert_eq!(out.json["resources"]["macos"], json!({ "min_lease_hours": 24, "vcpu": 12, "ram_gb": 24 }));
    // v1.6: Windows in sizes of its own, and Android.
    let windows = json!([{ "name": "default", "vcpu": 4, "ram_gb": 8 }, { "name": "large", "vcpu": 8, "ram_gb": 16 }, { "name": "xlarge", "vcpu": 16, "ram_gb": 32 }]);
    assert_eq!(out.json["resources"]["windows"], json!({ "sizes": windows, "default_vcpu": 4, "default_ram_gb": 8, "license_surcharge": true }));
    assert_eq!(out.json["resources"]["android"], json!({ "default_vcpu": 4, "default_ram_gb": 8, "template": "android" }));
    // A v1 hub refuses any `fields` key it does not know.
    let fields: Vec<&String> = out.json["fields"].as_object().unwrap().keys().collect();
    assert_eq!(fields, ["active_count", "age", "image", "live_sandboxes", "owning_thread", "resources", "stop_action", "warm_bases"]);
    assert_eq!(out.json["capabilities"], json!({ "endpoint": true, "resume": true, "screen": true, "screen_stream": true, "screen_vnc": true, "daemon": true }));
}

#[test]
fn a_full_lifecycle_over_async_operations() {
    let (mock, plugin, world) = instabox();
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_1", "--project", "prj_1"]);
    assert_eq!((out.code, out.json["state"].as_str(), out.json["image"].as_str()), (0, Some("running"), Some("agent-browser")), "{}", out.stdout);
    let id = out.json["id"].as_str().unwrap().to_owned();
    let create = &seen(&mock, "POST", "/v1/machines")[0];
    let key = create.header("idempotency-key").unwrap();
    assert!(!key.is_empty() && key.len() <= 200 && key.bytes().all(|b| (0x21..=0x7e).contains(&b)), "{key}");
    assert_eq!(create.header("x-api-key"), Some(KEY));
    assert_eq!(create.body["metadata"], json!({ "pill": "1", "pill.thread": "thr_1", "pill.project": "prj_1" }));
    assert!(create.body.get("vcpus").is_none() && create.body.get("templateId").is_none(), "{}", create.body);
    assert!(seen(&mock, "GET", "/v1/operations/op_2").iter().any(|r| r.query().starts_with("wait=")), "{:?}", mock.seen());
    let mkdir = seen(&mock, "POST", "/exec").pop().unwrap();
    assert_eq!((mkdir.body["argv"].clone(), mkdir.body["noHistory"].as_bool()), (json!(["sh", "-c", r#"mkdir -p "${HOME:-/tmp}/work""#]), Some(true)));

    assert_eq!(plugin.run(&["status", "--", &id]).json, json!({ "id": id, "state": "running" }));

    // exec: output and exit code passed through, the command quoted whole.
    let ran = plugin.run(&["exec", "--", &id, "sh", "-c", "echo 'hi there'; exit 7"]);
    assert_eq!(ran.code, 7);
    assert!(ran.stdout.contains(r#"cd "${HOME:-/tmp}/work" && sh -c 'echo '\''hi there'\''; exit 7'"#), "{}", ran.stdout);
    assert!(seen(&mock, "POST", "/exec").pop().unwrap().body["cmd"].is_string(), "a member's command goes through the login shell");
    assert_eq!(ran.stderr, "err out");
    let small = plugin.run_with(&["exec", "--", &id, "cat"], Some(b"line one\n"), &[]);
    assert!(small.stdout.ends_with("stdin: line one\n"), "{}", small.stdout);
    // stdin past 1 MiB, or not text: staged in base64 pieces first.
    let mut big = noise(1_300_000);
    big[0] = 0xff;
    let staged = plugin.run_with(&["exec", "--", &id, "cat"], Some(&big), &[]);
    assert_eq!(world.lock().unwrap().staged, big);
    // Its output comes back byte for byte, cut at 1 MiB as instabox.sh cuts it.
    assert_eq!(staged.code, 0, "{}", staged.stderr);
    assert!(staged.raw_stdout == big[..OUTPUT_MOST], "{} bytes back", staged.raw_stdout.len());
    assert!(staged.stderr.starts_with("err \u{FFFD}\0 out") && staged.stderr.contains("cut at instabox.sh's 1 MiB limit"), "{}", staged.stderr);
    let pieces = seen(&mock, "POST", "/exec").iter().filter(|r| r.body["argv"][2].as_str().is_some_and(|l| l.starts_with(&format!("umask 077 && {} >> /tmp/pill-stdin-", pill_sandbox_instabox::B64_DECODE)))).count();
    assert_eq!(pieces, 3);
    // The member's command is the login shell's, its stdin opened then removed.
    let last = seen(&mock, "POST", "/exec").into_iter().rev().find(|r| r.body["cmd"].is_string()).unwrap();
    assert!(last.body["cmd"].as_str().unwrap().contains("|| exit 1; ( exec < /tmp/pill-stdin-"), "{}", last.body);
    assert!(world.lock().unwrap().files.is_empty(), "output files left behind");
    // Stopped for running too long: what it wrote is read back from its files.
    let timed_out = plugin.run(&["exec", "--", &id, "sleep", "999"]);
    assert_eq!((timed_out.code, timed_out.stdout.as_str()), (124, "partial"));
    assert!(timed_out.stderr.contains("ran past"), "{}", timed_out.stderr);
    assert!(world.lock().unwrap().files.is_empty(), "output files left behind");

    // sync: no work folder is nothing; a tree past one piece arrives whole.
    let to = scratch("sync");
    assert_eq!(plugin.run(&["sync", "--to", to.to_str().unwrap(), "--", &id]).json, json!({ "bytes": 0, "files": 0, "skipped": 0 }));
    let data = noise(900_000);
    world.lock().unwrap().tgz = packed(|t| {
        entry(t, "./src/", b'5', b"");
        entry(t, "./src/main.rs", b'0', b"fn main() {}\n");
        entry(t, "./blob.bin", b'0', &data);
    });
    let synced = plugin.run(&["sync", "--to", to.to_str().unwrap(), "--", &id]);
    assert_eq!((synced.code, synced.json["files"].as_u64()), (0, Some(2)), "{}", synced.stdout);
    assert_eq!(std::fs::read_to_string(to.join("src/main.rs")).unwrap(), "fn main() {}\n");
    assert_eq!(std::fs::read(to.join("blob.bin")).unwrap(), data);
    let reads = seen(&mock, "POST", "/exec").iter().filter(|r| r.body["argv"][2].as_str().is_some_and(|l| l.starts_with("echo pill-sync-begin; tail -c +") && l.contains(" /tmp/pill-sync-"))).count();
    assert_eq!(reads, 2);
    // The packed file is removed once read.
    assert!(seen(&mock, "POST", "/exec").last().unwrap().body["argv"][2].as_str().unwrap().starts_with("rm -f /tmp/pill-sync-"));

    // stop, resume (a stopped one starts), pause, resume (a paused one resumes).
    assert_eq!(plugin.run(&["stop", "--", &id]).json, json!({ "id": id, "state": "stopped" }));
    assert_eq!(plugin.run(&["status", "--", &id]).json["state"], "stopped");
    assert_eq!(plugin.run(&["resume", "--", &id]).json, json!({ "id": id, "state": "running" }));
    assert_eq!(seen(&mock, "POST", "/start").len(), 1);
    world.lock().unwrap().machines.get_mut(&id).unwrap()["state"] = json!("suspended");
    assert_eq!(plugin.run(&["resume", "--", &id]).json["state"], "running");
    assert_eq!(seen(&mock, "POST", "/resume").len(), 1);
    assert_eq!(plugin.run(&["resume", "--", &id]).json["state"], "running", "running is running");
    assert_eq!(seen(&mock, "POST", "/resume").len() + seen(&mock, "POST", "/start").len(), 2);
    // A paused sandbox is stopped with its memory dropped.
    world.lock().unwrap().machines.get_mut(&id).unwrap()["state"] = json!("suspended");
    assert_eq!(plugin.run(&["kill", "--", &id]).json["state"], "stopped");
    assert_eq!(seen(&mock, "POST", "/stop").last().unwrap().body, json!({ "discardMemory": true, "now": true }));
    // Every stop says `now` (a Mac inside its lease stops at once; nothing to Linux).
    assert!(seen(&mock, "POST", "/stop").iter().all(|r| r.body["now"] == true), "{:?}", seen(&mock, "POST", "/stop"));

    // destroy, confirmed by its id; again, already gone.
    assert_eq!(plugin.run(&["destroy", "--", &id]).json, json!({ "id": id, "state": "destroyed" }));
    let delete = seen(&mock, "DELETE", &id).pop().unwrap();
    assert_eq!(delete.header("x-confirm-delete"), Some(id.as_str()));
    assert_eq!(delete.query(), "now=true", "a Mac inside its lease is freed at once; nothing to Linux");
    assert!(delete.header("idempotency-key").is_some());
    assert_eq!(plugin.run(&["destroy", "--", &id]).json["state"], "destroyed");
    assert_eq!(plugin.run(&["kill", "--", &id]).json["state"], "stopped", "kill takes gone as stopped");
    assert_eq!(plugin.run(&["stop", "--", &id]).error_code(), Some("not_found"));
    // Every change went with an Idempotency-Key.
    for r in mock.seen().iter().filter(|r| r.method == "DELETE" || (r.method == "POST" && !r.path().ends_with("/exec") && !r.path().ends_with("/ports"))) {
        assert!(r.header("idempotency-key").is_some(), "{} {}", r.method, r.target);
    }
}

#[test]
fn create_asks_the_size_gpu_and_isolation_it_was_given() {
    let (mock, plugin, _world) = instabox();
    let made = |args: &[&str]| {
        let mut all = vec!["create", "--image", "default", "--thread", "thr_s"];
        all.extend_from_slice(args);
        let out = plugin.run(&all);
        assert_eq!(out.code, 0, "{args:?}: {}", out.stdout);
        (seen(&mock, "POST", "/v1/machines").pop().unwrap().body, out.json)
    };
    let (body, out) = made(&["--size", "large"]);
    assert_eq!((body["vcpus"].clone(), body["memMiB"].clone(), out["image"].clone()), (json!(8), json!(16384), json!("agent-browser")));
    let (body, out) = made(&["--vcpu", "2", "--ram-gb", "4"]);
    assert_eq!((body["vcpus"].clone(), body["memMiB"].clone(), out["image"].clone()), (json!(2), json!(4096), json!("agent-browser")));
    let (body, out) = made(&["--gpu", "L4", "--ttl", "7200", "--isolated"]);
    assert_eq!((body["gpu"].clone(), body["archiveSeconds"].clone(), body["vault"].clone(), body["secrets"].clone()), (json!("l4"), json!(7200), json!(false), json!([])));
    assert!(out.get("image").is_none(), "{out}");
    assert!(body.get("vcpus").is_none() && body.get("memMiB").is_none(), "the GPU type is its size: {body}");
    mock.forget();
    for (args, code) in [
        (vec!["--gpu", "L4", "--size", "large"], "invalid_input"),
        (vec!["--gpu", "L4", "--size", "default"], "invalid_input"),
        (vec!["--gpu", "L4", "--vcpu", "2"], "invalid_input"),
        (vec!["--gpu", "L4", "--ram-gb", "4"], "invalid_input"),
        (vec!["--size", "medium"], "invalid_input"),
        (vec!["--gpu", "a10g"], "invalid_input"),
        (vec!["--vcpu", "0"], "invalid_input"),
        (vec!["--ram-gb", "64"], "invalid_input"),
        (vec!["--size", "small", "--vcpu", "2"], "invalid_input"),
        (vec!["--from", "base"], "bad_args"),
        (vec!["--inbound", "closed"], "bad_args"),
        (vec!["--ttl", "soon"], "bad_args"),
    ] {
        let mut all = vec!["create", "--image", "default", "--thread", "thr_s"];
        all.extend_from_slice(&args);
        let out = plugin.run(&all);
        assert_eq!((out.code, out.error_code()), (2, Some(code)), "{args:?}: {}", out.stdout);
    }
    let long = "t".repeat(513);
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", &long]).error_code(), Some("invalid_input"));
    assert!(mock.seen().is_empty(), "{:?}", mock.seen());
}

/// `create --os macos`: the `macos` template, its Mac lease accepted, no
/// size of its own, `pill.os` in its metadata; never sized, never with a
/// GPU, and an `--os` it does not know refused before anything is sent.
/// `--os linux` is the create it always was.
#[test]
fn a_macos_create_takes_a_whole_mac_and_its_lease() {
    let (mock, plugin, _world) = instabox();
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_m", "--project", "prj_1", "--ttl", "7200", "--isolated", "--os", "macos"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert_eq!(out.json["image"], "macos", "{}", out.json);
    let body = seen(&mock, "POST", "/v1/machines").pop().unwrap().body;
    assert_eq!((body["templateId"].clone(), body["acceptMinimumLease"].clone()), (json!("macos"), json!(true)), "{body}");
    for none in ["vcpus", "memMiB", "persistentDiskGiB", "autoSuspendAfterSeconds", "gpu"] {
        assert!(body.get(none).is_none(), "{none}: {body}");
    }
    assert_eq!(body["metadata"], json!({ "pill": "1", "pill.thread": "thr_m", "pill.project": "prj_1", "pill.os": "macos" }));
    assert_eq!((body["archiveSeconds"].clone(), body["vault"].clone()), (json!(7200), json!(false)));
    // `linux`: as it always was, nothing of a Mac.
    let out = plugin.run(&["create", "--image", "default", "--thread", "thr_l", "--os", "linux"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let linux = seen(&mock, "POST", "/v1/machines").pop().unwrap().body;
    assert!(linux.get("templateId").is_none() && linux.get("acceptMinimumLease").is_none() && linux["metadata"].get("pill.os").is_none(), "{linux}");
    mock.forget();
    for args in [&["--os", "solaris"][..], &["--os", "macos", "--gpu", "L4"], &["--os", "macos", "--size", "large"], &["--os", "macos", "--vcpu", "4"], &["--os", "macos", "--ram-gb", "8"], &["--os", "MacOS"]] {
        let mut all = vec!["create", "--image", "default", "--thread", "thr_m"];
        all.extend_from_slice(args);
        let out = plugin.run(&all);
        assert_eq!((out.code, out.error_code()), (2, Some("invalid_input")), "{args:?}: {}", out.stdout);
    }
    assert!(mock.seen().is_empty(), "refused before anything is sent: {:?}", mock.seen());
}

/// `create --os windows`: the `windows` template in one of its own sizes,
/// its work folder made as any other's (Git Bash runs the same lines).
#[test]
fn a_windows_create_takes_its_template_and_one_of_its_sizes() {
    let (mock, plugin, world) = instabox();
    let create = |args: &[&str]| {
        let mut all = vec!["create", "--image", "default", "--thread", "thr_w", "--os", "windows"];
        all.extend_from_slice(args);
        plugin.run(&all)
    };
    let out = create(&["--size", "large"]);
    assert_eq!((out.code, out.json["state"].as_str(), out.json["image"].as_str()), (0, Some("running"), Some("windows")), "{}", out.stdout);
    let body = seen(&mock, "POST", "/v1/machines").pop().unwrap().body;
    assert_eq!((&body["templateId"], &body["vcpus"], &body["memMiB"]), (&json!("windows"), &json!(8), &json!(16384)), "{body}");
    assert_eq!(body["metadata"], json!({ "pill": "1", "pill.thread": "thr_w", "pill.os": "windows" }));
    assert!(body.get("acceptMinimumLease").is_none(), "{body}");
    let mkdir = seen(&mock, "POST", "/exec").pop().unwrap();
    assert_eq!(mkdir.body["argv"], json!(["sh", "-c", r#"mkdir -p "${HOME:-/tmp}/work""#]), "where `exec` and `sync` look");
    // One asked no size says none: instabox.sh's default is 4c/8G.
    assert_eq!(create(&[]).code, 0);
    assert!(seen(&mock, "POST", "/v1/machines").pop().unwrap().body.get("vcpus").is_none());
    mock.forget();
    for args in [&["--size", "small"][..], &["--vcpu", "6", "--ram-gb", "12"], &["--vcpu", "8", "--ram-gb", "8"], &["--gpu", "L4"]] {
        let out = create(args);
        assert_eq!((out.code, out.error_code()), (2, Some("invalid_input")), "{args:?}: {}", out.stdout);
    }
    assert!(mock.seen().is_empty(), "refused before anything is sent: {:?}", mock.seen());
    // The workspace's Windows vCPUs all in use: as a full plan, so the next provider is tried.
    mock.always(Reply::error(403, "template_limit", "running Windows machines would pass the limit of 16 vCPUs"));
    assert_eq!(create(&[]).error_code(), Some("capacity_exhausted"));
    mock.clear();
    drop(world);
}

/// `create --os android`: ready once its phone has booted; `starting`, never
/// `running`, when that is not in the time it has.
#[test]
fn an_android_create_waits_for_its_phone() {
    let (mock, plugin, world) = instabox();
    world.lock().unwrap().boot_looks = 3;
    let args = ["create", "--image", "default", "--thread", "thr_a", "--os", "android"];
    let out = plugin.run(&args);
    assert_eq!((out.code, out.json["state"].as_str(), out.json["image"].as_str()), (0, Some("running"), Some("android")), "{}", out.stdout);
    let body = seen(&mock, "POST", "/v1/machines").pop().unwrap().body;
    assert_eq!((&body["templateId"], &body["metadata"]["pill.os"], body.get("vcpus")), (&json!("android"), &json!("android"), None), "{body}");
    let looks = seen(&mock, "POST", "/exec").iter().filter(|r| r.body["argv"][2].as_str().is_some_and(|l| l.contains("sys.boot_completed"))).count();
    assert_eq!(looks, 4, "until it has booted");
    world.lock().unwrap().boot_looks = u32::MAX;
    let slow = plugin.clone().env("PILL_SANDBOX_INSTABOX_CREATE_WAIT_MS", "6500");
    let out = slow.run(&args);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("starting")), "{}", out.stdout);
    assert!(seen(&mock, "DELETE", "").is_empty() && out.json["id"].is_string(), "kept, and named");
}

/// `create --image <template>`: sent as `templateId` and kept in the
/// sandbox's metadata, said back as it was asked; `INSTABOX_TEMPLATE` is
/// the one a sandbox asked none starts from. Neither ever reaches a GPU
/// sandbox or a Mac, and nothing that is no template is dropped in silence.
#[test]
fn a_create_starts_from_the_template_it_names() {
    let (mock, plugin, world) = instabox();
    let create = |plugin: &Plugin, args: &[&str]| {
        let mut all = vec!["create", "--thread", "thr_t"];
        all.extend_from_slice(args);
        plugin.run(&all)
    };
    let made = |plugin: &Plugin, args: &[&str]| {
        let out = create(plugin, args);
        assert_eq!(out.code, 0, "{args:?}: {}", out.stdout);
        (seen(&mock, "POST", "/v1/machines").pop().unwrap().body, out.json)
    };
    let from_env = plugin.clone().env("INSTABOX_TEMPLATE", " t3os ");
    for (plugin, image, template) in [(&plugin, "t3os", "t3os"), (&plugin, "T3OS", "t3os"), (&plugin, "t3os@v1", "t3os@v1"), (&from_env, "default", "t3os"), (&from_env, "minimal", "minimal")] {
        let (body, out) = made(plugin, &["--image", image]);
        assert_eq!((body["templateId"].as_str(), body["metadata"]["pill.template"].as_str(), out["image"].as_str()), (Some(template), Some(template), Some(template)), "{image}: {body}");
    }
    // None: instabox.sh's own, and no `templateId` said.
    for plugin in [plugin.clone(), plugin.clone().env("INSTABOX_TEMPLATE", "  ")] {
        let (body, out) = made(&plugin, &["--image", "default"]);
        assert!(body.get("templateId").is_none() && body["metadata"].get("pill.template").is_none(), "{body}");
        assert_eq!(out["image"], "agent-browser");
    }
    // A size's name is a size, said back as asked; the environment's template beside it.
    let (body, out) = made(&from_env, &["--image", "large"]);
    assert_eq!((body["vcpus"].clone(), body["templateId"].clone(), out["image"].clone()), (json!(8), json!("t3os"), json!("large")));
    // A GPU sandbox and a Mac have templates of their own.
    let (body, out) = made(&from_env, &["--image", "default", "--gpu", "L4"]);
    assert!(body.get("templateId").is_none() && body["metadata"].get("pill.template").is_none() && out.get("image").is_none(), "{body} {out}");
    let (body, _) = made(&from_env, &["--image", "macos", "--os", "macos"]);
    assert_eq!((body["templateId"].as_str(), body["metadata"].get("pill.template")), (Some("macos"), None), "{body}");
    mock.forget();
    for args in [
        &["--image", "macos"][..],
        &["--image", "MacOS@15"],
        &["--image", "windows"],
        &["--image", "gpu"],
        &["--image", "gpu-l4@v1"],
        &["--image", "ubuntu:24.04"],
        &["--image", "t3os", "--gpu", "L4"],
        &["--image", "large", "--gpu", "L4"],
        &["--image", "t3os", "--os", "macos"],
    ] {
        let out = create(&plugin, args);
        assert_eq!((out.code, out.error_code()), (2, Some("invalid_input")), "{args:?}: {}", out.stdout);
    }
    assert!(mock.seen().is_empty(), "refused before anything is sent: {:?}", mock.seen());
    // One the account does not have: another provider may. Any other wrong request is as it was.
    for (args, said, code) in [
        (&["--image", "pill-rust"][..], "unknown template pill-rust; your plan can create from t3os, minimal", "unsupported"),
        (&["--image", "default"], "unknown template", "bad_request"),
        (&["--image", "t3os"], "name is taken", "bad_request"),
    ] {
        mock.always(Reply::error(400, "bad_request", said));
        let out = create(&plugin, args);
        assert_eq!(out.error_code() == Some("unsupported"), code == "unsupported", "{args:?}: {}", out.stdout);
        assert!(out.json["error"]["message"].as_str().unwrap().contains(said), "{}", out.stdout);
    }
    mock.clear();
    // One its plan does not offer: `unsupported` and named, never the
    // account out of credit, and only where a template was asked.
    for (refusal, said) in [
        ("template_not_allowed", "not on the free plan"),
        ("template_limit", "not on the free plan"),
        ("template_job_only", "not on the free plan"),
        ("spec_not_allowed", "this template needs a larger plan"),
    ] {
        mock.always(Reply::error(403, refusal, said));
        for (args, unsupported) in [(&["--image", "universal"][..], true), (&["--image", "default"], false), (&["--image", "default", "--gpu", "L4"], false)] {
            let out = create(&plugin, args);
            assert_eq!(out.error_code() == Some("unsupported"), unsupported, "{refusal} {args:?}: {}", out.stdout);
            assert_eq!(out.json["error"]["message"].as_str().unwrap().contains("`universal`"), unsupported, "{refusal}: {}", out.stdout);
        }
    }
    // A size past its plan, beside a template: still another provider's to
    // try, in instabox.sh's own words, never said to be the template's doing.
    mock.always(Reply::error(403, "spec_not_allowed", "8 vCPUs and 16 GiB are past the free plan's 2 vCPUs and 4 GiB"));
    for (args, unsupported) in [(&["--image", "universal"][..], true), (&["--image", "default"], false)] {
        let out = create(&plugin, args);
        assert_eq!(out.error_code() == Some("unsupported"), unsupported, "{args:?}: {}", out.stdout);
        let message = out.json["error"]["message"].as_str().unwrap();
        assert!(message.contains("8 vCPUs and 16 GiB are past the free plan's"), "{args:?}: {message}");
        assert!(!message.contains("`universal`") && !message.contains("--image"), "{args:?}: {message}");
    }
    mock.clear();
    // A version asked is held to the one it was given; none asked, none said.
    for (asked, said) in [("t3os@v1", "t3os@v7"), ("t3os@v7", "t3os@v7"), ("t3os", "t3os")] {
        world.lock().unwrap().template = Some(json!({ "id": "t3os", "version": "v7", "digest": "sha256:0" }));
        let (_, out) = made(&plugin, &["--image", asked]);
        assert_eq!(out["image"], said, "{asked}");
    }
    let (_, out) = made(&plugin, &["--image", "LARGE"]);
    assert_eq!(out["image"], "large");
    world.lock().unwrap().template = None;
    // Listed by the template instabox.sh says it has.
    let mut listed = machine("m_t3", "running", true);
    listed["template"] = json!({ "id": "t3os", "version": "v1", "digest": "sha256:0" });
    let mut all = world.lock().unwrap();
    all.machines.clear();
    all.machines.insert("m_t3".into(), listed);
    drop(all);
    assert_eq!(plugin.run(&["list"]).json["sandboxes"][0]["image"], "t3os");
}

/// instabox.sh's macOS refusals, each as pill reads it: a plan with no
/// Macs `payment_required`; no Mac free `capacity_exhausted` (the next
/// provider is tried); a lease not accepted `unsupported` (passed over for
/// the job, never counted failing). Its message kept.
#[test]
fn macos_refusals_are_read_as_pill_reads_them() {
    let (mock, plugin, _world) = instabox();
    for (status, code, said, as_pill) in [
        (403, "template_not_allowed", "org x is on the free plan: template macos is not on it (Pro or higher)", "payment_required"),
        (503, "no_capacity", "no Mac is free right now", "capacity_exhausted"),
        (400, "minimum_lease_required", "a macOS sandbox leases a whole Mac for 24 hours: send acceptMinimumLease", "unsupported"),
        (402, "spend_limit_reached", "the org's spend limit is reached", "payment_required"),
    ] {
        mock.always(Reply::error(status, code, said));
        let out = plugin.run(&["create", "--image", "default", "--thread", "t", "--os", "macos"]);
        assert_eq!((out.code, out.error_code()), (1, Some(as_pill)), "{code}: {}", out.stdout);
        assert!(out.json["error"]["message"].as_str().unwrap().contains(said), "{code}: {}", out.stdout);
    }
    mock.clear();
}

#[test]
fn a_create_that_fails_is_told_and_cleaned_up() {
    let (mock, plugin, world) = instabox();
    // No host has room: `capacity_exhausted`, so pill tries the next provider.
    world.lock().unwrap().op_end = Some(json!({ "state": "failed", "error": { "code": "no_capacity", "message": "no host has room" } }));
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.error_code()), (1, Some("capacity_exhausted")), "{}", out.stdout);
    assert!(seen(&mock, "DELETE", "/v1/machines/m_new1").iter().all(|d| d.header("x-confirm-delete") == Some("m_new1")));
    world.lock().unwrap().op_end = Some(json!({ "state": "failed", "error": { "code": "internal", "message": "boot failed" } }));
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("create_failed"));
    assert!(out.json["error"]["message"].as_str().unwrap().contains("boot failed"));
    // A sandbox that ends up in error is removed, not left running up a bill.
    world.lock().unwrap().op_end = None;
    world.lock().unwrap().made_state = Some("error".into());
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("create_failed"));
    let id = out.json["error"]["message"].as_str().unwrap().split_whitespace().find(|w| w.starts_with("m_new")).unwrap().to_owned();
    assert!(!world.lock().unwrap().machines.contains_key(&id), "{id} was left behind");
    // A refusal at once: 503 no_capacity is `capacity_exhausted` too.
    mock.always(Reply::error(503, "no_capacity", "no room"));
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "t"]).error_code(), Some("capacity_exhausted"));
    mock.clear();
}

#[test]
fn a_lost_create_answer_is_asked_again_with_the_same_key() {
    let world: Shared = Arc::default();
    let (shared, tries) = (world.clone(), Arc::new(Mutex::new(0)));
    let counted = tries.clone();
    let mock = MockApi::start(move |req| {
        if req.method == "POST" && req.path() == "/v1/machines" {
            let mut n = counted.lock().unwrap();
            *n += 1;
            if *n == 1 {
                return Reply::raw(502, "bad gateway");
            }
        }
        handle(&shared, req)
    });
    let plugin = Plugin::new(BIN).env("INSTABOX_API_URL", &mock.url).env("PILL_SANDBOX_INSTABOX_POLL_MS", "10").secret("INSTABOX_API_KEY", KEY);
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let keys: Vec<String> = seen(&mock, "POST", "/v1/machines").iter().map(|r| r.header("idempotency-key").unwrap().to_owned()).collect();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0], keys[1], "the same key, so one sandbox");
}

#[test]
fn endpoint_answers_a_clean_url_and_its_token_as_a_header() {
    let (mock, plugin, world) = instabox();
    with_machine(&world, "m_1", "running");
    let out = plugin.run(&["endpoint", "--port", "9487", "--", "m_1"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "url": "https://9487-new1.instabox.dev", "port": 9487, "public": false, "headers": { "Authorization": format!("Bearer {PORT_TOKEN}") } }));
    assert!(!out.stdout.contains("_token="), "the key never rides in the URL");
    assert_eq!(seen(&mock, "POST", "/ports")[0].body, json!({ "port": 9487, "access": "private" }));
    // The token is kept in the sandbox (its owner's alone), with its publication.
    let keep = seen(&mock, "POST", "/exec").pop().unwrap();
    assert!(keep.body["argv"][2].as_str().unwrap().starts_with("umask 077 && mkdir -p "), "{}", keep.body);
    assert_eq!(world.lock().unwrap().kept.get("9487").map(String::as_str), Some(format!("pill-port pp_1 {PORT_TOKEN}\n").as_str()));
    // Published before, its token is not given again: the kept one is
    // answered, never rotated (which would refuse the token pill holds and
    // cut the WebSocket it dialed with it).
    let again = plugin.run(&["endpoint", "--", "m_1", "--port", "9487"]);
    assert_eq!((again.json["url"].clone(), again.json["headers"]["Authorization"].clone()), (json!("https://9487-new1.instabox.dev"), json!(format!("Bearer {PORT_TOKEN}"))));
    assert!(seen(&mock, "POST", "/ports").iter().all(|r| r.body.get("rotateToken").is_none()), "rotated");
    // No token kept (or one of another publication): rotated, and the new one kept.
    world.lock().unwrap().kept.clear();
    let rotated = plugin.run(&["endpoint", "--", "m_1", "--port", "9487"]);
    assert_eq!(rotated.json["headers"]["Authorization"], json!(format!("Bearer {ROTATED}")));
    assert_eq!(seen(&mock, "POST", "/ports").last().unwrap().body, json!({ "port": 9487, "access": "private", "rotateToken": true }));
    assert_eq!(world.lock().unwrap().kept.get("9487").map(String::as_str), Some(format!("pill-port pp_2 {ROTATED}\n").as_str()));
    world.lock().unwrap().kept.insert("9487".into(), format!("pill-port pp_1 {PORT_TOKEN}\n"));
    let stale = plugin.run(&["endpoint", "--", "m_1", "--port", "9487"]);
    assert_eq!(stale.json["headers"]["Authorization"], json!(format!("Bearer {ROTATED}")), "a token of an old publication is never answered");
    // Asked public: no token, no headers.
    let public = plugin.run(&["endpoint", "--port", "3000", "--public", "--", "m_1"]);
    assert_eq!(public.json, json!({ "url": "https://3000-new1.instabox.dev", "port": 3000, "public": true }));
    // A port asked private that is not: `not_private`, and no URL.
    world.lock().unwrap().access_override = Some("public".into());
    let open = plugin.run(&["endpoint", "--port", "9487", "--", "m_1"]);
    assert_eq!((open.code, open.error_code()), (1, Some("not_private")));
    assert!(!open.stdout.contains("https://9487"), "{}", open.stdout);
    world.lock().unwrap().access_override = None;
    mock.forget();
    for bad in ["0", "65536", "http", "5901", "6768"] {
        let out = plugin.run(&["endpoint", "--port", bad, "--", "m_1"]);
        assert_eq!((out.code, out.error_code()), (2, Some("invalid_input")), "{bad}");
    }
    assert!(mock.seen().is_empty(), "reserved ports are refused before anything is asked");
}

#[test]
fn a_port_token_is_scrubbed_from_every_failure() {
    let world: Shared = Arc::default();
    with_machine(&world, "m_1", "running");
    let shared = world.clone();
    // A publish that hands the token back with a URL pill cannot use, and
    // an API whose errors repeat a token.
    let mock = MockApi::start(move |req| match req.path() {
        "/v1/machines/m_1/ports" => Reply::json(201, json!({ "access": "private", "url": "ftp://x", "token": PORT_TOKEN, "tokenUrl": format!("ftp://x/?_token={PORT_TOKEN}") })),
        "/v1/machines/m_2/ports" => Reply::error(500, "internal", &format!("failed at https://9487-m2.instabox.dev/?_token={ROTATED} with ibp_another_token_99")),
        _ => handle(&shared, req),
    });
    let plugin = Plugin::new(BIN).env("INSTABOX_API_URL", &mock.url).secret("INSTABOX_API_KEY", KEY).never_print_on_failure(PORT_TOKEN).never_print_on_failure(ROTATED).never_print_on_failure("ibp_another_token_99");
    let out = plugin.run(&["endpoint", "--port", "9487", "--", "m_1"]);
    assert_eq!(out.error_code(), Some("bad_answer"), "{}", out.stdout);
    let out = plugin.run(&["endpoint", "--port", "9487", "--", "m_2"]);
    assert_eq!(out.code, 1);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("[redacted]"), "{}", out.stdout);
}

#[test]
fn resume_fails_cleanly() {
    let (mock, plugin, world) = instabox();
    with_machine(&world, "m_s", "stopped");
    world.lock().unwrap().op_end = Some(json!({ "state": "failed", "error": { "code": "internal", "message": "disk lost" } }));
    let out = plugin.run(&["resume", "--", "m_s"]);
    assert_eq!(out.error_code(), Some("resume_failed"), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("disk lost"));
    world.lock().unwrap().op_end = None;
    assert_eq!(plugin.run(&["resume", "--", "m_gone"]).error_code(), Some("not_found"));
    with_machine(&world, "m_e", "error");
    assert_eq!(plugin.run(&["resume", "--", "m_e"]).error_code(), Some("resume_failed"));
    // Waking past its time: `starting`, and pill asks `status` after.
    with_machine(&world, "m_w", "resuming");
    let out = plugin.run_with(&["resume", "--", "m_w"], None, &[("PILL_SANDBOX_TIMEOUT_S", "5")]);
    assert_eq!(out.json, json!({ "id": "m_w", "state": "starting" }));
    assert!(seen(&mock, "POST", "/m_w/resume").is_empty() && seen(&mock, "POST", "/m_w/start").is_empty());
}

#[test]
fn list_and_count_are_pill_s_active_sandboxes_page_by_page() {
    let (mock, plugin, world) = instabox();
    for (id, state) in [("m_a", "running"), ("m_b", "stopped"), ("m_c", "creating"), ("m_d", "suspended")] {
        with_machine(&world, id, state);
    }
    // Not pill's: a server that ignored `metadata=pill:1` still never shows it.
    let mut theirs = machine("m_e", "running", true);
    theirs["metadata"] = json!({ "team": "x" });
    world.lock().unwrap().machines.insert("m_e".into(), theirs);
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 2 }));
    let first = plugin.run(&["list"]);
    assert_eq!(first.json["next"], "p2");
    let item = &first.json["sandboxes"][0];
    assert_eq!((item["id"].as_str(), item["thread"].as_str(), item["project"].as_str(), item["vcpu"].as_u64(), item["mem_gb"].as_u64()), (Some("m_a"), Some("thr_1"), Some("prj_1"), Some(4), Some(8)));
    assert!(item["up_s"].as_i64().unwrap() >= 0);
    let second = plugin.run(&["list", "--cursor", "p2", "--project", "prj_1"]);
    assert_eq!((second.json["sandboxes"].as_array().unwrap().len(), second.json["next"].clone()), (1, Value::Null));
    let asked = seen(&mock, "GET", "/v1/machines").pop().unwrap();
    assert!(asked.query().contains("metadata=pill%3A1") && asked.query().contains("metadata=pill.project%3Aprj_1") && asked.query().contains("cursor=p2"), "{}", asked.query());
}

#[test]
fn keys_and_addresses() {
    let (mock, _plugin, world) = instabox();
    with_machine(&world, "m_1", "running");
    // pill's own name for the key works too.
    let pill = Plugin::new(BIN).env("INSTABOX_API_URL", &mock.url).secret("PILL_SANDBOX_CREDENTIAL", KEY);
    assert_eq!(pill.run(&["status", "--", "m_1"]).json["state"], "running");
    assert_eq!(seen(&mock, "GET", "/m_1").pop().unwrap().header("x-api-key"), Some(KEY));
    let none = Plugin::new(BIN).env("INSTABOX_API_URL", &mock.url).run(&["status", "--", "m_1"]);
    assert_eq!((none.code, none.error_code()), (1, Some("no_credential")));
    mock.forget();
    let clear = Plugin::new(BIN).env("INSTABOX_API_URL", "http://api.instabox.example").secret("INSTABOX_API_KEY", KEY).run(&["status", "--", "m_1"]);
    assert_eq!(clear.error_code(), Some("internal"), "{}", clear.stdout);
    let warm = Plugin::new(BIN).run(&["warm", "list"]);
    assert_eq!((warm.code, warm.error_code()), (3, Some("unsupported")));
    let unknown = Plugin::new(BIN).run(&["zap"]);
    assert_eq!((unknown.code, unknown.error_code()), (2, Some("unknown_command")));
}

#[test]
fn a_create_that_fails_late_still_deletes_its_sandbox() {
    let (mock, plugin, world) = instabox();
    // The work folder cannot be made, and the call's own budget for a
    // delete is long spent: the cleanup has a budget of its own.
    world.lock().unwrap().mkdir_fails = true;
    let late = plugin.clone().env("PILL_SANDBOX_INSTABOX_DEADLINE_MS", "1");
    let out = late.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.error_code(), Some("create_failed"), "{}", out.stdout);
    let deletes = seen(&mock, "DELETE", "/v1/machines/m_new1");
    assert_eq!(deletes.len(), 1, "{:?}", mock.seen());
    assert_eq!(deletes[0].header("x-confirm-delete"), Some("m_new1"));
    assert!(world.lock().unwrap().machines.is_empty(), "the sandbox was left running");
    // Too little time left once it runs: `running`, and `exec` makes the folder.
    world.lock().unwrap().mkdir_fails = false;
    mock.forget();
    let short = plugin.clone().env("PILL_SANDBOX_INSTABOX_CREATE_WAIT_MS", "3000");
    let out = short.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!(out.json["state"], "running", "{}", out.stdout);
    assert!(seen(&mock, "POST", "/exec").is_empty(), "{:?}", mock.seen());
}

#[test]
fn a_refused_look_at_a_new_sandbox_never_leaves_it_behind() {
    let (mock, plugin, world) = instabox();
    world.lock().unwrap().made_state = Some("starting".into());
    // Asked too often while it starts: looked at again, and it runs.
    world.lock().unwrap().get_refused = Some((429, 2));
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert!(seen(&mock, "DELETE", "").is_empty());
    // Asked too often until the time is up: `starting`, with its id, for pill to ask `status`.
    world.lock().unwrap().get_refused = Some((429, u32::MAX));
    let out = plugin.clone().env("PILL_SANDBOX_INSTABOX_CREATE_WAIT_MS", "2000").run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("starting")), "{}", out.stdout);
    let id = out.json["id"].as_str().unwrap().to_owned();
    assert!(world.lock().unwrap().machines.contains_key(&id));
    // Refused outright: deleted before the refusal is told.
    world.lock().unwrap().get_refused = Some((403, u32::MAX));
    mock.forget();
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.error_code()), (1, Some("unauthorized")), "{}", out.stdout);
    let made = seen(&mock, "POST", "/v1/machines").len();
    assert_eq!((made, seen(&mock, "DELETE", "").len()), (1, 1), "{:?}", mock.seen());
}

#[test]
fn staged_stdin_is_removed_when_it_cannot_be_staged() {
    let (mock, plugin, world) = instabox();
    with_machine(&world, "m_1", "running");
    world.lock().unwrap().stage_fails = true;
    let out = plugin.run_with(&["exec", "--", "m_1", "cat"], Some(&[0xff; 2000]), &[]);
    assert_eq!(out.error_code(), Some("bad_stdin"), "{}", out.stdout);
    let lines: Vec<String> = seen(&mock, "POST", "/exec").iter().filter_map(|r| r.body["argv"][2].as_str().map(str::to_owned)).collect();
    let file = lines[0].rsplit(' ').next().unwrap().to_owned();
    assert_eq!(lines.last().unwrap(), &format!("rm -f {file}"), "{lines:?}");
}

#[test]
fn endpoint_keeps_to_one_call_s_time() {
    let world: Shared = Arc::default();
    with_machine(&world, "m_1", "running");
    let shared = world.clone();
    let mock = MockApi::start(move |req| if req.path().ends_with("/ports") { Reply::fault(Fault::Stall(Duration::from_secs(20))) } else { handle(&shared, req) });
    let plugin = Plugin::new(BIN).env("INSTABOX_API_URL", &mock.url).env("PILL_SANDBOX_INSTABOX_DEADLINE_MS", "1500").secret("INSTABOX_API_KEY", KEY);
    let out = plugin.run(&["endpoint", "--port", "9487", "--", "m_1"]);
    assert!(out.code != 0 && out.error_code().is_some(), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(5), "took {:?}", out.took);
}

#[test]
fn instabox_passes_the_sdk_conformance_checks() {
    let (mock, plugin, world) = instabox();
    with_machine(&world, "sbx_1", "stopped");
    conformance::ids_are_checked_first(&plugin, &mock, &["status", "stop", "kill", "destroy", "resume", "exec", "sync", "endpoint"]);
    // `resume` looks again through a moment's trouble until its time is up:
    // a short time keeps the faults below quick.
    let quick = plugin.clone().env("PILL_SANDBOX_INSTABOX_RESUME_WAIT_MS", "1500");
    // v1.2: 402 is `payment_required` and 429 `rate_limited`. (`destroy`
    // takes a 404 as destroyed, as the spec has it, so `stop` stands in.)
    for args in [&["status", "--", "sbx_1"][..], &["create", "--image", "default", "--thread", "t"], &["resume", "--", "sbx_1"], &["stop", "--", "sbx_1"]] {
        let plugin = if args[0] == "resume" { &quick } else { &plugin };
        conformance::refusals_are_json(plugin, &mock, args, true);
        conformance::broken_answers_are_json(plugin, &mock, args);
        conformance::no_secret_is_echoed(plugin, &mock, args);
    }
    conformance::no_secret_is_echoed(&plugin, &mock, &["destroy", "--", "sbx_1"]);
    conformance::no_secret_is_echoed(&plugin, &mock, &["exec", "--", "sbx_1", "echo", "x"]);
    conformance::no_secret_is_echoed(&plugin, &mock, &["endpoint", "--port", "9487", "--", "sbx_1"]);
    conformance::no_secret_is_echoed(&plugin, &mock, &["list"]);
    conformance::answers_within_its_time(&plugin, &mock, &["resume", "--", "sbx_1"], 5);
    conformance::answers_within_its_time(&plugin, &mock, &["create", "--image", "default", "--thread", "t"], 5);
}

#[test]
fn an_answer_without_its_frame_is_bad_answer_never_the_command_s_output() {
    let (_mock, plugin, world) = instabox();
    with_machine(&world, "m_1", "running");
    let out = plugin.run(&["exec", "--", "m_1", "sh", "-c", "pill-e2e-unframed"]);
    assert_eq!((out.code, out.error_code()), (1, Some("bad_answer")), "{}", out.stdout);
    assert!(!out.stdout.contains("ZmFr") && !out.stdout.contains("pill-exec-"), "frame text passed off as output: {}", out.stdout);
    assert!(world.lock().unwrap().files.keys().all(|f| !f.starts_with("/tmp/pill-out-")), "its files are removed");
}

#[test]
fn exec_output_comes_back_byte_for_byte_with_its_split_and_exit_code() {
    let (mock, plugin, world) = instabox();
    with_machine(&world, "m_1", "running");
    // Every byte value, as stdin (staged: it is not text) and back as stdout.
    let every: Vec<u8> = (0..256 * 1024).map(|i| (i % 256) as u8).collect();
    let out = plugin.run_with(&["exec", "--", "m_1", "sh", "-c", "cat; exit 5"], Some(&every), &[]);
    assert_eq!(out.code, 5, "{}", out.stderr);
    assert!(out.raw_stdout == every, "{} bytes back, not the {} sent", out.raw_stdout.len(), every.len());
    assert_eq!(out.stderr, "err \u{FFFD}\0 out", "stderr apart, and not stdout");
    // The member's command writes its output to files of its own (a job it
    // starts in the background never holds the exec open), read back in base64.
    let member = seen(&mock, "POST", "/exec").into_iter().rev().find(|r| r.body["cmd"].is_string()).unwrap();
    let line = member.body["cmd"].as_str().unwrap().to_owned();
    assert!(line.starts_with("o=/tmp/pill-out-") && line.contains(") >| \"$o\" 2>| \"$e\"; x=$?; ") && line.ends_with("exit $x"), "{line}");
    assert!(world.lock().unwrap().files.is_empty(), "output files left behind");
    // Past one piece: the rest is read back in pieces, then the files removed.
    let (len, exit) = (EXEC_PIECE + 100 * 1024, 7);
    let out = plugin.run(&["exec", "--", "m_1", "sh", "-c", &format!("print-noise-{len}; exit {exit}")]);
    assert_eq!((out.code, out.stderr.as_str()), (exit, "noisy"));
    assert!(out.raw_stdout == noise(len), "{} bytes back, not {len}", out.raw_stdout.len());
    let lines: Vec<String> = seen(&mock, "POST", "/exec").iter().filter_map(|r| r.body["argv"][2].as_str().map(str::to_owned)).collect();
    assert!(lines.iter().any(|l| l.starts_with(&format!("echo pill-sync-begin; tail -c +{} /tmp/pill-out-", EXEC_PIECE + 1))), "{lines:?}");
    assert!(lines.last().unwrap().starts_with("rm -f /tmp/pill-out-"), "{lines:?}");
    assert!(world.lock().unwrap().files.is_empty(), "output files left behind");
    // Text output, inline stdin: as it was.
    let out = plugin.run_with(&["exec", "--", "m_1", "cat"], Some("héllo\n".as_bytes()), &[]);
    assert_eq!((out.code, out.stderr.as_str()), (0, "err out"));
    assert!(out.stdout.ends_with("stdin: héllo\n"), "{}", out.stdout);
}

#[test]
fn a_full_plan_is_capacity_exhausted_and_a_template_it_lacks_payment_required() {
    let (mock, plugin, _world) = instabox();
    // The Free plan's one sandbox in use: pill tries the next provider.
    mock.always(Reply::error(429, "quota_exceeded", "sandbox limit reached (1 of 1) in org x on the free plan: delete a sandbox first"));
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.error_code()), (1, Some("capacity_exhausted")), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("sandbox limit reached (1 of 1)"), "{}", out.stdout);
    // A GPU the plan does not offer: `payment_required`, the provider's reason kept.
    mock.always(Reply::error(403, "template_not_allowed", "org x is on the free plan, which creates sandboxes from agent-browser only: template gpu is not on it"));
    let out = plugin.run(&["create", "--image", "default", "--thread", "t", "--gpu", "L4"]);
    assert_eq!((out.code, out.error_code()), (1, Some("payment_required")), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("template gpu is not on it"), "{}", out.stdout);
    mock.clear();
}

#[test]
fn create_waits_out_a_start_limit_as_it_is_asked() {
    let world: Shared = Arc::default();
    let (shared, tries) = (world.clone(), Arc::new(Mutex::new(0)));
    let counted = tries.clone();
    let limited = |wait: u64| Reply::json(429, json!({ "error": { "code": "rate_limited", "message": format!("sandbox start limit reached: 3 starts in the last minute; try again in {wait} seconds"), "retryAfterSeconds": wait, "retryable": true } }));
    let mock = MockApi::start(move |req| {
        if req.method == "POST" && req.path() == "/v1/machines" {
            let mut n = counted.lock().unwrap();
            *n += 1;
            match *n {
                1 => return limited(1),
                // Said in the message alone.
                2 => return Reply::error(429, "rate_limited", "sandbox start limit reached; try again in 1 seconds"),
                // Longer than the create may take.
                4 => return limited(60),
                _ => {}
            }
        }
        handle(&shared, req)
    });
    let plugin = Plugin::new(BIN).env("INSTABOX_API_URL", &mock.url).env("PILL_SANDBOX_INSTABOX_POLL_MS", "10").secret("INSTABOX_API_KEY", KEY);
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert!(out.took >= Duration::from_secs(2), "the waits asked were not kept: {:?}", out.took);
    let keys: Vec<String> = seen(&mock, "POST", "/v1/machines").iter().map(|r| r.header("idempotency-key").unwrap().to_owned()).collect();
    assert_eq!(keys.len(), 3);
    assert!(keys[0] != keys[1] && keys[1] != keys[2], "a refused create made nothing: a new key each time");
    // A wait past the create's time: `rate_limited` at once.
    let out = plugin.run_with(&["create", "--image", "default", "--thread", "t"], None, &[("PILL_SANDBOX_INSTABOX_CREATE_WAIT_MS", "20000")]);
    assert_eq!((out.code, out.error_code()), (1, Some("rate_limited")), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(10), "{:?}", out.took);
}

#[test]
fn destroy_waits_until_the_sandbox_is_gone() {
    let (mock, plugin, world) = instabox();
    with_machine(&world, "m_1", "running");
    // `deleting` for three looks after the delete, then 404: until then it
    // still holds the Free plan's one sandbox.
    world.lock().unwrap().deleting_looks = Some(3);
    let out = plugin.run(&["destroy", "--", "m_1"]);
    assert_eq!(out.json, json!({ "id": "m_1", "state": "destroyed" }), "{}", out.stdout);
    assert!(!world.lock().unwrap().machines.contains_key("m_1"), "destroy answered before the sandbox was gone");
    let looks = seen(&mock, "GET", "/v1/machines/m_1").len();
    assert!(looks >= 4, "{looks} looks: {:?}", mock.seen());
}

#[test]
fn a_sandbox_being_deleted_is_not_found() {
    let (_mock, plugin, world) = instabox();
    for state in ["deleting", "deleted"] {
        with_machine(&world, "m_d", state);
        let out = plugin.run(&["status", "--", "m_d"]);
        assert_eq!((out.code, out.error_code()), (1, Some("not_found")), "{state}: {}", out.stdout);
    }
    with_machine(&world, "m_s", "stopped");
    assert_eq!(plugin.run(&["status", "--", "m_s"]).json["state"], "stopped");
}
