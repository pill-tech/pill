//! `pill-sandbox-morph` run as pill runs it, against a stand-in Morph Cloud
//! (the SDK's `MockApi`) that keeps snapshots by digest and instances.

use base64::Engine;
use pill_sandbox_sdk::testing::{Fault, MockApi, Plugin, Reply, Seen};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

const KEY: &str = "morph_test_key_5e4d3c2b1a";

#[derive(Default)]
struct State {
    snapshots: Vec<Value>,
    instances: BTreeMap<String, Value>,
    made: u32,
    /// Each command run, as its `sh -c` line.
    lines: Vec<String>,
    /// stdin staged by `base64 -d >> file` lines, decoded.
    staged: Vec<u8>,
    /// What the next (non-staging) command answers: an exec's framed, as
    /// `frame_line` prints it.
    stdout: String,
    stderr: String,
    exit: i64,
    /// An exec's raw bytes, framed in place of `stdout` and `stderr`.
    raw: Option<(Vec<u8>, Vec<u8>)>,
    /// An exec answers its stdout without its frame.
    unframed: bool,
    /// A resumed instance falls into `error`.
    resume_breaks: bool,
    /// Errors repeat the key back, in FastAPI's `detail`.
    leaky: bool,
    /// The staging piece at this index (from 0) gets no answer (closed).
    staging_drops_at: Option<usize>,
    /// Every staging piece stalls.
    staging_stalls: bool,
    /// A resume still reads `paused` for this many looks.
    slow_resume: u32,
    paused_looks: u32,
    /// Instance deletes, and an instance's reads, are refused with this status.
    delete_refused: Option<u16>,
    read_refused: Option<u16>,
}

fn not_found(leaky: bool) -> Reply {
    let detail = if leaky { format!("Instance not found (key {KEY})") } else { "Instance not found".into() };
    Reply::json(404, json!({ "detail": detail }))
}

fn answer(state: &Mutex<State>, req: &Seen) -> Reply {
    assert_eq!(req.header("authorization"), Some(format!("Bearer {KEY}").as_str()), "every request carries the key");
    let mut st = state.lock().unwrap();
    let parts: Vec<&str> = req.path().trim_start_matches('/').split('/').collect();
    match (req.method.as_str(), parts.as_slice()) {
        ("GET", ["snapshot"]) => {
            let want = req.query().strip_prefix("digest=").unwrap_or("").to_owned();
            let data: Vec<Value> = st.snapshots.iter().filter(|s| s["digest"] == want.as_str()).cloned().collect();
            Reply::json(200, json!({ "object": "list", "data": data }))
        }
        ("POST", ["snapshot"]) => {
            st.made += 1;
            let mut s = req.body.clone();
            s["id"] = json!(format!("snapshot_{}", st.made));
            s["status"] = json!("pending");
            st.snapshots.push(s.clone());
            Reply::json(200, s)
        }
        ("GET", ["snapshot", id]) => {
            let Some(s) = st.snapshots.iter_mut().find(|s| s["id"] == *id) else { return not_found(false) };
            s["status"] = json!("ready");
            Reply::json(200, s.clone())
        }
        ("POST", ["instance"]) => {
            st.made += 1;
            let id = format!("morphvm_{}", st.made);
            let i = json!({ "id": id, "status": "pending", "created": 1_700_000_000, "metadata": req.body["metadata"], "snapshot": req.body["snapshot_id"], "ttl": req.body["ttl_seconds"], "spec": { "vcpus": 2, "memory": 8192, "disk_size": 32768 }, "networking": { "http_services": [] } });
            st.instances.insert(id, i.clone());
            Reply::json(200, i)
        }
        ("GET", ["instance"]) => {
            assert_eq!(req.query(), "metadata%5Bpill%5D=1", "the list asks for pill's own");
            Reply::json(200, json!({ "object": "list", "data": st.instances.values().cloned().collect::<Vec<_>>() }))
        }
        ("GET", ["instance", _]) if st.read_refused.is_some() => Reply::json(st.read_refused.unwrap(), json!({ "detail": "no" })),
        ("DELETE", ["instance", _]) if st.delete_refused.is_some() => Reply::json(st.delete_refused.unwrap(), json!({ "detail": format!("not now (key {KEY})") })),
        ("GET", ["instance", id]) => {
            let (leaky, breaks, mut looks) = (st.leaky, st.resume_breaks, st.paused_looks);
            let Some(i) = st.instances.get_mut(*id) else { return not_found(leaky) };
            // Each look moves one that is starting along.
            if i["status"] == "pending" {
                i["status"] = json!(if breaks { "error" } else { "ready" });
            }
            // A slow resume reads `paused` for its looks, then runs.
            if i["status"] == "paused" && looks > 0 {
                looks -= 1;
                if looks == 0 {
                    i["status"] = json!("ready");
                }
            }
            let reply = Reply::json(200, i.clone());
            st.paused_looks = looks;
            reply
        }
        ("DELETE", ["instance", id]) => match st.instances.remove(*id) {
            Some(_) => Reply::json(204, Value::Null),
            None => not_found(false),
        },
        ("POST", ["instance", id, action]) => {
            let leaky = st.leaky;
            if !st.instances.contains_key(*id) {
                return not_found(leaky);
            }
            match *action {
                "pause" => {
                    let i = st.instances.get_mut(*id).unwrap();
                    if i["status"] == "paused" {
                        return Reply::json(409, json!({ "detail": "already paused" }));
                    }
                    i["status"] = json!("paused");
                    Reply::json(200, i.clone())
                }
                "resume" => {
                    let slow = st.slow_resume;
                    st.paused_looks = slow;
                    let i = st.instances.get_mut(*id).unwrap();
                    i["status"] = json!(if slow > 0 { "paused" } else { "pending" });
                    Reply::json(200, i.clone())
                }
                "exec" => {
                    let command: Vec<String> = serde_json::from_value(req.body["command"].clone()).unwrap();
                    // One shell line: Morph joins the array's words with spaces.
                    assert_eq!(command.len(), 1, "{command:?}");
                    let line = command[0].clone();
                    let done = || Reply::json(200, json!({ "exit_code": 0, "stdout": "", "stderr": "" }));
                    if line.starts_with("umask 077 && rm -f /tmp/pill-stdin-") && line.contains(" && : > /tmp/pill-stdin-") {
                        st.staged.clear();
                        st.lines.push("<created>".into());
                        return done();
                    }
                    if let Some((_, rest)) = line.split_once("printf '%s' '") {
                        assert!(line.starts_with("umask 077 && "), "{line}");
                        let piece = st.lines.iter().filter(|l| *l == "<staged>").count();
                        if st.staging_stalls {
                            return Reply::fault(Fault::Stall(std::time::Duration::from_secs(20)));
                        }
                        if st.staging_drops_at == Some(piece) {
                            st.lines.push("<dropped>".into());
                            return Reply::fault(Fault::Close);
                        }
                        let b64 = rest.split('\'').next().unwrap();
                        let bytes = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
                        st.staged.extend_from_slice(&bytes);
                        st.lines.push("<staged>".into());
                        return done();
                    }
                    if line.starts_with("rm -f /tmp/pill-stdin-") {
                        st.lines.push("<removed>".into());
                        return done();
                    }
                    if line.starts_with("rm -rf /tmp/pill-exec-") {
                        st.lines.push("<unscratched>".into());
                        return done();
                    }
                    if let Some(rest) = line.strip_prefix("d=/tmp/pill-exec-") {
                        // A framed exec: the command's line is kept, its output framed.
                        let tag = rest.split(';').next().unwrap().to_owned();
                        let inner = &line[line.find("; ( ").unwrap() + 4..line.find(" ) </dev/null").unwrap()];
                        st.lines.push(inner.to_owned());
                        let (out, err) = st.raw.clone().unwrap_or_else(|| (st.stdout.clone().into_bytes(), st.stderr.clone().into_bytes()));
                        if st.unframed {
                            let leaked = base64::engine::general_purpose::STANDARD.encode(&err);
                            return Reply::json(200, json!({ "exit_code": 0, "stdout": format!("\npill-out-{tag}-o {} {}\n{leaked}\n", out.len(), err.len()), "stderr": "" }));
                        }
                        let b64 = |b: &[u8]| {
                            let t = base64::engine::general_purpose::STANDARD.encode(b);
                            t.as_bytes().chunks(76).map(|c| String::from_utf8_lossy(c).into_owned() + "\n").collect::<String>()
                        };
                        let framed = format!("\npill-out-{tag}-o {} {}\n{}pill-out-{tag}-e\n{}pill-out-{tag}-z\n", out.len(), err.len(), b64(&out), b64(&err));
                        return Reply::json(200, json!({ "exit_code": st.exit, "stdout": framed, "stderr": "" }));
                    }
                    st.lines.push(line);
                    Reply::json(200, json!({ "exit_code": st.exit, "stdout": st.stdout, "stderr": st.stderr }))
                }
                "http" => {
                    let i = st.instances.get_mut(*id).unwrap();
                    let svc = json!({ "name": req.body["name"], "port": req.body["port"], "auth_mode": req.body["auth_mode"], "url": format!("https://{}-{}.http.cloud.morph.so", req.body["name"].as_str().unwrap(), id) });
                    i["networking"]["http_services"] = json!([svc]);
                    Reply::json(200, i.clone())
                }
                _ => Reply::json(404, json!({ "detail": "Not Found" })),
            }
        }
        _ => Reply::json(404, json!({ "detail": "Not Found" })),
    }
}

struct Morph {
    mock: MockApi,
    state: Arc<Mutex<State>>,
    plugin: Plugin,
}

fn morph() -> Morph {
    let state = Arc::new(Mutex::new(State::default()));
    let shared = state.clone();
    let mock = MockApi::start(move |req| answer(&shared, req));
    let plugin = Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-morph")).env("MORPH_API_URL", &mock.url).env("PILL_SANDBOX_MORPH_POLL_MS", "10").secret("MORPH_API_KEY", KEY);
    Morph { mock, state, plugin }
}

impl Morph {
    fn seen(&self, method: &str, path: &str) -> Vec<Seen> {
        self.mock.seen().into_iter().filter(|s| s.method == method && s.path() == path).collect()
    }

    fn add(&self, id: &str, status: &str, thread: &str) {
        let i = json!({ "id": id, "status": status, "created": 1_700_000_000, "metadata": { "pill": "1", "pill_thread": thread }, "spec": { "vcpus": 1, "memory": 4096, "disk_size": 16384 }, "networking": { "http_services": [] } });
        self.state.lock().unwrap().instances.insert(id.into(), i);
    }
}

#[test]
fn a_size_s_snapshot_is_made_once_and_booted_after() {
    let m = morph();
    let first = m.plugin.run(&["create", "--image", "default", "--thread", "thr_1", "--project", "web", "--ttl", "1800"]);
    assert_eq!((first.code, &first.json), (0, &json!({ "id": "morphvm_2", "state": "running", "image": "morphvm-minimal" })), "{}", first.stdout);
    let made = m.seen("POST", "/snapshot");
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].body, json!({ "image_id": "morphvm-minimal", "vcpus": 2, "memory": 8192, "disk_size": 32768, "digest": "pill-base-2v-8g-32g", "metadata": { "pill": "1" } }));
    let started = m.seen("POST", "/instance");
    assert_eq!(started[0].body, json!({ "snapshot_id": "snapshot_1", "metadata": { "pill": "1", "pill_thread": "thr_1", "pill_project": "web" }, "ttl_seconds": 1800, "ttl_action": "stop" }));
    assert_eq!(m.state.lock().unwrap().lines, ["mkdir -p /root/work"]);
    // The same size again: the kept snapshot, nothing rebuilt.
    let again = m.plugin.run(&["create", "--image", "pill-rust", "--thread", "thr_2"]);
    assert_eq!((again.code, again.json["state"].as_str()), (0, Some("running")));
    assert_eq!(m.seen("POST", "/snapshot").len(), 1, "the digest's snapshot is reused");
    assert_eq!(m.seen("POST", "/instance")[1].body["snapshot_id"], "snapshot_1");
    // No `--ttl` (never a job's): the most a `--ttl` may ask, and the instance ended then.
    assert_eq!((&m.seen("POST", "/instance")[1].body["ttl_seconds"], &m.seen("POST", "/instance")[1].body["ttl_action"]), (&json!(604_800), &json!("stop")));
    assert_eq!(m.seen("GET", "/snapshot").last().unwrap().query(), "digest=pill-base-2v-8g-32g");
    // Another size: a snapshot of its own.
    m.plugin.run(&["create", "--image", "default", "--thread", "thr_3", "--size", "large"]);
    let made = m.seen("POST", "/snapshot");
    assert_eq!((made.len(), &made[1].body["digest"]), (2, &json!("pill-base-4v-16g-64g")));
}

#[test]
fn exec_stages_stdin_and_passes_the_command_s_output_and_exit() {
    let m = morph();
    m.add("morphvm_x", "ready", "t");
    {
        let mut st = m.state.lock().unwrap();
        st.stdout = "out\n".into();
        st.stderr = "err\n".into();
        st.exit = 3;
    }
    let input: Vec<u8> = (0..120_000u32).map(|i| (i % 253) as u8).collect();
    let out = m.plugin.run_with(&["exec", "--", "morphvm_x", "sh", "-c", "cat > f; exit 3"], Some(&input), &[]);
    assert_eq!((out.code, out.stdout.as_str(), out.stderr.as_str()), (3, "out\n", "err\n"));
    let st = m.state.lock().unwrap();
    assert!(st.staged == input, "stdin arrives whole");
    // Made for its owner first, three pieces, then the command.
    assert_eq!(&st.lines[..4], ["<created>", "<staged>", "<staged>", "<staged>"]);
    let last = st.lines.last().unwrap();
    // Opened, removed, then run under `timeout`: nothing left behind.
    assert!(last.starts_with("{ rm -f /tmp/pill-stdin-") && last.contains("; timeout -k 5 ") && last.contains("sh -c 'mkdir -p /root/work && cd /root/work && sh -c "), "{last}");
    let file = &last["{ rm -f ".len()..last.find(';').unwrap()];
    assert!(last.ends_with(&format!("; }} < {file}")), "{last}");
    drop(st);
    // No stdin: the command alone, under `timeout`.
    let out = m.plugin.run(&["exec", "--", "morphvm_x", "true"]);
    assert_eq!(out.code, 3);
    let last = m.state.lock().unwrap().lines.last().unwrap().clone();
    assert!(last.starts_with("timeout -k 5 ") && last.ends_with(" sh -c 'mkdir -p /root/work && cd /root/work && true'"), "{last}");
    // Stopped by `timeout`: 124, and said so.
    m.state.lock().unwrap().exit = 124;
    let out = m.plugin.run(&["exec", "--", "morphvm_x", "sleep", "999"]);
    assert_eq!(out.code, 124);
    assert!(out.stderr.contains("ran past") && out.stderr.contains("was stopped"), "{}", out.stderr);
}

#[test]
fn staged_stdin_is_removed_on_every_failure_and_bounded_by_one_deadline() {
    let m = morph();
    m.add("morphvm_x", "ready", "t");
    let input = vec![1u8; 120_000];
    // The second piece gets no answer: an error, and the file removed.
    m.state.lock().unwrap().staging_drops_at = Some(1);
    let out = m.plugin.run_with(&["exec", "--", "morphvm_x", "cat"], Some(&input), &[]);
    assert!(out.code != 0 && out.error_code().is_some(), "{}", out.stdout);
    assert_eq!(m.state.lock().unwrap().lines, ["<created>", "<staged>", "<dropped>", "<removed>"]);
    // Pieces that never answer: given up within the one deadline, removed.
    {
        let mut st = m.state.lock().unwrap();
        st.lines.clear();
        st.staging_drops_at = None;
        st.staging_stalls = true;
    }
    let out = m.plugin.run_with(&["exec", "--", "morphvm_x", "cat"], Some(&input), &[("PILL_SANDBOX_MORPH_EXEC_WAIT_MS", "1500")]);
    assert!(out.code != 0 && out.error_code().is_some(), "{}", out.stdout);
    assert!(out.took < std::time::Duration::from_secs(6), "took {:?}", out.took);
    assert_eq!(m.state.lock().unwrap().lines, ["<created>", "<removed>"]);
}

#[test]
fn a_resume_that_still_reads_paused_a_moment_is_waited_for() {
    let m = morph();
    m.add("morphvm_r", "paused", "t");
    m.state.lock().unwrap().slow_resume = 2;
    let out = m.plugin.run(&["resume", "--", "morphvm_r"]);
    assert_eq!((out.code, &out.json), (0, &json!({ "id": "morphvm_r", "state": "running" })), "{}", out.stdout);
    assert_eq!(m.seen("POST", "/instance/morphvm_r/resume").len(), 1, "asked once");
}

#[test]
fn stop_pauses_resume_wakes_and_destroy_is_idempotent() {
    let m = morph();
    m.add("morphvm_a", "ready", "t");
    assert_eq!(m.plugin.run(&["status", "--", "morphvm_a"]).json, json!({ "id": "morphvm_a", "state": "running" }));
    assert_eq!(m.plugin.run(&["stop", "--", "morphvm_a"]).json, json!({ "id": "morphvm_a", "state": "stopped" }));
    // Already paused: stopped all the same.
    assert_eq!(m.plugin.run(&["kill", "--", "morphvm_a"]).json["state"], "stopped");
    assert_eq!(m.plugin.run(&["status", "--", "morphvm_a"]).json["state"], "stopped");
    assert_eq!(m.plugin.run(&["resume", "--", "morphvm_a"]).json, json!({ "id": "morphvm_a", "state": "running" }));
    assert_eq!(m.seen("POST", "/instance/morphvm_a/resume").len(), 1);
    // Running already: no resume asked.
    assert_eq!(m.plugin.run(&["resume", "--", "morphvm_a"]).json["state"], "running");
    assert_eq!(m.seen("POST", "/instance/morphvm_a/resume").len(), 1);
    // Gone: `kill`/`destroy` done, `stop`/`resume` not found.
    assert_eq!(m.plugin.run(&["kill", "--", "morphvm_none"]).json["state"], "stopped");
    assert_eq!(m.plugin.run(&["stop", "--", "morphvm_none"]).error_code(), Some("not_found"));
    assert_eq!(m.plugin.run(&["resume", "--", "morphvm_none"]).error_code(), Some("not_found"));
    for _ in 0..2 {
        assert_eq!(m.plugin.run(&["destroy", "--", "morphvm_a"]).json, json!({ "id": "morphvm_a", "state": "destroyed" }));
    }
    // A wake that breaks: `resume_failed`.
    m.add("morphvm_b", "paused", "t");
    m.state.lock().unwrap().resume_breaks = true;
    let out = m.plugin.run(&["resume", "--", "morphvm_b"]);
    assert_eq!((out.code, out.error_code()), (1, Some("resume_failed")), "{}", out.stdout);
}

#[test]
fn list_and_count_show_pill_s_active_instances() {
    let m = morph();
    m.add("morphvm_1", "ready", "t1");
    m.add("morphvm_2", "pending", "t2");
    m.add("morphvm_3", "paused", "t3");
    m.state.lock().unwrap().instances.insert("morphvm_9".into(), json!({ "id": "morphvm_9", "status": "ready", "metadata": {} }));
    assert_eq!(m.plugin.run(&["count"]).json, json!({ "active": 2 }));
    let list = m.plugin.run(&["list"]);
    let ids: Vec<&str> = list.json["sandboxes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!((ids, &list.json["next"]), (vec!["morphvm_1", "morphvm_2"], &Value::Null));
    assert_eq!((list.json["sandboxes"][0]["thread"].as_str(), list.json["sandboxes"][0]["vcpu"].as_u64(), list.json["sandboxes"][0]["mem_gb"].as_u64()), (Some("t1"), Some(1), Some(4)));
}

#[test]
fn a_private_endpoint_is_never_the_account_key_and_a_public_one_is_exposed() {
    let m = morph();
    m.add("morphvm_e", "ready", "t");
    let private = m.plugin.run(&["endpoint", "--port", "41932", "--", "morphvm_e"]);
    // Not offered at all: `unsupported` (exit 3), as the spec's undeclared commands.
    assert_eq!((private.code, private.error_code()), (3, Some("unsupported")), "{}", private.stdout);
    assert!(m.mock.seen().is_empty(), "nothing exposed for a private ask");
    let public = m.plugin.run(&["endpoint", "--", "morphvm_e", "--port", "8080", "--public"]);
    assert_eq!(public.json, json!({ "url": "https://pill-8080-morphvm_e.http.cloud.morph.so", "port": 8080, "public": true }), "{}", public.stdout);
    assert_eq!(m.seen("POST", "/instance/morphvm_e/http")[0].body, json!({ "name": "pill-8080", "port": 8080, "auth_mode": "none" }));
}

#[test]
fn morph_s_detail_is_said_and_the_key_in_it_is_hidden() {
    let m = morph();
    m.state.lock().unwrap().leaky = true;
    // The runner fails the test if the key is printed.
    let out = m.plugin.run(&["status", "--", "morphvm_none"]);
    assert_eq!(out.error_code(), Some("not_found"));
    assert!(out.json["error"]["message"].as_str().unwrap().contains("Instance not found (key [redacted])"), "{}", out.stdout);
}

#[test]
fn sync_unpacks_the_work_folder() {
    let m = morph();
    m.add("morphvm_w", "ready", "t");
    let mut tar = Vec::new();
    let mut h = [0u8; 512];
    h[..5].copy_from_slice(b"b.txt");
    h[100..107].copy_from_slice(b"0000644");
    h[108..115].copy_from_slice(b"0000000");
    h[116..123].copy_from_slice(b"0000000");
    h[124..135].copy_from_slice(b"00000000002");
    h[136..147].copy_from_slice(b"00000000000");
    h[156] = b'0';
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    tar.extend_from_slice(&h);
    tar.extend_from_slice(b"hi");
    tar.resize(2048, 0);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    m.state.lock().unwrap().stdout = base64::engine::general_purpose::STANDARD.encode(gz.finish().unwrap());
    let dir = std::env::temp_dir().join(format!("pill-morph-sync-{}", std::process::id()));
    let out = m.plugin.run(&["sync", "--to", dir.to_str().unwrap(), "--", "morphvm_w"]);
    assert_eq!((out.code, out.json["files"].as_u64()), (0, Some(1)), "{}", out.stdout);
    assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "hi");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn exec_passes_binary_output_byte_for_byte_with_its_exit() {
    let m = morph();
    m.add("morphvm_b", "ready", "t");
    let every: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();
    for exit in [0i64, 1, 42, 255] {
        {
            let mut st = m.state.lock().unwrap();
            st.raw = Some((every.clone(), vec![0xff, 0xfe, 0, b'\n']));
            st.exit = exit;
        }
        let out = m.plugin.run(&["exec", "--", "morphvm_b", "cat", "/dev/urandom"]);
        assert_eq!(out.code, exit as i32);
        assert!(out.raw_stdout == every, "exit {exit}: stdout came back as {} other bytes", out.raw_stdout.len());
        assert_eq!(out.stderr, String::from_utf8_lossy(&[0xff, 0xfe, 0, b'\n']), "exit {exit}");
    }
    // Every exec's line is framed into a scratch folder of its own, made for its owner.
    let framed: Vec<String> = m.seen("POST", "/instance/morphvm_b/exec").iter().map(|s| s.body["command"][0].as_str().unwrap().to_owned()).collect();
    assert!(framed.iter().all(|l| l.starts_with("d=/tmp/pill-exec-") && l.contains("; (umask 077 && mkdir -m 700 \"$d\" && : >\"$d/o\" && : >\"$d/e\") || exit 125; ") && l.ends_with("rm -rf \"$d\"; exit $c")), "{framed:?}");
    let dirs: std::collections::BTreeSet<&str> = framed.iter().map(|l| l.split(';').next().unwrap()).collect();
    assert_eq!(dirs.len(), framed.len(), "no two execs share a scratch folder");
}

#[test]
fn a_broken_frame_is_a_bad_answer_never_its_text_and_its_scratch_goes() {
    let m = morph();
    m.add("morphvm_f", "ready", "t");
    {
        let mut st = m.state.lock().unwrap();
        st.raw = Some((b"out".to_vec(), b"the command's own stderr".to_vec()));
        st.unframed = true;
    }
    let out = m.plugin.run(&["exec", "--", "morphvm_f", "true"]);
    assert_eq!((out.code, out.error_code()), (1, Some("bad_answer")), "{}", out.stdout);
    let leaked = base64::engine::general_purpose::STANDARD.encode(b"the command's own stderr");
    assert!(!out.stdout.contains(&leaked) && !out.stderr.contains(&leaked), "{} {}", out.stdout, out.stderr);
    assert!(!out.stdout.contains("pill-out-"), "{}", out.stdout);
    assert_eq!(m.state.lock().unwrap().lines.last().map(String::as_str), Some("<unscratched>"));

    // With stdin staged: a broken frame removes the stdin file too, not only the scratch folder.
    m.state.lock().unwrap().lines.clear();
    let out = m.plugin.run_with(&["exec", "--", "morphvm_f", "cat"], Some(b"secret-ish stdin"), &[]);
    assert_eq!((out.code, out.error_code()), (1, Some("bad_answer")), "{}", out.stdout);
    let lines = m.state.lock().unwrap().lines.clone();
    assert_eq!(&lines[..2], ["<created>", "<staged>"], "{lines:?}");
    assert_eq!(&lines[lines.len() - 2..], ["<removed>", "<unscratched>"], "{lines:?}");
}

#[test]
fn a_command_stopped_by_timeout_passes_what_it_wrote_and_says_so() {
    let m = morph();
    m.add("morphvm_t", "ready", "t");
    {
        let mut st = m.state.lock().unwrap();
        st.raw = Some((b"partial".to_vec(), vec![b'e'; 4 * 1024 * 1024]));
        st.exit = 124;
    }
    let out = m.plugin.run(&["exec", "--", "morphvm_t", "sleep", "999"]);
    assert_eq!((out.code, out.raw_stdout.as_slice()), (124, &b"partial"[..]));
    // A full stderr is cut so the note fits within the 4 MiB pill reads.
    assert_eq!(out.stderr.len(), 4 * 1024 * 1024);
    let tail = &out.stderr[out.stderr.len() - 200..];
    assert!(tail.contains("pill-sandbox-morph: the command ran past ") && tail.ends_with(" s and was stopped\n"), "{tail}");
}

#[test]
fn a_failed_instance_that_cannot_be_deleted_is_starting() {
    let m = morph();
    let create = ["create", "--image", "default", "--thread", "t"];
    // It fell into `error`, could not make its work folder, or could not be
    // looked at.
    for (breaks, exit, read_refused, code) in [(true, 0, None, "create_failed"), (false, 1, None, "create_failed"), (false, 0, Some(403), "unauthorized")] {
        {
            let mut st = m.state.lock().unwrap();
            (st.resume_breaks, st.exit, st.read_refused, st.delete_refused) = (breaks, exit, read_refused, Some(503));
            st.instances.clear();
        }
        let out = m.plugin.run(&create);
        let id = m.state.lock().unwrap().instances.keys().next().unwrap().clone();
        assert_eq!((out.code, &out.json), (0, &json!({ "id": id, "state": "starting", "image": "morphvm-minimal" })), "{}", out.stdout);
        assert!(out.stderr.contains("could not be deleted, and is said to be starting"), "{}", out.stderr);
        {
            let mut st = m.state.lock().unwrap();
            st.delete_refused = None;
            st.instances.clear();
        }
        let out = m.plugin.run(&create);
        assert_eq!((out.code, out.error_code()), (1, Some(code)), "{}", out.stdout);
        assert!(m.state.lock().unwrap().instances.is_empty(), "never left behind");
    }
}
