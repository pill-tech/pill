//! The plugin run as pill runs it, against a stand-in for boat.dev's API:
//! every check of `pill-hub plugin test` and of its `--live` lifecycle.

use base64::Engine;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOKEN: &str = "boat_test_9f8e7d6c5b4a";
const BIN: &str = env!("CARGO_BIN_EXE_pill-sandbox-boat");
/// In `stop_conflicts`: a stop refused `400 stop_failed`, not `409`.
const STOP_FAILED: &str = "stop_failed";
/// In `resume_answers`: a resume refused `409 sandbox_busy`, not `sandbox_stopping`.
const RESUME_HELD: u16 = 1;
/// What `exec` puts before each command: the work folder, made first.
const IN_WORK: &str = "unset ASCII_TOKEN; mkdir -p /home/user/work && cd /home/user/work && ";

#[derive(Default)]
struct State {
    sandboxes: BTreeMap<String, Value>,
    made: u32,
    /// Each request: method, path, body, and the delete confirmation.
    seen: Vec<(String, String, Value, Option<String>)>,
    /// What the work folder packs into, base64.
    packed: String,
    /// Errors that hold the key, to see it is never shown.
    leaky: bool,
    /// A sandbox still being made refuses its first command.
    refused_once: bool,
    /// Each create's `Idempotency-Key`.
    keys: Vec<Option<String>>,
    /// What the packing command answers instead of the archive.
    sync_answer: Option<(u16, Value)>,
    /// The next command is answered 503 (boat.dev may have run it).
    busy_once: bool,
    /// A sandbox that is not there is 410, not 404.
    gone_410: bool,
    /// The list never ends, and each page is slow.
    endless: bool,
    /// The list honours `state=`, as boat.dev's v1 API does. Left false,
    /// it ignores it, as an older or custom endpoint might.
    honors_state: bool,
    /// boat.dev's saved snapshots, by name.
    snapshots: BTreeMap<String, Value>,
    /// A save answers ready at once (`201`), not `202` and `saving`.
    save_sync: bool,
    /// A save that ends `failed`.
    save_fails: bool,
    /// `host` hosts every port public, whatever was asked.
    host_forced_public: bool,
    /// `host` fails with an error that holds a token URL.
    host_leak: bool,
    /// `host` answers neither `access` nor `isProtected`, and no token.
    host_bare: bool,
    /// `host` answers a plain `http://` URL.
    host_http: bool,
    /// `host` with `localhost: true` is refused `409 localhost_relay_failed`
    /// with this message (`listen EADDRINUSE ...`, or an old agent's).
    relay_refusal: Option<String>,
    /// The next `host`s refused `500 host_failed`, one each: the
    /// `localhost` it is asked with, and the message.
    route_refusals: Vec<(bool, String)>,
    /// How long such a refusal takes to answer.
    route_delay: Duration,
    /// What `DELETE /sandboxes/{id}/ports/{port}` is refused with instead.
    unhost_refusal: Option<u16>,
    /// How long `DELETE /sandboxes/{id}/ports/{port}` takes to answer.
    unhost_delay: Duration,
    /// What `GET /sandboxes/{id}/ports` lists.
    hosted: Vec<Value>,
    /// What `GET /sandboxes/{id}/ports` is refused with instead.
    ports_refusal: Option<u16>,
    /// What `GET /sandboxes/{id}/ports` answers instead of its list.
    ports_answer: Option<Value>,
    /// How long `GET /sandboxes/{id}/ports` takes to answer.
    ports_delay: Duration,
    /// How long the `localhost_relay_failed` refusal takes to answer.
    relay_delay: Duration,
    /// The next resumes answer `409 sandbox_stopping`; a look reads
    /// `running` meanwhile, and `archived` once the last has answered.
    stopping_posts: u32,
    /// What the next resumes are answered, one each, and the state each
    /// leaves the sandbox in: `202` taken, `409` `sandbox_stopping`, `0` no
    /// answer (the connection is closed), [`RESUME_HELD`] `409 sandbox_busy`.
    resume_answers: Vec<(u16, &'static str)>,
    /// How long each of `resume_answers` takes to answer.
    resume_delay: Duration,
    /// A resumed sandbox falls back to `archived`, with an error.
    falls_back: bool,
    /// A resumed sandbox never gets past `resuming`.
    stuck_waking: bool,
    /// A save never gets past `saving`.
    save_stuck: bool,
    /// What looks at a name being saved read first, one each.
    replace_queue: Vec<Value>,
    /// The key lacks `network.write`: a create with `network` is refused.
    no_network_write: bool,
    /// A free-trial account: an auto-stop past 2 h, or none, is refused.
    trial: bool,
    /// A `PATCH` of a sandbox answers 500.
    patch_fails: bool,
    /// What the next commands are refused with (`409`), one each, before
    /// any runs.
    conflicts: Vec<Value>,
    /// The next stops answer `400 stop_failed`: boat.dev is updating it.
    stop_updating: u32,
    /// The next stops are refused `409 sandbox_busy`, one each, and leave
    /// the sandbox reading this state: `running` on an `updating` one is an
    /// update that ends just as the stop is refused. A [`STOP_FAILED`] one
    /// is refused as `stop_updating` refuses, its state left as it is.
    stop_conflicts: Vec<&'static str>,
    /// The next resume finds boat.dev updating the sandbox: it reads
    /// `updating` from then, and the resume is refused (`409`).
    resume_updating: bool,
    /// The next sandboxes made fail to start: `error` on their first look.
    boot_fails: u32,
    /// Those are `error` already when made.
    fails_at_once: bool,
    /// The next `mkdir` of the work folder exits 1.
    mkdir_fails: u32,
    /// The states the next sandboxes made stay in, one each, however often
    /// they are looked at.
    stuck_boots: Vec<&'static str>,
    /// What every look at a sandbox is refused with instead, past the first
    /// `looks_before_refusal`; `0` closes the connection with no answer.
    look_refusal: Option<u16>,
    /// How many looks are answered as ever before `look_refusal` holds.
    looks_before_refusal: u32,
    /// How long a look takes to answer.
    look_delay: Duration,
    /// What the next looks at a sandbox are answered, one each: `200` and
    /// the state it is in from then, or what the look is refused with.
    look_answers: Vec<(u16, &'static str)>,
    /// The request answered late, counted from 1, and how long after the
    /// first one was seen: no time spent before it makes it later still.
    held: Option<(usize, Duration)>,
    /// When the first request was seen, if one is `held`.
    first_seen: Option<Instant>,
    /// What every create is refused with instead.
    create_refusal: Option<(u16, &'static str)>,
    /// The next creates are answered 503 once their key is seen, before
    /// any sandbox is made (a lost answer).
    post_busy: u32,
    /// What every delete of a sandbox answers instead, past the first
    /// `deletes_before_answer`: `500` leaves it there; `404`/`410` removes
    /// it first, as one already gone.
    delete_answer: Option<u16>,
    /// How many deletes are answered as ever before `delete_answer` holds.
    deletes_before_answer: u32,
    /// The next deletes of a sandbox are answered 503 (a moment's trouble).
    delete_busy: u32,
    /// The next creates are answered `409 idempotency_in_progress` once
    /// their key is seen: boat.dev still making the sandbox for it.
    post_minting: u32,
    /// A look at a sandbox is never answered in time.
    look_hangs: bool,
    /// A delete of a sandbox is never answered in time.
    delete_hangs: bool,
    /// What the next creates are answered, one each, once their key is
    /// seen and before any sandbox is made: `409` is
    /// `idempotency_in_progress`, any other status a moment's trouble.
    post_answers: Vec<u16>,
    /// How long a stop takes to answer (and stop the sandbox).
    stop_delay: Duration,
    /// The work folder's `mkdir` is never answered in time.
    mkdir_hangs: bool,
    /// The next `mkdir`s of the work folder run past their time:
    /// `{"timedOut": true, "exitCode": null}`, as `slow` is answered.
    mkdir_times_out: u32,
    /// What the next `POST`s whose path ends so are answered, one each: a
    /// status and its body as it is, JSON or not. A create's key is seen
    /// first, and no sandbox is made.
    raw_posts: Vec<(&'static str, u16, &'static str)>,
}

/// boat.dev's own busy answer.
const BUSY: &str = r#"{"error":{"code":"service_unavailable","message":"Your sandbox could not start. Retry in a few minutes."}}"#;
/// [`BUSY`] as the plugin says it.
const BUSY_SAID: &str = "boat.dev answered 503 (service_unavailable): Your sandbox could not start. Retry in a few minutes.";

/// What a private hosted port's URL carries: its key.
const URL_TOKEN: &str = "urltok_5e3c2a1b0f";

/// The `state=` filter every list of sandboxes sends: boat.dev's active states.
const ACTIVE_FILTER: &str = "state=init,provisioning,provisioned,cloning,starting,resuming,updating,ready,running,idle";

struct Mock {
    url: String,
    state: Arc<Mutex<State>>,
}

impl Mock {
    fn start() -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/api/v1", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                let shared = shared.clone();
                std::thread::spawn(move || serve(conn, &shared));
            }
        });
        Mock { url, state }
    }

    fn add(&self, id: &str, state: &str, size: &str, labels: Value) {
        self.state.lock().unwrap().sandboxes.insert(
            id.into(),
            json!({ "id": id, "state": state, "type": size, "createdAt": "2026-01-01T00:00:00Z", "labels": labels, "sshEndpoint": "ssh://hidden" }),
        );
    }

    fn run(&self, args: &[&str]) -> Out {
        self.run_with(args, None, &[])
    }

    fn run_with(&self, args: &[&str], stdin: Option<&[u8]>, extra: &[(&str, &str)]) -> Out {
        let mut cmd = Command::new(BIN);
        cmd.args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("BOAT_API_URL", &self.url)
            .env("PILL_SANDBOX_CREDENTIAL", TOKEN)
            .env("BOAT_API_KEY", TOKEN)
            .env("PILL_SANDBOX_BOAT_POLL_MS", "10")
            .env("PILL_SANDBOX_BOAT_EXEC_WAIT_MS", "3000")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
        for (k, v) in extra {
            cmd.env(k, v);
        }
        run(cmd, stdin)
    }
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
    json: Value,
    took: Duration,
}

fn run(mut cmd: Command, stdin: Option<&[u8]>) -> Out {
    let started = Instant::now();
    let mut child = cmd.spawn().unwrap();
    if let Some(input) = stdin {
        let mut pipe = child.stdin.take().unwrap();
        pipe.write_all(input).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let json = stdout.lines().rev().find(|l| !l.trim().is_empty()).and_then(|l| serde_json::from_str(l).ok()).unwrap_or(Value::Null);
    let o = Out { code: out.status.code().unwrap_or(-1), stdout, stderr: String::from_utf8_lossy(&out.stderr).into_owned(), json, took: started.elapsed() };
    assert!(!o.stdout.contains(TOKEN) && !o.stderr.contains(TOKEN), "the key was printed: {} / {}", o.stdout, o.stderr);
    assert!(!o.stderr.contains("panicked"), "a bare panic: {}", o.stderr);
    o
}

fn reply(conn: &mut TcpStream, status: u16, body: &Value) {
    reply_raw(conn, status, &if body.is_null() { String::new() } else { body.to_string() });
}

fn reply_raw(conn: &mut TcpStream, status: u16, text: &str) {
    let _ = write!(conn, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
    let _ = conn.flush();
}

fn serve(mut conn: TcpStream, shared: &Mutex<State>) {
    let mut reader = BufReader::new(conn.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or("").to_owned(), parts.next().unwrap_or("").to_owned());
    let mut headers = BTreeMap::new();
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).unwrap();
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0; len];
    reader.read_exact(&mut body).unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let (path, query) = target.split_once('?').map(|(p, q)| (p.to_owned(), q.to_owned())).unwrap_or((target.clone(), String::new()));
    let path = path.strip_prefix("/api/v1").unwrap_or(&path).to_owned();
    let mut s = shared.lock().unwrap();
    s.seen.push((method.clone(), target.clone(), body.clone(), headers.get("x-ascii-confirm-delete").cloned()));
    if let Some((nth, after)) = s.held {
        let until = *s.first_seen.get_or_insert_with(Instant::now) + after;
        if s.seen.len() == nth {
            drop(s);
            std::thread::sleep(until.saturating_duration_since(Instant::now()));
            s = shared.lock().unwrap();
        }
    }
    if headers.get("authorization").map(String::as_str) != Some(format!("Bearer {TOKEN}").as_str()) {
        return reply(&mut conn, 401, &json!({ "error": { "code": "unauthorized", "message": "that key is not known" } }));
    }
    if s.leaky {
        return reply(&mut conn, 500, &json!({ "error": { "code": "oops", "message": format!("could not use key {TOKEN}") } }));
    }
    if method == "POST" && s.raw_posts.first().is_some_and(|(to, ..)| path.ends_with(to)) {
        let (_, status, text) = s.raw_posts.remove(0);
        if path == "/sandboxes" {
            s.keys.push(headers.get("idempotency-key").cloned());
        }
        return reply_raw(&mut conn, status, text);
    }
    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let not_found = if s.gone_410 {
        json!({ "error": { "code": "sandbox_gone", "message": "it was deleted" } })
    } else {
        json!({ "error": { "code": "sandbox_not_found", "message": "no such sandbox" } })
    };
    let missing = if s.gone_410 { 410 } else { 404 };
    match (method.as_str(), segs.as_slice()) {
        ("GET", ["sandboxes"]) if s.endless => {
            drop(s);
            std::thread::sleep(Duration::from_millis(40));
            let at: u64 = query.split("cursor=p").nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
            reply(&mut conn, 200, &json!({ "sandboxes": [{ "id": format!("sbx_{at}"), "state": "running" }], "pageInfo": { "hasMore": true, "nextCursor": format!("p{}", at + 1) } }))
        }
        ("GET", ["sandboxes"]) => {
            let wanted: Option<Vec<String>> = if s.honors_state {
                query.split('&').find_map(|kv| kv.strip_prefix("state=")).map(|v| v.split(',').map(str::to_owned).collect())
            } else {
                None
            };
            let all: Vec<Value> = s.sandboxes.values().filter(|sb| wanted.as_ref().is_none_or(|w| w.iter().any(|st| sb["state"] == st.as_str()))).cloned().collect();
            let second = query.contains("cursor=p2");
            let (items, more) = if all.len() > 1 && !second { (all[..1].to_vec(), true) } else if second { (all[1..].to_vec(), false) } else { (all, false) };
            reply(&mut conn, 200, &json!({ "sandboxes": items, "pageInfo": { "hasMore": more, "nextCursor": (if more { json!("p2") } else { Value::Null }) } }))
        }
        ("POST", ["sandboxes"]) => {
            if s.no_network_write && body.get("network").is_some() {
                return reply(&mut conn, 403, &json!({ "ok": false, "code": "api_key_action_forbidden", "message": "this key cannot set a network policy (network.write)", "error": { "code": "api_key_action_forbidden", "message": "network.write", "status": 403 } }));
            }
            if s.trial && body["ttlSeconds"].as_u64().is_none_or(|t| t > 7200) {
                s.keys.push(headers.get("idempotency-key").cloned());
                return reply(&mut conn, 400, &json!({ "ok": false, "code": "trial_auto_stop_required", "message": "set an auto-stop of 2 hours or less", "error": { "code": "trial_auto_stop_required", "message": "set an auto-stop of 2 hours or less", "status": 400 } }));
            }
            if let Some(from) = body["from"].as_str() {
                if !from.starts_with("bsh_") && s.snapshots.get(from).is_none_or(|snap| snap["status"] != "ready") {
                    return reply(&mut conn, 404, &json!({ "ok": false, "code": "snapshot_not_found", "message": "no saved snapshot by that name", "error": { "code": "snapshot_not_found", "message": "no saved snapshot by that name", "status": 404 } }));
                }
            }
            s.keys.push(headers.get("idempotency-key").cloned());
            if !s.post_answers.is_empty() {
                let status = s.post_answers.remove(0);
                let code = match status {
                    409 => "idempotency_in_progress",
                    429 => "rate_limited",
                    403 => "api_key_action_forbidden",
                    _ => "unavailable",
                };
                return reply(&mut conn, status, &json!({ "ok": false, "code": code, "message": code, "error": { "code": code, "message": code, "status": status } }));
            }
            if s.post_busy > 0 {
                s.post_busy -= 1;
                return reply(&mut conn, 503, &json!({ "error": { "code": "unavailable", "message": "busy" } }));
            }
            if s.post_minting > 0 {
                s.post_minting -= 1;
                let message = "A request with this Idempotency-Key is still in progress. Retry shortly with the same key.";
                return reply(&mut conn, 409, &json!({ "ok": false, "code": "idempotency_in_progress", "message": message, "error": { "code": "idempotency_in_progress", "message": message, "status": 409 } }));
            }
            if let Some((status, code)) = s.create_refusal {
                return reply(&mut conn, status, &json!({ "ok": false, "code": code, "message": "refused", "error": { "code": code, "message": "refused", "status": status } }));
            }
            s.made += 1;
            let id = format!("sbx_{}", s.made);
            let fails = s.boot_fails > 0;
            s.boot_fails = s.boot_fails.saturating_sub(1);
            let stuck = if s.stuck_boots.is_empty() { None } else { Some(s.stuck_boots.remove(0)) };
            let first = stuck.unwrap_or(if fails && s.fails_at_once { "error" } else { "provisioning" });
            let mut made = json!({ "id": id, "state": first, "type": body["type"], "createdAt": "2026-01-01T00:00:00Z", "labels": body["labels"] });
            if fails {
                made["bootFails"] = json!(true);
            }
            if stuck.is_some() {
                made["bootStuck"] = json!(true);
            }
            if let Some(snapshots) = body.get("snapshots") {
                made["snapshots"] = snapshots.clone();
            }
            s.sandboxes.insert(id, made.clone());
            reply(&mut conn, 201, &json!({ "sandbox": made }))
        }
        ("GET", ["sandboxes", _]) if s.look_hangs => {
            drop(s);
            std::thread::sleep(Duration::from_secs(30));
            reply(&mut conn, 200, &Value::Null)
        }
        ("GET", ["sandboxes", id]) if !s.look_answers.is_empty() && s.sandboxes.contains_key(*id) => {
            let (status, now) = s.look_answers.remove(0);
            if status != 200 {
                return reply(&mut conn, status, &json!({ "error": { "code": "unavailable", "message": "busy" } }));
            }
            let sb = s.sandboxes.get_mut(*id).unwrap();
            sb["state"] = json!(now);
            reply(&mut conn, 200, &json!({ "sandbox": sb.clone() }))
        }
        ("GET", ["sandboxes", _]) if s.look_refusal.is_some() && s.looks_before_refusal == 0 => {
            let status = s.look_refusal.unwrap();
            if status == 0 {
                return;
            }
            reply(&mut conn, status, &json!({ "error": { "code": "unavailable", "message": "busy" } }))
        }
        ("GET", ["sandboxes", id]) => {
            s.looks_before_refusal = s.looks_before_refusal.saturating_sub(1);
            let (falls_back, stuck, delay) = (s.falls_back, s.stuck_waking, s.look_delay);
            match s.sandboxes.get_mut(*id) {
                Some(sb) => {
                    let shown = sb.clone();
                    // Ready on the next ask, or broken if it is to fail.
                    if sb["state"] == "provisioning" && sb["bootStuck"] != true {
                        sb["state"] = json!(if sb["bootFails"] == true { "error" } else { "ready" });
                    }
                    if sb["state"] == "resuming" && falls_back {
                        sb["state"] = json!("archived");
                        sb["error"] = json!("its machine was lost");
                    } else if sb["state"] == "resuming" && !stuck {
                        sb["state"] = json!("running");
                    }
                    drop(s);
                    std::thread::sleep(delay);
                    reply(&mut conn, 200, &json!({ "sandbox": shown }))
                }
                None => reply(&mut conn, missing, &not_found),
            }
        }
        ("PATCH", ["sandboxes", id]) => {
            if s.patch_fails {
                return reply(&mut conn, 500, &json!({ "error": { "code": "internal", "message": "try later" } }));
            }
            if s.trial && body["ttlSeconds"].as_u64().is_none_or(|t| t > 7200) {
                return reply(&mut conn, 400, &json!({ "ok": false, "code": "trial_auto_stop_required", "message": "set an auto-stop of 2 hours or less", "error": { "code": "trial_auto_stop_required", "message": "set an auto-stop of 2 hours or less", "status": 400 } }));
            }
            match s.sandboxes.get_mut(*id) {
                Some(sb) => {
                    sb["ttlSeconds"] = body["ttlSeconds"].clone();
                    let shown = sb.clone();
                    reply(&mut conn, 200, &json!({ "sandbox": shown }))
                }
                None => reply(&mut conn, missing, &not_found),
            }
        }
        ("POST", ["sandboxes", id, "commands"]) => {
            if !s.sandboxes.contains_key(*id) {
                return reply(&mut conn, missing, &not_found);
            }
            if !s.conflicts.is_empty() {
                let refused = s.conflicts.remove(0);
                return reply(&mut conn, 409, &refused);
            }
            if !s.refused_once {
                s.refused_once = true;
                return reply(&mut conn, 409, &json!({ "error": { "code": "sandbox_not_ready", "message": "still provisioning" } }));
            }
            if s.busy_once {
                s.busy_once = false;
                return reply(&mut conn, 503, &json!({ "error": { "code": "unavailable", "message": "busy" } }));
            }
            let command = body["command"].as_str().unwrap_or("");
            let command = command.strip_prefix(IN_WORK).unwrap_or(command);
            let stdin = body["stdin"].as_str().unwrap_or("");
            if command == "mkdir -p /home/user/work" && s.mkdir_hangs {
                drop(s);
                std::thread::sleep(Duration::from_secs(30));
                return reply(&mut conn, 200, &json!({ "stdout": "", "stderr": "", "exitCode": 0 }));
            }
            if command == "mkdir -p /home/user/work" && s.mkdir_times_out > 0 {
                s.mkdir_times_out -= 1;
                return reply(&mut conn, 200, &json!({ "stdout": "", "stderr": "", "exitCode": null, "timedOut": true }));
            }
            if command == "mkdir -p /home/user/work" && s.mkdir_fails > 0 {
                s.mkdir_fails -= 1;
                return reply(&mut conn, 200, &json!({ "stdout": "", "stderr": "mkdir: read-only file system", "exitCode": 1 }));
            }
            if command.contains("tar -C") {
                if let Some((status, answer)) = s.sync_answer.clone() {
                    return reply(&mut conn, status, &answer);
                }
                return reply(&mut conn, 200, &json!({ "stdout": s.packed, "stderr": "", "exitCode": 0 }));
            }
            if command == "slow408" {
                return reply(&mut conn, 408, &json!({ "ok": false, "code": "command_timeout", "message": "command 4 timed out", "stdout": "partial", "stderr": "so far", "error": { "code": "command_timeout", "message": "command 4 timed out" } }));
            }
            if command == "sig" {
                return reply(&mut conn, 200, &json!({ "stdout": "", "stderr": "", "exitCode": -9 }));
            }
            if command == "sh -c 'echo out; echo err >&2; exit 7'" {
                return reply(&mut conn, 200, &json!({ "stdout": format!("out\n{stdin}"), "stderr": "err\n", "exitCode": 7 }));
            }
            if command == "slow" {
                return reply(&mut conn, 200, &json!({ "stdout": "", "stderr": "", "exitCode": null, "timedOut": true }));
            }
            // boat.dev never answering: held well past any call's time.
            if command == "hang" {
                drop(s);
                std::thread::sleep(Duration::from_secs(30));
                return reply(&mut conn, 200, &json!({ "stdout": "", "stderr": "", "exitCode": 0 }));
            }
            reply(&mut conn, 200, &json!({ "stdout": stdin, "stderr": "", "exitCode": 0 }))
        }
        ("GET", ["sandboxes", _, "ports"]) => {
            if let Some(status) = s.ports_refusal {
                return reply(&mut conn, status, &json!({ "ok": false, "code": "oops", "message": format!("no ports at https://x.on.boat.dev?_token={URL_TOKEN}"), "error": { "code": "oops", "message": "no", "status": status } }));
            }
            let answer = s.ports_answer.clone().unwrap_or_else(|| json!({ "ok": true, "type": "port.list", "ports": s.hosted }));
            let delay = s.ports_delay;
            drop(s);
            std::thread::sleep(delay);
            reply(&mut conn, 200, &answer)
        }
        ("DELETE", ["sandboxes", _, "ports", port]) => {
            let (status, delay) = (s.unhost_refusal, s.unhost_delay);
            drop(s);
            std::thread::sleep(delay);
            match status {
                Some(status) => reply(&mut conn, status, &json!({ "ok": false, "code": "oops", "message": format!("not unhosted: https://x.on.boat.dev?_token={URL_TOKEN}"), "error": { "code": "oops", "message": "no", "status": status } })),
                None => reply(&mut conn, 200, &json!({ "ok": true, "type": "port.unhosted", "success": true, "port": port.parse::<u16>().unwrap() })),
            }
        }
        ("POST", ["sandboxes", _, "host"]) if s.route_refusals.first().is_some_and(|(localhost, _)| body["localhost"] == *localhost) => {
            let (_, message) = s.route_refusals.remove(0);
            let delay = s.route_delay;
            drop(s);
            std::thread::sleep(delay);
            reply(&mut conn, 500, &json!({ "ok": false, "code": "host_failed", "message": message, "error": { "code": "host_failed", "message": message, "status": 500 } }))
        }
        ("POST", ["sandboxes", _, "host"]) if body["localhost"] == true && s.relay_refusal.is_some() => {
            let message = s.relay_refusal.clone().unwrap();
            let delay = s.relay_delay;
            drop(s);
            std::thread::sleep(delay);
            reply(&mut conn, 409, &json!({ "ok": false, "code": "localhost_relay_failed", "message": message, "error": { "code": "localhost_relay_failed", "message": message, "status": 409 } }))
        }
        ("POST", ["sandboxes", id, "host"]) => {
            if s.host_leak {
                return reply(&mut conn, 400, &json!({ "ok": false, "code": "invalid_port", "message": format!("already hosted at https://{id}-1.on.boat.dev?_token={URL_TOKEN}"), "error": { "code": "invalid_port", "message": "bad", "status": 400 } }));
            }
            if !s.sandboxes.contains_key(*id) {
                return reply(&mut conn, missing, &not_found);
            }
            if s.sandboxes[*id]["network"]["inbound"] == "boat-only" {
                return reply(&mut conn, 403, &json!({ "ok": false, "code": "inbound_closed", "message": "inbound is boat-only", "error": { "code": "inbound_closed", "message": "inbound is boat-only", "status": 403 } }));
            }
            let port = body["port"].as_u64().unwrap_or(0);
            if s.host_bare {
                return reply(&mut conn, 200, &json!({ "ok": true, "port": port, "url": format!("https://{id}-{port}.on.boat.dev") }));
            }
            if s.host_http {
                return reply(&mut conn, 200, &json!({ "ok": true, "port": port, "url": format!("http://{id}-{port}.on.boat.dev?_token={URL_TOKEN}"), "access": "private", "isProtected": true }));
            }
            let public = body["public"] == true || s.host_forced_public;
            let url = if public { format!("https://{id}-{port}.on.boat.dev") } else { format!("https://{id}-{port}.on.boat.dev?_token={URL_TOKEN}") };
            reply(&mut conn, 200, &json!({ "ok": true, "type": "port.hosted", "success": true, "port": port, "url": url, "isProtected": !public, "access": if public { "public" } else { "private" }, "localhost": body["localhost"] }))
        }
        ("POST", ["sandboxes", id, "resume"]) if !s.resume_answers.is_empty() && s.sandboxes.contains_key(*id) => {
            let (status, now) = s.resume_answers.remove(0);
            s.sandboxes.get_mut(*id).unwrap()["state"] = json!(now);
            let delay = s.resume_delay;
            drop(s);
            std::thread::sleep(delay);
            match status {
                0 => {}
                RESUME_HELD => reply(&mut conn, 409, &json!({ "ok": false, "code": "sandbox_busy", "message": "a resume holds the machine", "error": { "code": "sandbox_busy", "message": "a resume holds the machine", "status": 409 } })),
                202 => reply(&mut conn, 202, &json!({ "ok": true, "type": "sandbox.resuming", "id": id, "status": "resuming", "sandbox": { "id": id, "state": "provisioning" } })),
                _ => reply(&mut conn, status, &json!({ "ok": false, "code": "sandbox_stopping", "message": "a stop holds the machine", "error": { "code": "sandbox_stopping", "message": "a stop holds the machine", "status": status } })),
            }
        }
        ("POST", ["sandboxes", id, "resume"]) if s.stopping_posts > 0 && s.sandboxes.contains_key(*id) => {
            s.stopping_posts -= 1;
            let now = if s.stopping_posts > 0 { "running" } else { "archived" };
            s.sandboxes.get_mut(*id).unwrap()["state"] = json!(now);
            reply(&mut conn, 409, &json!({ "ok": false, "type": "sandbox.error", "status": 409, "code": "sandbox_stopping", "message": "a stop holds the machine", "requestId": "req_2", "error": { "code": "sandbox_stopping", "message": "a stop holds the machine", "status": 409 } }))
        }
        ("POST", ["sandboxes", id, "resume"]) if s.resume_updating && s.sandboxes.contains_key(*id) => {
            s.resume_updating = false;
            s.sandboxes.get_mut(*id).unwrap()["state"] = json!("updating");
            reply(&mut conn, 409, &json!({ "ok": false, "code": "sandbox_busy", "message": "an update holds the machine", "error": { "code": "sandbox_busy", "message": "an update holds the machine", "status": 409 } }))
        }
        ("POST", ["sandboxes", id, "resume"]) => match s.sandboxes.get_mut(*id) {
            None => reply(&mut conn, missing, &not_found),
            Some(sb) if sb["dataExpiredAt"].is_string() => reply(
                &mut conn,
                409,
                &json!({ "ok": false, "type": "sandbox.error", "status": 409, "code": "snapshot_data_expired", "message": "the snapshot data was deleted", "requestId": "req_1", "error": { "code": "snapshot_data_expired", "message": "the snapshot data was deleted", "status": 409 } }),
            ),
            Some(sb) if ["ready", "running", "idle"].contains(&sb["state"].as_str().unwrap_or("")) => {
                reply(&mut conn, 409, &json!({ "ok": false, "code": "sandbox_not_stopped", "message": "it runs", "error": { "code": "sandbox_not_stopped", "message": "it runs", "status": 409 } }))
            }
            Some(sb) => {
                sb["state"] = json!("resuming");
                let shown = json!({ "id": id, "name": "x", "state": "provisioning", "desktopAvailable": false, "snapshotAvailable": true });
                reply(&mut conn, 202, &json!({ "ok": true, "type": "sandbox.resuming", "id": id, "status": "resuming", "sandbox": shown }))
            }
        },
        ("GET", ["saved-snapshots"]) => {
            let all: Vec<Value> = s.snapshots.values().cloned().collect();
            reply(&mut conn, 200, &json!({ "ok": true, "type": "snapshot.saved.list", "snapshots": all }))
        }
        ("POST", ["saved-snapshots"]) => {
            let (Some(id), Some(name)) = (body["sandboxId"].as_str(), body["name"].as_str()) else {
                return reply(&mut conn, 400, &json!({ "error": { "code": "invalid_request", "message": "sandboxId and name" } }));
            };
            if !s.sandboxes.contains_key(id) {
                return reply(&mut conn, missing, &not_found);
            }
            let ready = s.save_sync;
            let mut snap = json!({ "name": name, "status": if ready { "ready" } else { "saving" }, "sourceSandboxId": id, "type": "default", "createdAt": "2026-12-01T00:00:00Z" });
            if ready {
                snap["snapshotId"] = json!("2db50582-716c-424c-817e-9495484f88dd");
                snap["sizeBytes"] = json!(3_000_000_000u64);
            }
            s.snapshots.insert(name.to_owned(), snap.clone());
            if ready {
                reply(&mut conn, 201, &json!({ "ok": true, "type": "snapshot.saved.info", "snapshot": snap }))
            } else {
                reply(&mut conn, 202, &json!({ "ok": true, "type": "snapshot.saved.saving", "status": "saving", "snapshot": snap }))
            }
        }
        ("GET", ["saved-snapshots", name]) => {
            let (fails, stuck) = (s.save_fails, s.save_stuck);
            if s.snapshots.get(*name).is_some_and(|snap| snap["status"] == "saving") && !s.replace_queue.is_empty() {
                let first = s.replace_queue.remove(0);
                return reply(&mut conn, 200, &json!({ "ok": true, "type": "snapshot.saved.info", "snapshot": first }));
            }
            match s.snapshots.get_mut(*name) {
                Some(snap) => {
                    let shown = snap.clone();
                    // Settled on the next ask.
                    if snap["status"] == "saving" && !stuck {
                        if fails {
                            snap["status"] = json!("failed");
                            snap["error"] = json!("capture failed");
                        } else {
                            snap["status"] = json!("ready");
                            snap["snapshotId"] = json!("7417be09-d419-4ae0-b3fc-7f04a5a71ef1");
                            snap["sizeBytes"] = json!(5_120_000_000u64);
                        }
                    }
                    reply(&mut conn, 200, &json!({ "ok": true, "type": "snapshot.saved.info", "snapshot": shown }))
                }
                None => reply(&mut conn, 404, &json!({ "error": { "code": "snapshot_not_found", "message": "no such saved snapshot" } })),
            }
        }
        ("DELETE", ["saved-snapshots", name]) => match s.snapshots.remove(*name) {
            Some(_) => reply(&mut conn, 200, &json!({ "ok": true, "type": "snapshot.saved.deleted", "name": name, "status": "deleted" })),
            None => reply(&mut conn, 404, &json!({ "error": { "code": "snapshot_not_found", "message": "no such saved snapshot" } })),
        },
        ("POST", ["sandboxes", id, "stop"]) if (s.stop_updating > 0 || s.stop_conflicts.first() == Some(&STOP_FAILED)) && s.sandboxes.contains_key(*id) => {
            if s.stop_updating > 0 {
                s.stop_updating -= 1;
            } else {
                s.stop_conflicts.remove(0);
            }
            reply(&mut conn, 400, &json!({ "ok": false, "code": "stop_failed", "message": "Sandbox is updating", "error": { "code": "stop_failed", "message": "Sandbox is updating", "status": 400 } }))
        }
        ("POST", ["sandboxes", id, "stop"]) if !s.stop_conflicts.is_empty() && s.sandboxes.contains_key(*id) => {
            let now = s.stop_conflicts.remove(0);
            s.sandboxes.get_mut(*id).unwrap()["state"] = json!(now);
            reply(&mut conn, 409, &json!({ "error": { "code": "sandbox_busy", "message": "an update holds the machine" } }))
        }
        ("POST", ["sandboxes", id, "stop"]) if !s.stop_delay.is_zero() && s.sandboxes.get(*id).is_some_and(|sb| sb["state"] != "updating") => {
            let delay = s.stop_delay;
            drop(s);
            std::thread::sleep(delay);
            let mut s = shared.lock().unwrap();
            let sb = s.sandboxes.get_mut(*id).unwrap();
            sb["state"] = json!("stopped");
            reply(&mut conn, 200, &json!({ "sandbox": sb.clone() }))
        }
        ("POST", ["sandboxes", id, "stop"]) => match s.sandboxes.get_mut(*id) {
            // boat.dev's work on it holds the machine.
            Some(sb) if sb["state"] == "updating" => reply(&mut conn, 409, &json!({ "error": { "code": "sandbox_busy", "message": "an update holds the machine" } })),
            // Made without snapshots: a stop erases it.
            Some(sb) if sb["snapshots"] == false => {
                sb["state"] = json!("stopped");
                let erased = sb.clone();
                s.sandboxes.remove(*id);
                reply(&mut conn, 200, &json!({ "sandbox": erased }))
            }
            Some(sb) => {
                sb["state"] = json!("stopped");
                reply(&mut conn, 200, &json!({ "sandbox": sb.clone() }))
            }
            None => reply(&mut conn, missing, &not_found),
        },
        ("DELETE", ["sandboxes", id]) => {
            if headers.get("x-ascii-confirm-delete").map(String::as_str) != Some(*id) {
                return reply(&mut conn, 400, &json!({ "error": { "code": "confirm_delete", "message": "confirm the id" } }));
            }
            if s.delete_hangs {
                drop(s);
                std::thread::sleep(Duration::from_secs(30));
                return reply(&mut conn, 200, &Value::Null);
            }
            if s.delete_busy > 0 {
                s.delete_busy -= 1;
                return reply(&mut conn, 503, &json!({ "error": { "code": "unavailable", "message": "busy" } }));
            }
            let answer = if s.deletes_before_answer > 0 {
                s.deletes_before_answer -= 1;
                None
            } else {
                s.delete_answer
            };
            match answer {
                Some(500) => return reply(&mut conn, 500, &json!({ "error": { "code": "internal", "message": "try later" } })),
                Some(status) => {
                    s.sandboxes.remove(*id);
                    return reply(&mut conn, status, &not_found);
                }
                None => {}
            }
            let current = s.sandboxes.get(*id).map(|sb| sb["state"].as_str().unwrap_or("").to_owned());
            match current {
                None => reply(&mut conn, missing, &not_found),
                // Active (boat.dev's update among it): stopped first.
                Some(state) if ["ready", "running", "idle", "updating"].contains(&state.as_str()) => {
                    reply(&mut conn, 409, &json!({ "error": { "code": "sandbox_running", "message": "stop it first" } }))
                }
                Some(_) => {
                    s.sandboxes.remove(*id);
                    reply(&mut conn, 200, &Value::Null)
                }
            }
        }
        _ => reply(&mut conn, 404, &json!({ "error": { "code": "route_not_found" } })),
    }
}

/// A ustar entry: `kind` b'0' file, b'5' folder, b'2' link.
fn entry(out: &mut Vec<u8>, name: &str, kind: u8, data: &[u8], link: &str) {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..107].copy_from_slice(b"0000644");
    h[108..115].copy_from_slice(b"0000000");
    h[116..123].copy_from_slice(b"0000000");
    let len = data.len();
    h[124..135].copy_from_slice(format!("{len:011o}").as_bytes());
    h[136..147].copy_from_slice(b"00000000000");
    h[156] = kind;
    h[157..157 + link.len()].copy_from_slice(link.as_bytes());
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    out.extend_from_slice(&h);
    out.extend_from_slice(data);
    out.resize(out.len() + (512 - data.len() % 512) % 512, 0);
}

fn packed(entries: impl FnOnce(&mut Vec<u8>)) -> String {
    let mut tar = Vec::new();
    entries(&mut tar);
    tar.resize(tar.len() + 1024, 0);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    base64::engine::general_purpose::STANDARD.encode(gz.finish().unwrap())
}

fn scratch(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("pill-sandbox-boat-{name}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn describe_answers_at_once_without_a_key_or_the_network() {
    let mut cmd = Command::new(BIN);
    cmd.arg("describe").env_clear().env("BOAT_API_URL", "http://127.0.0.1:9").stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
    let out = run(cmd, None);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert!(out.took < Duration::from_secs(2));
    assert_eq!(out.json["api"], 1);
    assert_eq!(out.json["name"], "boat.dev");
    assert_eq!(out.json["secrets"], json!(["BOAT_API_KEY"]));
    assert_eq!(out.json["setup_url"], "https://boat.dev/dashboard");
    assert_eq!(
        out.json["fields"],
        json!({ "active_count": true, "live_sandboxes": true, "owning_thread": true, "image": false, "age": true, "resources": true, "stop_action": true, "warm_bases": true })
    );
    // v1.1: what a thread's sandbox needs, outside `fields` (a v1 hub
    // refuses a field it does not know), and `create`'s new options.
    assert_eq!(out.json["capabilities"], json!({ "endpoint": true, "resume": true, "renew": true, "daemon": true, "upload_tar": true }));
    assert_eq!(out.json["create"], json!(["project", "ttl", "from", "inbound", "isolated", "size", "job", "ephemeral", "endpoint_port"]));
}

#[test]
fn unknown_commands_are_json_errors() {
    let mock = Mock::start();
    for args in [vec!["warm"], vec!["warm", "bogus"], vec!["warm", "--", "sbx_1"]] {
        let out = mock.run(&args);
        assert_eq!(out.code, 2, "{args:?}");
        assert!(out.json["error"]["code"].is_string() && out.json["error"]["message"].is_string());
    }
    let out = mock.run(&["pill-conformance-unknown"]);
    assert_ne!(out.code, 0);
    assert!(out.json["error"]["code"].is_string() && out.json["error"]["message"].is_string());
    let out = mock.run(&[]);
    assert_ne!(out.code, 0);
    assert!(out.json["error"].is_object());
    // Nothing reached the API for any of them.
    assert!(mock.state.lock().unwrap().seen.is_empty());
}

#[test]
fn ids_and_arguments_are_checked_before_anything_is_asked() {
    let mock = Mock::start();
    for args in [
        vec!["status", "--", "-rf"],
        vec!["status", "--", "a\nb"],
        vec!["status", "--", "a\rb"],
        vec!["status", "sbx_1"],
        vec!["status", "--"],
        vec!["exec", "--", "sbx_1"],
        vec!["destroy", "--", "-x"],
        vec!["sync", "--", "sbx_1"],
        vec!["create", "--image", "default"],
        vec!["create", "--image", "default", "--thread", "t", "--bogus", "x"],
        vec!["list", "--cursor"],
        vec!["endpoint", "--", "sbx_1"],
        vec!["endpoint", "--port", "80"],
        vec!["endpoint", "--", "-x", "--port", "80"],
        vec!["endpoint", "--", "sbx_1", "--port", "80", "--public", "--public"],
        vec!["endpoint", "--", "sbx_1", "--port", "80", "--host", "x"],
        vec!["resume", "--", "sbx_1", "extra"],
        vec!["resume", "sbx_1"],
        vec!["warm", "save", "--", "sbx_1"],
        vec!["warm", "save", "--name", "b"],
        vec!["warm", "delete"],
        vec!["warm", "delete", "--name", "a", "--id", "7417be09-d419-4ae0-b3fc-7f04a5a71ef1"],
        vec!["warm", "list", "--cursor"],
        vec!["create", "--image", "default", "--thread", "t", "--isolated", "--isolated"],
        vec!["create", "--image", "default", "--thread", "t", "--isolated", "yes"],
        vec!["create", "--image", "default", "--thread", "t", "--ephemeral", "--ephemeral"],
        vec!["create", "--image", "default", "--thread", "t", "--ephemeral", "yes"],
    ] {
        let out = mock.run(&args);
        assert_eq!(out.code, 2, "{args:?}: {}", out.stdout);
        assert_eq!(out.json["error"]["code"], "bad_args", "{args:?}");
    }
    // A value out of range is `invalid_input`, exit 2 too.
    for args in [
        vec!["endpoint", "--", "sbx_1", "--port", "0"],
        vec!["endpoint", "--", "sbx_1", "--port", "70000"],
        vec!["endpoint", "--", "sbx_1", "--port", "http"],
        vec!["endpoint", "--port", "-1", "--", "sbx_1"],
        vec!["warm", "save", "--name", "Bad_Name", "--", "sbx_1"],
        vec!["warm", "save", "--name", "latest", "--", "sbx_1"],
        vec!["warm", "delete", "--name", "../x"],
        vec!["warm", "delete", "--id", "not-an-id"],
        vec!["create", "--image", "default", "--thread", "t", "--inbound", "closed"],
        vec!["create", "--image", "default", "--thread", "t", "--from", "../etc"],
    ] {
        let out = mock.run(&args);
        assert_eq!(out.code, 2, "{args:?}: {}", out.stdout);
        assert_eq!(out.json["error"]["code"], "invalid_input", "{args:?}");
    }
    assert!(mock.state.lock().unwrap().seen.is_empty());
}

#[test]
fn count_and_list_follow_pages_with_the_declared_fields() {
    let mock = Mock::start();
    mock.add("sbx_a", "running", "large", json!({ "pill.thread": "thr_1", "pill.project": "web" }));
    mock.add("sbx_b", "provisioning", "small", json!({}));
    mock.add("sbx_c", "archived", "default", json!({}));
    mock.add("sbx_d", "idle", "mystery", json!({ "pill.thread": "thr_2" }));
    let out = mock.run(&["count"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "active": 3 }));

    let first = mock.run(&["list"]);
    assert_eq!(first.code, 0);
    assert_eq!(first.json["next"], "p2");
    let item = &first.json["sandboxes"][0];
    assert_eq!(item["id"], "sbx_a");
    assert_eq!(item["thread"], "thr_1");
    assert_eq!(item["project"], "web");
    assert_eq!((item["vcpu"].as_u64(), item["mem_gb"].as_u64()), (Some(8), Some(16)));
    assert!(item.get("cpu").is_none() && item.get("ram_gb").is_none(), "a size is capacity, not live use");
    assert!(item["up_s"].as_u64().unwrap() > 0);
    assert!(item.get("sshEndpoint").is_none() && item.get("image").is_none());

    let second = mock.run(&["list", "--cursor", "p2"]);
    assert_eq!(second.code, 0);
    assert!(second.json["next"].is_null());
    let ids: Vec<&str> = second.json["sandboxes"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
    // Archived ones are not live, even from a server that ignores `state=`.
    assert_eq!(ids, vec!["sbx_b", "sbx_d"]);
    let d = &second.json["sandboxes"][1];
    assert!(d.get("vcpu").is_none() && d.get("mem_gb").is_none(), "an unknown size reports no resources");

    // Every page of `count` and `list` asks for active ones alone.
    let lists: Vec<String> = mock.state.lock().unwrap().seen.iter().filter(|(m, t, _, _)| m == "GET" && t.contains("/sandboxes?")).map(|(_, t, _, _)| t.clone()).collect();
    assert_eq!(lists.len(), 4, "{lists:?}");
    for t in &lists {
        assert!(t.contains("limit=200") && t.contains(ACTIVE_FILTER), "{t}");
    }
    assert!(lists.iter().any(|t| t.contains("cursor=p2")), "{lists:?}");
}

#[test]
fn the_server_filters_by_state_and_names_are_shown() {
    let mock = Mock::start();
    mock.state.lock().unwrap().honors_state = true;
    mock.add("sbx_a", "archived", "large", json!({}));
    mock.add("sbx_b", "running", "default", json!({}));
    mock.add("sbx_c", "stopped", "small", json!({}));
    mock.state.lock().unwrap().sandboxes.get_mut("sbx_b").unwrap()["name"] = json!("nightly-build");
    let out = mock.run(&["count"]);
    assert_eq!(out.json, json!({ "active": 1 }));
    let listed = mock.run(&["list"]);
    assert_eq!(listed.code, 0, "{}", listed.stdout);
    assert!(listed.json["next"].is_null());
    let items = listed.json["sandboxes"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], "sbx_b");
    assert_eq!(items[0]["name"], "nightly-build");
    assert_eq!((items[0]["vcpu"].as_u64(), items[0]["mem_gb"].as_u64()), (Some(4), Some(8)));
}

#[test]
fn the_key_is_never_printed() {
    let mock = Mock::start();
    mock.state.lock().unwrap().leaky = true;
    for args in [vec!["count"], vec!["list"], vec!["status", "--", "sbx_1"], vec!["destroy", "--", "sbx_1"]] {
        let out = mock.run(&args);
        assert_ne!(out.code, 0, "{args:?}");
        assert!(out.json["error"]["message"].as_str().unwrap().contains("[redacted]"), "{}", out.stdout);
    }
}

#[test]
fn a_wrong_or_missing_key_is_told() {
    let mock = Mock::start();
    let out = mock.run_with(&["count"], None, &[("BOAT_API_KEY", "boat_wrong_key"), ("PILL_SANDBOX_CREDENTIAL", "boat_wrong_key")]);
    assert_eq!(out.code, 1);
    assert_eq!(out.json["error"]["code"], "unauthorized");
    assert!(!out.stdout.contains("boat_wrong_key"));

    let mut cmd = Command::new(BIN);
    cmd.arg("count").env_clear().env("BOAT_API_URL", &mock.url).stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
    let out = run(cmd, None);
    assert_eq!(out.code, 1);
    assert_eq!(out.json["error"]["code"], "no_credential");

    // The key under pill's own name alone is enough.
    let mut cmd = Command::new(BIN);
    cmd.arg("count").env_clear().env("BOAT_API_URL", &mock.url).env("PILL_SANDBOX_CREDENTIAL", TOKEN).stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
    let out = run(cmd, None);
    assert_eq!(out.code, 0, "{}", out.stdout);
}

#[test]
fn a_full_lifecycle() {
    let mock = Mock::start();
    mock.state.lock().unwrap().packed = packed(|t| {
        entry(t, "./", b'5', b"", "");
        entry(t, "./src/", b'5', b"", "");
        entry(t, "./src/main.rs", b'0', b"fn main() {}\n", "");
        entry(t, "./README", b'0', b"hello", "");
        entry(t, "./src/link", b'2', b"", "main.rs");
    });

    let made = mock.run(&["create", "--image", "large", "--thread", "pill-conformance", "--project", "web"]);
    assert_eq!(made.code, 0, "{}", made.stdout);
    // The size it started at is said, as the spec's optional `image`.
    assert_eq!(made.json, json!({ "id": "sbx_1", "state": "running", "image": "large" }));
    {
        let s = mock.state.lock().unwrap();
        let (_, _, body, _) = s.seen.iter().find(|(m, t, _, _)| m == "POST" && t.ends_with("/sandboxes")).unwrap();
        assert_eq!(body["type"], "large");
        // No `--ttl`: the plugin's default, `THREAD_TTL_S` (24 h).
        assert_eq!(body["ttlSeconds"], 86400);
        assert_eq!(body["labels"], json!({ "pill.thread": "pill-conformance", "pill.project": "web", "pill.lifetime": "thread" }));
        // Once up, its work folder is made (asked again after the 409).
        let mkdirs: Vec<&Value> = s.seen.iter().filter(|(m, t, b, _)| m == "POST" && t.ends_with("/sbx_1/commands") && b["command"] == "mkdir -p /home/user/work").map(|(_, _, b, _)| b).collect();
        assert_eq!(mkdirs.len(), 2);
        assert!(mkdirs[1].get("cwd").is_none());
    }
    // An image that is not a size is a default sandbox, and says so.
    let other = mock.run(&["create", "--image", "default", "--thread", "t2"]);
    assert_eq!(other.json, json!({ "id": "sbx_2", "state": "running", "image": "default" }));
    assert_eq!(mock.state.lock().unwrap().sandboxes["sbx_2"]["type"], "default");
    let other = mock.run(&["create", "--image", "ubuntu:24.04", "--thread", "t3"]);
    assert_eq!(other.json["image"], "default", "{}", other.stdout);
    assert_eq!(mock.state.lock().unwrap().sandboxes[other.json["id"].as_str().unwrap()]["type"], "default");
    // A time to live, as pill asks a job's: kept within boat.dev's bounds.
    for (asked, kept) in [("22500", 22500), ("60", 600), ("999999", 28800)] {
        let made = mock.run(&["create", "--image", "default", "--thread", "t4", "--ttl", asked]);
        let id = made.json["id"].as_str().unwrap().to_owned();
        let s = mock.state.lock().unwrap();
        let (_, _, body, _) = s.seen.iter().rev().find(|(m, t, _, _)| m == "POST" && t.ends_with("/sandboxes")).unwrap();
        assert_eq!((body["ttlSeconds"].as_u64(), id.is_empty()), (Some(kept), false), "{asked}");
    }
    assert_eq!(mock.run(&["create", "--image", "default", "--thread", "t5", "--ttl", "soon"]).code, 2);

    let status = mock.run(&["status", "--", "sbx_1"]);
    assert_eq!(status.json, json!({ "id": "sbx_1", "state": "running" }));
    // Deleted but still answered: gone (not_found), never stopped (X3).
    mock.state.lock().unwrap().sandboxes.insert("sbx_deleted".into(), json!({ "id": "sbx_deleted", "state": "deleted", "type": "default" }));
    let gone = mock.run(&["status", "--", "sbx_deleted"]);
    assert_eq!((gone.code, gone.json["error"]["code"].as_str()), (1, Some("not_found")), "{}", gone.stdout);
    mock.state.lock().unwrap().sandboxes.remove("sbx_deleted");
    {
        let mut s = mock.state.lock().unwrap();
        // Every create sent its own key (three, and three with a time to live).
        assert_eq!(s.keys.len(), 6);
        assert!(s.keys.iter().all(|k| k.as_deref().is_some_and(|k| k.starts_with("pill-") && k.len() == 37)));
        assert!(s.keys[0] != s.keys[1] && s.keys[1] != s.keys[2]);
        // The next command finds the sandbox still being made.
        s.refused_once = false;
        s.seen.clear();
    }

    // stdin, stdout, stderr and the exit code pass through; the first try
    // finds the sandbox still being made and is asked again.
    let ran = mock.run_with(&["exec", "--", "sbx_1", "sh", "-c", "echo out; echo err >&2; exit 7"], Some(b"from stdin"), &[]);
    assert_eq!(ran.code, 7, "{} / {}", ran.stdout, ran.stderr);
    assert_eq!(ran.stdout, "out\nfrom stdin");
    assert_eq!(ran.stderr, "err\n");
    {
        let s = mock.state.lock().unwrap();
        let commands: Vec<&Value> = s.seen.iter().filter(|(m, t, _, _)| m == "POST" && t.ends_with("/commands")).map(|(_, _, b, _)| b).collect();
        assert_eq!(commands.len(), 2, "asked again after the 409");
        assert_eq!(commands[1]["command"], format!("{IN_WORK}sh -c 'echo out; echo err >&2; exit 7'"));
        assert_eq!(commands[1]["stdin"], "from stdin");
        // The work folder is made and entered in the line itself: no `cwd`,
        // which fails when `create` returned before the folder was made.
        assert!(commands[1].get("cwd").is_none());
        assert!(commands[1]["timeoutSeconds"].as_u64().unwrap() <= 115);
    }
    let plain = mock.run(&["exec", "--", "sbx_1", "true"]);
    assert_eq!((plain.code, plain.stdout.as_str()), (0, ""));
    // Past its time: 124, as `timeout` exits, whether boat.dev says so in
    // a 200 or in its 408 with the output so far.
    let slow = mock.run(&["exec", "--", "sbx_1", "slow"]);
    assert_eq!(slow.code, 124);
    assert!(slow.stderr.contains("stopped"));
    let slow = mock.run(&["exec", "--", "sbx_1", "slow408"]);
    assert_eq!(slow.code, 124, "{} / {}", slow.stdout, slow.stderr);
    assert_eq!(slow.stdout, "partial");
    assert!(slow.stderr.starts_with("so far") && slow.stderr.contains("stopped"), "{}", slow.stderr);
    // A signal is a failure, never 0.
    assert_eq!(mock.run(&["exec", "--", "sbx_1", "sig"]).code, 137);
    // A 503 may have run it: it is not asked again.
    mock.state.lock().unwrap().busy_once = true;
    let busy = mock.run(&["exec", "--", "sbx_1", "touch", "x"]);
    assert_eq!(busy.code, 1);
    assert_eq!(busy.json["error"]["code"], "unavailable");
    {
        let s = mock.state.lock().unwrap();
        assert_eq!(s.seen.iter().filter(|(_, _, b, _)| b["command"] == format!("{IN_WORK}touch x")).count(), 1);
        assert_eq!(s.seen.iter().filter(|(m, t, _, _)| m == "POST" && t.ends_with("/commands")).count(), 2 + 1 + 1 + 1 + 1 + 1);
    }

    let to = scratch("sync");
    let synced = mock.run(&["sync", "--to", to.join("work").to_str().unwrap(), "--", "sbx_1"]);
    assert_eq!(synced.code, 0, "{}", synced.stdout);
    assert_eq!(synced.json["bytes"], 13 + 5);
    assert_eq!(std::fs::read_to_string(to.join("work/src/main.rs")).unwrap(), "fn main() {}\n");
    assert_eq!(std::fs::read_to_string(to.join("work/README")).unwrap(), "hello");
    assert_eq!(std::fs::read_link(to.join("work/src/link")).unwrap(), Path::new("main.rs"));

    // A packing that ran too long, failed, or was cut is never a sync.
    for (status, answer) in [
        (200, json!({ "stdout": "", "stderr": "", "exitCode": null, "timedOut": true })),
        (408, json!({ "code": "command_timeout", "message": "timed out", "stdout": "H4sI", "stderr": "" })),
        (200, json!({ "stdout": "H4sI", "stderr": "tar: ./x: file vanished", "exitCode": 2 })),
        (200, json!({ "stdout": "H4sI", "stderr": "", "exitCode": 0, "stdoutTruncated": true })),
    ] {
        mock.state.lock().unwrap().sync_answer = Some((status, answer.clone()));
        let out = mock.run(&["sync", "--to", to.join("other").to_str().unwrap(), "--", "sbx_1"]);
        assert_eq!(out.code, 1, "{answer}: {}", out.stdout);
        assert_eq!(out.json["error"]["code"], "sync_failed", "{answer}");
    }
    mock.state.lock().unwrap().sync_answer = None;
    let _ = std::fs::remove_dir_all(&to);

    // Running: it is stopped first, then deleted. Again: still destroyed.
    for _ in 0..2 {
        let gone = mock.run(&["destroy", "--", "sbx_1"]);
        assert_eq!(gone.code, 0, "{}", gone.stdout);
        assert_eq!(gone.json, json!({ "id": "sbx_1", "state": "destroyed" }));
    }
    let s = mock.state.lock().unwrap();
    assert!(!s.sandboxes.contains_key("sbx_1"));
    assert!(s.seen.iter().any(|(m, t, _, _)| m == "POST" && t.ends_with("/sbx_1/stop")));
    assert!(s.seen.iter().filter(|(m, _, _, _)| m == "DELETE").all(|(_, t, _, confirm)| t.ends_with(confirm.as_deref().unwrap())));
    drop(s);
    let after = mock.run(&["status", "--", "sbx_1"]);
    assert_eq!(after.code, 1);
    assert_eq!(after.json["error"]["code"], "not_found");
}

#[test]
fn stop_and_kill() {
    let mock = Mock::start();
    mock.add("sbx_s", "running", "default", json!({}));
    mock.state.lock().unwrap().refused_once = true;
    let out = mock.run(&["stop", "--", "sbx_s"]);
    assert_eq!(out.json, json!({ "id": "sbx_s", "state": "stopped" }));
    assert_eq!(mock.run(&["status", "--", "sbx_s"]).json["state"], "stopped");
    // Killing one that is gone is still stopped.
    let out = mock.run(&["kill", "--", "sbx_gone"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_gone", "state": "stopped" })));
    let out = mock.run(&["stop", "--", "sbx_gone"]);
    assert_eq!(out.json["error"]["code"], "not_found");

    // boat.dev's 410 for one deleted is gone too.
    mock.state.lock().unwrap().gone_410 = true;
    let out = mock.run(&["kill", "--", "sbx_gone"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_gone", "state": "stopped" })));
    let out = mock.run(&["destroy", "--", "sbx_gone"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_gone", "state": "destroyed" })));
    let out = mock.run(&["stop", "--", "sbx_gone"]);
    assert_eq!(out.json["error"]["code"], "not_found");
}

#[test]
fn a_count_cut_short_is_an_error_not_a_smaller_number() {
    let mock = Mock::start();
    mock.state.lock().unwrap().endless = true;
    let out = mock.run_with(&["count"], None, &[("PILL_SANDBOX_BOAT_DEADLINE_MS", "400")]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert_eq!(out.json["error"]["code"], "timeout");
    assert!(out.took < Duration::from_secs(3));
}

#[test]
fn sync_never_writes_outside_its_folder() {
    let mock = Mock::start();
    mock.add("sbx_x", "running", "default", json!({}));
    mock.state.lock().unwrap().refused_once = true;
    let base = scratch("unsafe");
    let to = base.join("work");
    for (name, archive) in [
        ("dotdot", packed(|t| entry(t, "../evil", b'0', b"pwned", ""))),
        ("deep", packed(|t| entry(t, "./a/../../evil", b'0', b"pwned", ""))),
        ("absolute", packed(|t| entry(t, "/tmp/pill-sandbox-boat-evil", b'0', b"pwned", ""))),
    ] {
        mock.state.lock().unwrap().packed = archive;
        let out = mock.run(&["sync", "--to", to.to_str().unwrap(), "--", "sbx_x"]);
        assert_eq!(out.code, 1, "{name}: {}", out.stdout);
        assert_eq!(out.json["error"]["code"], "sync_failed", "{name}");
        assert!(!base.join("evil").exists(), "{name}");
    }
    assert!(!Path::new("/tmp/pill-sandbox-boat-evil").exists());

    // A link out is not made, and nothing is written through a link.
    mock.state.lock().unwrap().packed = packed(|t| {
        entry(t, "out", b'2', b"", "/etc");
        entry(t, "up", b'2', b"", "../..");
        entry(t, "ok.txt", b'0', b"fine", "");
    });
    let out = mock.run(&["sync", "--to", to.to_str().unwrap(), "--", "sbx_x"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!((out.json["bytes"].as_u64(), out.json["skipped"].as_u64()), (Some(4), Some(2)));
    assert!(std::fs::symlink_metadata(to.join("out")).is_err());
    assert!(std::fs::symlink_metadata(to.join("up")).is_err());

    #[cfg(unix)]
    {
        std::fs::create_dir_all(base.join("outside")).unwrap();
        std::os::unix::fs::symlink(base.join("outside"), to.join("planted")).unwrap();
        mock.state.lock().unwrap().packed = packed(|t| entry(t, "planted/evil", b'0', b"pwned", ""));
        let out = mock.run(&["sync", "--to", to.to_str().unwrap(), "--", "sbx_x"]);
        assert_eq!(out.code, 1, "{}", out.stdout);
        assert!(!base.join("outside/evil").exists());
    }

    // An empty work folder is zero bytes.
    mock.state.lock().unwrap().packed = packed(|_| {});
    let out = mock.run(&["sync", "--to", base.join("empty").to_str().unwrap(), "--", "sbx_x"]);
    assert_eq!((out.code, out.json["bytes"].as_u64()), (0, Some(0)));
    let _ = std::fs::remove_dir_all(&base);
}

fn bodies(mock: &Mock, method: &str, suffix: &str) -> Vec<Value> {
    mock.state.lock().unwrap().seen.iter().filter(|(m, t, _, _)| m == method && t.split('?').next().unwrap().ends_with(suffix)).map(|(_, _, b, _)| b.clone()).collect()
}

#[test]
fn endpoint_is_private_unless_asked_public() {
    let mock = Mock::start();
    mock.add("sbx_e", "running", "default", json!({}));
    // Private by default: localhost, token-gated, the URL on stdout alone.
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "41932"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "url": format!("https://sbx_e-41932.on.boat.dev?_token={URL_TOKEN}"), "port": 41932, "public": false }));
    assert!(out.stderr.is_empty());
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_e/host"), vec![json!({ "port": 41932, "localhost": true, "public": false })]);
    // Its options may come before `--` too.
    let out = mock.run(&["endpoint", "--port", "3000", "--", "sbx_e"]);
    assert_eq!((out.code, out.json["port"].as_u64(), out.json["public"].as_bool()), (0, Some(3000), Some(false)));

    // `--public`: an ungated URL, for a dev preview.
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "3000", "--public"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "url": "https://sbx_e-3000.on.boat.dev", "port": 3000, "public": true }));
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_e/host").last().unwrap(), &json!({ "port": 3000, "localhost": true, "public": true }));

    // A port asked private that comes back public is never handed on.
    mock.state.lock().unwrap().host_forced_public = true;
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8080"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_private")), "{}", out.stdout);
    assert!(!out.stdout.contains("on.boat.dev"));
    mock.state.lock().unwrap().host_forced_public = false;

    // An error that holds a token URL is scrubbed of the token.
    mock.state.lock().unwrap().host_leak = true;
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "1"]);
    assert_eq!(out.code, 1);
    assert!(!out.stdout.contains(URL_TOKEN) && !out.stderr.contains(URL_TOKEN), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("_token=[redacted]"), "{}", out.stdout);
    mock.state.lock().unwrap().host_leak = false;

    let out = mock.run(&["endpoint", "--", "sbx_none", "--port", "80"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_found")));
}

#[test]
fn the_trial_keeps_a_thread_s_sandbox_two_hours_and_refuses_a_longer_job() {
    let mock = Mock::start();
    mock.state.lock().unwrap().trial = true;
    // A thread's (no `--ttl`): refused at 24 h, then asked at 2 h under a new key.
    let out = mock.run(&["create", "--image", "small", "--thread", "thr_t"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    let asked: Vec<Value> = bodies(&mock, "POST", "/sandboxes").iter().map(|b| b["ttlSeconds"].clone()).collect();
    assert_eq!(asked, [json!(86400), json!(7200)]);
    let keys = mock.state.lock().unwrap().keys.clone();
    assert!(keys.len() == 2 && keys[0].is_some() && keys[0] != keys[1], "{keys:?}");
    // A job's `--ttl` past the trial's is never cut short: the refusal is passed on.
    let out = mock.run(&["create", "--image", "small", "--thread", "thr_j", "--ttl", "22500"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("trial_auto_stop_required")), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes").len(), 3, "asked once, not again");
    // One within the trial's is made as asked.
    let out = mock.run(&["create", "--image", "small", "--thread", "thr_k", "--ttl", "3600"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes").last().unwrap()["ttlSeconds"], 3600);
}

#[test]
fn resume_moves_a_thread_s_auto_stop_on_and_never_a_job_s() {
    let mock = Mock::start();
    mock.add("sbx_t", "archived", "default", json!({ "pill.thread": "thr_1", "pill.lifetime": "thread" }));
    mock.add("sbx_j", "archived", "default", json!({ "pill.thread": "thr_1" }));
    let extend = json!({ "ttlSeconds": 86400, "extendOnly": true });
    // A thread's, woken: its auto-stop moved a day on, never earlier.
    let out = mock.run(&["resume", "--", "sbx_t"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_t", "state": "running" })), "{}", out.stdout);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_t"), vec![extend.clone()]);
    // Found running already: moved on again.
    assert_eq!(mock.run(&["resume", "--", "sbx_t"]).code, 0);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_t").len(), 2);
    assert_eq!(out.stderr, "", "moved: nothing to warn of");
    // A kept job's sandbox keeps the time its job asked.
    let out = mock.run(&["resume", "--", "sbx_j"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert!(bodies(&mock, "PATCH", "/sandboxes/sbx_j").is_empty());
    // A refused move never fails the wake, and is warned of.
    mock.state.lock().unwrap().patch_fails = true;
    mock.state.lock().unwrap().sandboxes.get_mut("sbx_t").unwrap()["state"] = json!("archived");
    let out = mock.run(&["resume", "--", "sbx_t"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_t", "state": "running" })), "{}", out.stdout);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_t").len(), 3);
    assert!(out.stderr.starts_with("warning: sandbox sbx_t's auto-stop was not moved on: boat.dev answered 500"), "{}", out.stderr);
}

/// Where each request was in the order boat.dev saw them.
fn at(mock: &Mock, method: &str, suffix: &str) -> Vec<usize> {
    mock.state.lock().unwrap().seen.iter().enumerate().filter(|(_, (m, t, _, _))| m == method && t.split('?').next().unwrap().ends_with(suffix)).map(|(i, _)| i).collect()
}

#[test]
fn resume_moves_a_kept_job_s_auto_stop_by_the_keep_alive_time_pill_asks() {
    let mock = Mock::start();
    let job = json!({ "pill.thread": "thr_1" });
    let extend = |ttl: u64| json!({ "ttlSeconds": ttl, "extendOnly": true });
    let resume = |id: &str, ttl: &str| mock.run_with(&["resume", "--", id], None, &[("PILL_SANDBOX_TTL_S", ttl)]);
    // A kept job's sandbox reused while it runs: moved by the time asked.
    mock.add("sbx_j", "running", "default", job.clone());
    let out = resume("sbx_j", "5400");
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_j", "state": "running" })), "{}", out.stdout);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_j"), vec![extend(5400)]);
    assert!(bodies(&mock, "POST", "/sandboxes/sbx_j/resume").is_empty(), "running: never woken");
    // Held between a `--ttl`'s least and most.
    assert_eq!(resume("sbx_j", "60").code, 0);
    assert_eq!(resume("sbx_j", "999999").code, 0);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_j")[1..], [extend(600), extend(28800)]);
    // Not a number of seconds: no time asked, never a failure.
    for bad in ["soon", "0", "-1"] {
        assert_eq!(resume("sbx_j", bad).code, 0, "{bad}");
    }
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_j").len(), 3);
    // Asked nothing: left as it was.
    assert_eq!(mock.run(&["resume", "--", "sbx_j"]).code, 0);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_j").len(), 3);

    // Woken from stopped: resumed first, then moved.
    mock.add("sbx_w", "archived", "default", job.clone());
    let out = resume("sbx_w", "4500");
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_w/resume"), vec![json!({})]);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_w"), vec![extend(4500)]);
    assert!(at(&mock, "POST", "/sandboxes/sbx_w/resume")[0] < at(&mock, "PATCH", "/sandboxes/sbx_w")[0], "moved once it runs");

    // A thread's keeps its day, whatever is asked.
    mock.add("sbx_t", "archived", "default", json!({ "pill.thread": "thr_1", "pill.lifetime": "thread" }));
    assert_eq!(resume("sbx_t", "4500").code, 0);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_t"), vec![extend(86400)]);

    // A refused move never fails the reuse.
    mock.state.lock().unwrap().patch_fails = true;
    let out = resume("sbx_j", "5400");
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_j", "state": "running" })), "{}", out.stdout);
}

#[test]
fn resume_asks_the_trial_s_most_when_a_longer_keep_alive_is_refused() {
    let mock = Mock::start();
    mock.state.lock().unwrap().trial = true;
    let extend = |ttl: u64| json!({ "ttlSeconds": ttl, "extendOnly": true });
    mock.add("sbx_j", "running", "default", json!({ "pill.thread": "thr_1" }));
    // Past the trial's 2 h: refused, then asked once at 2 h.
    let out = mock.run_with(&["resume", "--", "sbx_j"], None, &[("PILL_SANDBOX_TTL_S", "22500")]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_j"), vec![extend(22500), extend(7200)]);
    assert_eq!(out.stderr, "", "taken at the trial's most: nothing to warn of");
    assert_eq!(mock.state.lock().unwrap().sandboxes["sbx_j"]["ttlSeconds"], 7200);
    // Within it: asked once, as asked.
    assert_eq!(mock.run_with(&["resume", "--", "sbx_j"], None, &[("PILL_SANDBOX_TTL_S", "4500")]).code, 0);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_j")[2..], [extend(4500)]);
    // A thread's day too.
    mock.add("sbx_t", "running", "default", json!({ "pill.thread": "thr_1", "pill.lifetime": "thread" }));
    assert_eq!(mock.run(&["resume", "--", "sbx_t"]).code, 0);
    assert_eq!(bodies(&mock, "PATCH", "/sandboxes/sbx_t"), vec![extend(86400), extend(7200)]);
}

#[test]
fn resume_wakes_a_stopped_sandbox() {
    let mock = Mock::start();
    mock.add("sbx_r", "archived", "default", json!({}));
    let out = mock.run(&["resume", "--", "sbx_r"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_r", "state": "running" }));
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_r/resume"), vec![json!({})]);
    // Polled from `resuming` until `running`.
    assert!(bodies(&mock, "GET", "/sandboxes/sbx_r").len() >= 2);
    assert_eq!(mock.state.lock().unwrap().sandboxes["sbx_r"]["state"], "running");

    // Running already: running, and nothing is asked of boat.dev.
    let out = mock.run(&["resume", "--", "sbx_r"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_r", "state": "running" })), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_r/resume").len(), 1);

    // Its snapshot deleted by boat.dev: `snapshot_expired`.
    mock.add("sbx_old", "archived", "default", json!({}));
    mock.state.lock().unwrap().sandboxes.get_mut("sbx_old").unwrap()["dataExpiredAt"] = json!("2026-11-01T00:00:00Z");
    let out = mock.run(&["resume", "--", "sbx_old"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("snapshot_expired")), "{}", out.stdout);

    // Not there, 404 or 410: `not_found`.
    let out = mock.run(&["resume", "--", "sbx_none"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_found")));
    mock.state.lock().unwrap().gone_410 = true;
    let out = mock.run(&["resume", "--", "sbx_none"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_found")));
    mock.state.lock().unwrap().gone_410 = false;

    // Deleted but still answered: `not_found` (never `failed`), and no wake is asked.
    mock.add("sbx_deleted", "deleted", "default", json!({}));
    let out = mock.run(&["resume", "--", "sbx_deleted"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_found")), "{}", out.stdout);
    assert!(bodies(&mock, "POST", "/sandboxes/sbx_deleted/resume").is_empty());
}

#[test]
fn warm_bases_list_save_and_delete() {
    let mock = Mock::start();
    mock.add("sbx_w", "running", "default", json!({}));
    let out = mock.run(&["warm", "list"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "bases": [], "next": null })), "{}", out.stdout);

    // Saved in the background: `202` and `saving`, polled until ready.
    let out = mock.run(&["warm", "save", "--name", "pill-base", "--", "sbx_w"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "name": "pill-base", "id": "7417be09-d419-4ae0-b3fc-7f04a5a71ef1", "gb": 5.12, "saved_at": 1_796_083_200_000u64 }));
    assert_eq!(bodies(&mock, "POST", "/saved-snapshots"), vec![json!({ "sandboxId": "sbx_w", "name": "pill-base" })]);
    assert!(!bodies(&mock, "GET", "/saved-snapshots/pill-base").is_empty());

    // Saved at once (`201`, `ready`): nothing to poll.
    mock.state.lock().unwrap().save_sync = true;
    let out = mock.run(&["warm", "save", "--name", "quick", "--", "sbx_w"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "name": "quick", "id": "2db50582-716c-424c-817e-9495484f88dd", "gb": 3.0, "saved_at": 1_796_083_200_000u64 }));
    // One look before the save, for a base it would replace; no polling.
    assert_eq!(bodies(&mock, "GET", "/saved-snapshots/quick").len(), 1);
    mock.state.lock().unwrap().save_sync = false;

    // A save that fails is an error, with boat.dev's reason.
    mock.state.lock().unwrap().save_fails = true;
    let out = mock.run(&["warm", "save", "--name", "broken", "--", "sbx_w"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("save_failed")), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("capture failed"));
    mock.state.lock().unwrap().save_fails = false;
    // Of a sandbox that is not there: not found.
    let out = mock.run(&["warm", "save", "--name", "orphan", "--", "sbx_none"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_found")));

    // Listed with sizes and times; a cursor is past the one page.
    let out = mock.run(&["warm", "list"]);
    assert_eq!(out.code, 0);
    assert!(out.json["next"].is_null());
    let bases = out.json["bases"].as_array().unwrap();
    let names: Vec<&str> = bases.iter().map(|b| b["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["broken", "pill-base", "quick"]);
    assert_eq!(bases[0]["state"], "failed");
    assert_eq!(bases[1], json!({ "name": "pill-base", "id": "7417be09-d419-4ae0-b3fc-7f04a5a71ef1", "gb": 5.12, "saved_at": 1_796_083_200_000u64, "state": "ready" }));
    assert!(bases.iter().all(|b| b.get("sourceSandboxId").is_none()));
    let out = mock.run(&["warm", "list", "--cursor", "x"]);
    assert_eq!(out.json, json!({ "bases": [], "next": null }));

    // Deleted by name, and by id; one not there is `not_found`.
    let out = mock.run(&["warm", "delete", "--name", "quick"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "name": "quick", "deleted": true })));
    let out = mock.run(&["warm", "delete", "--id", "7417BE09-D419-4AE0-B3FC-7F04A5A71EF1"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "name": "pill-base", "deleted": true })), "{}", out.stdout);
    assert_eq!(bodies(&mock, "DELETE", "/saved-snapshots/pill-base").len(), 1);
    for args in [vec!["warm", "delete", "--name", "quick"], vec!["warm", "delete", "--id", "2db50582-716c-424c-817e-9495484f88dd"]] {
        let out = mock.run(&args);
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_found")), "{args:?}: {}", out.stdout);
    }
}

#[test]
fn create_from_a_warm_base_and_with_inbound_set() {
    let mock = Mock::start();
    mock.state.lock().unwrap().refused_once = true;
    mock.state.lock().unwrap().snapshots.insert(
        "pill-base".into(),
        json!({ "name": "pill-base", "status": "ready", "snapshotId": "7417be09-d419-4ae0-b3fc-7f04a5a71ef1", "sourceSandboxId": "bx_1", "createdAt": "2026-12-01T00:00:00Z" }),
    );
    // By name: passed as boat.dev's `from`; with no size asked, the base's.
    let out = mock.run(&["create", "--image", "pill-thread", "--thread", "thr_1", "--from", "pill-base", "--inbound", "boat-only"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    // Its size is the base's, so no `image` is said.
    assert_eq!(out.json, json!({ "id": "sbx_1", "state": "running" }));
    let made = bodies(&mock, "POST", "/sandboxes");
    assert_eq!(made[0]["from"], "pill-base");
    assert_eq!(made[0]["network"], json!({ "inbound": "boat-only" }));
    assert!(made[0].get("type").is_none(), "{}", made[0]);
    assert!(bodies(&mock, "GET", "/saved-snapshots").is_empty(), "a name is passed as it is");

    // By id: looked up to its name, since `from` takes names.
    let out = mock.run(&["create", "--image", "large", "--thread", "thr_2", "--from", "7417be09-d419-4ae0-b3fc-7f04a5a71ef1", "--inbound", "open"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert!(out.json.get("image").is_none(), "{}", out.stdout);
    let made = bodies(&mock, "POST", "/sandboxes");
    assert_eq!((&made[1]["from"], &made[1]["type"], &made[1]["network"]), (&json!("pill-base"), &json!("large"), &json!({ "inbound": "open" })));
    assert_eq!(bodies(&mock, "GET", "/saved-snapshots").len(), 1);

    // A base not there: `not_found`, and nothing is made.
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_3", "--from", "nope"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_found")), "{}", out.stdout);
    assert_eq!(mock.state.lock().unwrap().made, 2);

    // Without the new options, the body is what it always was.
    let out = mock.run(&["create", "--image", "small", "--thread", "thr_4"]);
    assert_eq!(out.code, 0);
    assert_eq!(out.json["image"], "small", "{}", out.stdout);
    let plain = bodies(&mock, "POST", "/sandboxes").pop().unwrap();
    assert_eq!(plain, json!({ "type": "small", "ttlSeconds": 86400, "name": "pill-thr_4", "labels": { "pill.thread": "thr_4", "pill.lifetime": "thread" } }));
}

#[test]
fn endpoint_fails_closed() {
    let mock = Mock::start();
    mock.add("sbx_e", "running", "default", json!({}));
    // An answer that says neither `access` nor `isProtected`, with no token,
    // is not private: refused, and its URL never printed.
    mock.state.lock().unwrap().host_bare = true;
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "41932"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_private")), "{}", out.stdout);
    assert!(!out.stdout.contains("on.boat.dev") && !out.stderr.contains("on.boat.dev"));
    // Asked public, the same answer is public.
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "3000", "--public"]);
    assert_eq!((out.code, out.json["public"].as_bool()), (0, Some(true)), "{}", out.stdout);
    mock.state.lock().unwrap().host_bare = false;

    // Not https: a bad answer, the URL not printed.
    mock.state.lock().unwrap().host_http = true;
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "41932"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("bad_answer")), "{}", out.stdout);
    assert!(!out.stdout.contains(URL_TOKEN));
    mock.state.lock().unwrap().host_http = false;

    // `boat-only`, asked by a key that lives in a sandbox: said as it is.
    mock.state.lock().unwrap().sandboxes.get_mut("sbx_e").unwrap()["network"] = json!({ "inbound": "boat-only" });
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "41932"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("inbound_closed")), "{}", out.stdout);
}

/// boat.dev's refusal when the sandbox's address and port are taken.
fn in_use(port: u16) -> Option<String> {
    Some(format!("The sandbox could not relay this port to localhost: port {port}: listen EADDRINUSE: address already in use 192.168.122.33:{port}. Upgrade the sandbox agent, or bind the service to 0.0.0.0."))
}

/// A `GET /sandboxes/{id}/ports` entry.
fn hosted(port: u16, localhost: bool, public: bool) -> Value {
    let url = if public { format!("https://sbx_e-{port}.on.boat.dev") } else { format!("https://sbx_e-{port}.on.boat.dev?_token={URL_TOKEN}") };
    json!({ "port": port, "url": url, "isProtected": !public, "access": if public { "public" } else { "private" }, "localhost": localhost, "title": null, "createdAt": "2026-12-19T08:30:00Z" })
}

fn relay_mock() -> Mock {
    let mock = Mock::start();
    mock.add("sbx_e", "running", "default", json!({}));
    mock
}

#[test]
fn endpoint_recovers_from_localhost_relay_eaddrinuse_via_existing_hosted_port() {
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.relay_refusal = in_use(41932);
        s.hosted = vec![hosted(8088, false, false), hosted(41932, true, false)];
    }
    // The relay is up already: its URL as it is, never re-hosted.
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "41932"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "url": format!("https://sbx_e-41932.on.boat.dev?_token={URL_TOKEN}"), "port": 41932, "public": false }));
    assert!(out.stderr.is_empty());
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_e/host"), vec![json!({ "port": 41932, "localhost": true, "public": false })]);
    assert_eq!(bodies(&mock, "GET", "/sandboxes/sbx_e/ports").len(), 1);

    // Listed with no URL yet (its route not registered): the refusal stands,
    // and nothing is re-hosted without `localhost`.
    mock.state.lock().unwrap().hosted = vec![json!({ "port": 41932, "url": null, "isProtected": true, "access": "private", "localhost": true, "title": null, "createdAt": "2026-12-19T08:30:00Z" })];
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "41932"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("localhost_relay_failed")), "{}", out.stdout);
    assert!(bodies(&mock, "POST", "/host").iter().all(|b| b["localhost"] == true));

    // A private relay asked public: it cannot be made public while it holds
    // the port, so the refusal stands too.
    mock.state.lock().unwrap().hosted = vec![hosted(41932, true, false)];
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "41932", "--public"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("localhost_relay_failed")), "{}", out.stdout);
    assert!(!out.stdout.contains(URL_TOKEN) && !out.stderr.contains(URL_TOKEN));
    assert!(bodies(&mock, "POST", "/host").iter().all(|b| b["localhost"] == true));

    // A public relay asked public is handed on.
    mock.state.lock().unwrap().relay_refusal = in_use(3000);
    mock.state.lock().unwrap().hosted = vec![hosted(3000, true, true)];
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "3000", "--public"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "url": "https://sbx_e-3000.on.boat.dev", "port": 3000, "public": true }));
}

#[test]
fn endpoint_fails_closed_if_existing_hosted_port_is_public_when_private_requested() {
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.relay_refusal = in_use(41932);
        s.hosted = vec![hosted(41932, true, true)];
    }
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "41932"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_private")), "{}", out.stdout);
    assert!(!out.stdout.contains("on.boat.dev") && !out.stderr.contains("on.boat.dev"), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_e/host"), vec![json!({ "port": 41932, "localhost": true, "public": false })]);
}

#[test]
fn endpoint_falls_back_to_localhost_false_for_wildcard_bind_eaddrinuse() {
    let mock = relay_mock();
    mock.state.lock().unwrap().relay_refusal = in_use(8088);
    // A service on `0.0.0.0` holds the address; no relay is listed: hosted
    // again without `localhost`, private.
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8088"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "url": format!("https://sbx_e-8088.on.boat.dev?_token={URL_TOKEN}"), "port": 8088, "public": false }));
    assert!(out.stderr.is_empty());
    assert_eq!(
        bodies(&mock, "POST", "/sandboxes/sbx_e/host"),
        vec![json!({ "port": 8088, "localhost": true, "public": false }), json!({ "port": 8088, "localhost": false, "public": false })]
    );
    assert_eq!(bodies(&mock, "GET", "/sandboxes/sbx_e/ports").len(), 1);

    // Listed without `localhost` (hosted for `0.0.0.0` before): the same.
    mock.state.lock().unwrap().hosted = vec![hosted(8088, false, false), hosted(9000, true, false)];
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8088"]);
    assert_eq!((out.code, out.json["public"].as_bool()), (0, Some(false)), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/host").last().unwrap(), &json!({ "port": 8088, "localhost": false, "public": false }));
    mock.state.lock().unwrap().hosted.clear();

    // `--public` keeps `public` in the second ask.
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8088", "--public"]);
    assert_eq!(out.json, json!({ "url": "https://sbx_e-8088.on.boat.dev", "port": 8088, "public": true }), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/host").last().unwrap(), &json!({ "port": 8088, "localhost": false, "public": true }));

    // An API that lists no ports (404) is asked again without `localhost`.
    mock.state.lock().unwrap().ports_refusal = Some(404);
    let before = bodies(&mock, "POST", "/host").len();
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8088"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/host").len(), before + 2);

    // Any other failure to list: unsure a relay is up, nothing is re-hosted,
    // the refusal given back with no key in it.
    mock.state.lock().unwrap().ports_refusal = Some(500);
    let before = bodies(&mock, "POST", "/host").len();
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8088"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("localhost_relay_failed")), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("EADDRINUSE"));
    assert!(!out.stdout.contains(URL_TOKEN) && !out.stderr.contains(URL_TOKEN));
    assert_eq!(bodies(&mock, "POST", "/host").len(), before + 1);
    mock.state.lock().unwrap().ports_refusal = None;

    // The second ask answered public for a port asked private: refused.
    mock.state.lock().unwrap().host_forced_public = true;
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8088"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_private")), "{}", out.stdout);
    assert!(!out.stdout.contains("on.boat.dev") && !out.stderr.contains("on.boat.dev"));
    mock.state.lock().unwrap().host_forced_public = false;

    // The second ask's error is scrubbed of the key it holds.
    mock.state.lock().unwrap().host_leak = true;
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8088"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("invalid_port")), "{}", out.stdout);
    assert!(!out.stdout.contains(URL_TOKEN) && !out.stderr.contains(URL_TOKEN), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("_token=[redacted]"), "{}", out.stdout);
}

#[test]
fn endpoint_does_not_fallback_on_non_eaddrinuse_localhost_relay_failed() {
    let mock = relay_mock();
    mock.state.lock().unwrap().relay_refusal = Some("The sandbox could not relay this port to localhost. Upgrade the sandbox agent.".into());
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "41932"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("localhost_relay_failed")), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_e/host"), vec![json!({ "port": 41932, "localhost": true, "public": false })]);
    assert!(bodies(&mock, "GET", "/ports").is_empty());
}

#[test]
fn endpoint_fails_closed_on_a_ports_answer_with_no_ports_list() {
    // A `200` with no `ports` array: unsure whether a relay is up, so the
    // first refusal stands, scrubbed, and nothing is re-hosted.
    for answer in [json!({ "ok": true, "type": "port.list" }), json!({ "ok": true, "ports": null }), json!({ "ok": true, "ports": { "41932": true } }), json!({ "ok": true, "ports": "none" })] {
        let mock = relay_mock();
        {
            let mut s = mock.state.lock().unwrap();
            s.relay_refusal = Some(format!("port 41932: listen EADDRINUSE: address already in use; see https://sbx_e-41932.on.boat.dev?_token={URL_TOKEN}"));
            s.ports_answer = Some(answer.clone());
        }
        let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "41932"]);
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("localhost_relay_failed")), "{answer}: {}", out.stdout);
        assert!(out.json["error"]["message"].as_str().unwrap().contains("EADDRINUSE"), "{}", out.stdout);
        assert!(!out.stdout.contains(URL_TOKEN) && !out.stderr.contains(URL_TOKEN), "{}", out.stdout);
        assert_eq!(bodies(&mock, "GET", "/sandboxes/sbx_e/ports").len(), 1);
        assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_e/host"), vec![json!({ "port": 41932, "localhost": true, "public": false })], "{answer}");
    }
}

#[test]
fn endpoint_fails_closed_on_ports_boat_dev_never_lists() {
    // `6080` (VNC) and `8190` (browser stream) are never listed by
    // `GET /ports`: a relay there cannot be ruled out, so no look and no
    // re-host, the refusal given back scrubbed.
    for port in [6080u16, 8190] {
        for public in [false, true] {
            let mock = relay_mock();
            {
                let mut s = mock.state.lock().unwrap();
                s.relay_refusal = Some(format!("port {port}: listen EADDRINUSE: address already in use; see https://sbx_e-{port}.on.boat.dev?_token={URL_TOKEN}"));
                s.hosted = vec![hosted(port, true, public)];
            }
            let p = port.to_string();
            let mut args = vec!["endpoint", "--", "sbx_e", "--port", p.as_str()];
            if public {
                args.push("--public");
            }
            let out = mock.run(&args);
            assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("localhost_relay_failed")), "{port}: {}", out.stdout);
            let message = out.json["error"]["message"].as_str().unwrap();
            assert!(message.contains("EADDRINUSE") && message.contains("_token=[redacted]"), "{}", out.stdout);
            assert!(message.contains("never lists ports 6080 and 8190") && message.contains("use another port"), "{}", out.stdout);
            assert!(!out.stdout.contains(URL_TOKEN) && !out.stderr.contains(URL_TOKEN), "{}", out.stdout);
            assert!(bodies(&mock, "GET", "/ports").is_empty(), "{port}");
            assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_e/host"), vec![json!({ "port": port, "localhost": true, "public": public })]);
        }
    }
    // A port next to them is looked up and re-hosted as ever.
    let mock = relay_mock();
    mock.state.lock().unwrap().relay_refusal = in_use(6081);
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "6081"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(bodies(&mock, "GET", "/sandboxes/sbx_e/ports").len(), 1);
    assert_eq!(bodies(&mock, "POST", "/host").last().unwrap(), &json!({ "port": 6081, "localhost": false, "public": false }));
}

#[test]
fn endpoint_gives_the_first_refusal_back_once_its_time_is_spent() {
    let leaky = || Some(format!("port 8088: listen EADDRINUSE: address already in use; see https://sbx_e-8088.on.boat.dev?_token={URL_TOKEN}"));
    let check = |mock: &Mock, out: &Out, looks: usize| {
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("localhost_relay_failed")), "{}", out.stdout);
        assert!(out.json["error"]["message"].as_str().unwrap().contains("_token=[redacted]"), "{}", out.stdout);
        assert!(!out.stdout.contains(URL_TOKEN) && !out.stderr.contains(URL_TOKEN), "{}", out.stdout);
        assert_eq!(bodies(mock, "GET", "/sandboxes/sbx_e/ports").len(), looks);
        assert_eq!(bodies(mock, "POST", "/sandboxes/sbx_e/host"), vec![json!({ "port": 8088, "localhost": true, "public": false })]);
    };

    // The refusal comes too late to look: no `GET /ports`, no re-host.
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.relay_refusal = leaky();
        s.relay_delay = Duration::from_millis(610);
    }
    let out = mock.run_with(&["endpoint", "--", "sbx_e", "--port", "8088"], None, &[("PILL_SANDBOX_BOAT_DEADLINE_MS", "800")]);
    check(&mock, &out, 0);

    // The look outlasts the call's time: no re-host.
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.relay_refusal = leaky();
        s.ports_delay = Duration::from_millis(3000);
    }
    let out = mock.run_with(&["endpoint", "--", "sbx_e", "--port", "8088"], None, &[("PILL_SANDBOX_BOAT_DEADLINE_MS", "800")]);
    check(&mock, &out, 1);
    assert!(out.took < Duration::from_millis(2500), "{:?}", out.took);

    // The look answers no relay, but leaves too little time to ask again:
    // no `localhost: false` re-host.
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.relay_refusal = leaky();
        s.ports_delay = Duration::from_millis(1850);
    }
    let out = mock.run_with(&["endpoint", "--", "sbx_e", "--port", "8088"], None, &[("PILL_SANDBOX_BOAT_DEADLINE_MS", "2000")]);
    check(&mock, &out, 1);
}

/// boat.dev's refusal of a port whose route its proxy holds already.
fn route_taken(localhost: bool) -> (bool, String) {
    (localhost, format!("Route registration error: 409 for https://sbx_e-8897.on.boat.dev?_token={URL_TOKEN}"))
}

/// What was asked of a sandbox's ports, in order: `host true` and `host
/// false` (its `localhost`), `ports`, `unhost 8897`.
fn port_asks(mock: &Mock) -> Vec<String> {
    let s = mock.state.lock().unwrap();
    s.seen
        .iter()
        .filter_map(|(method, path, body, _)| {
            let at = path.split_once("/sandboxes/sbx_e/")?.1;
            match (method.as_str(), at) {
                ("POST", "host") => Some(format!("host {}", body["localhost"])),
                ("GET", "ports") => Some("ports".to_owned()),
                ("DELETE", _) => Some(format!("unhost {}", at.strip_prefix("ports/")?)),
                _ => None,
            }
        })
        .collect()
}

#[test]
fn endpoint_unhosts_a_port_whose_route_is_stale_and_asks_once_more() {
    let url = format!("https://sbx_e-8897.on.boat.dev?_token={URL_TOKEN}");
    // Unhosted, or not hosted at all (`404`): asked again, as it was.
    for unhost in [None, Some(404)] {
        let mock = relay_mock();
        {
            let mut s = mock.state.lock().unwrap();
            s.route_refusals = vec![route_taken(true)];
            s.unhost_refusal = unhost;
        }
        let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8897"]);
        assert_eq!(out.code, 0, "{unhost:?}: {}", out.stdout);
        assert_eq!(out.json, json!({ "url": url, "port": 8897, "public": false }));
        assert!(out.stderr.is_empty());
        assert_eq!(port_asks(&mock), ["host true", "unhost 8897", "host true"]);
        assert_eq!(bodies(&mock, "POST", "/host"), vec![json!({ "port": 8897, "localhost": true, "public": false }); 2]);
    }

    // `--public` is kept in the second ask.
    let mock = relay_mock();
    mock.state.lock().unwrap().route_refusals = vec![route_taken(true)];
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8897", "--public"]);
    assert_eq!(out.json, json!({ "url": "https://sbx_e-8897.on.boat.dev", "port": 8897, "public": true }), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/host"), vec![json!({ "port": 8897, "localhost": true, "public": true }); 2]);

    // The second ask answered public for a port asked private: refused.
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.route_refusals = vec![route_taken(true)];
        s.host_forced_public = true;
    }
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8897"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("not_private")), "{}", out.stdout);
}

#[test]
fn endpoint_repairs_a_stale_route_on_either_side_of_the_localhost_fallback() {
    // The service is on `0.0.0.0`: the ask after the unhost finds its
    // address taken, and goes on as ever.
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.route_refusals = vec![route_taken(true)];
        s.relay_refusal = in_use(8897);
    }
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8897"]);
    assert_eq!((out.code, out.json["public"].as_bool()), (0, Some(false)), "{}", out.stdout);
    assert_eq!(port_asks(&mock), ["host true", "unhost 8897", "host true", "ports", "host false"]);

    // The stale route refuses the `localhost: false` ask instead.
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.relay_refusal = in_use(8897);
        s.route_refusals = vec![route_taken(false)];
    }
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8897"]);
    assert_eq!((out.code, out.json["public"].as_bool()), (0, Some(false)), "{}", out.stdout);
    assert_eq!(port_asks(&mock), ["host true", "ports", "host false", "unhost 8897", "host false"]);

    // Refused on both: one repair a call, never two.
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.relay_refusal = in_use(8897);
        s.route_refusals = vec![route_taken(true), route_taken(false)];
    }
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8897"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("host_failed")), "{}", out.stdout);
    assert!(!out.stdout.contains(URL_TOKEN) && !out.stderr.contains(URL_TOKEN), "{}", out.stdout);
    assert_eq!(port_asks(&mock), ["host true", "unhost 8897", "host true", "ports", "host false"]);
}

#[test]
fn endpoint_gives_a_stale_route_s_refusal_back_when_it_cannot_repair_it() {
    let check = |mock: &Mock, out: &Out, asks: &[&str]| {
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("host_failed")), "{}", out.stdout);
        let message = out.json["error"]["message"].as_str().unwrap();
        assert!(message.contains("Route registration error: 409") && message.contains("_token=[redacted]"), "{}", out.stdout);
        assert!(!out.stdout.contains(URL_TOKEN) && !out.stderr.contains(URL_TOKEN), "{}", out.stdout);
        assert_eq!(port_asks(mock), asks);
    };
    let ask = |mock: &Mock, port: &str, deadline_ms: Option<&str>| {
        let env: Vec<(&str, &str)> = deadline_ms.map(|ms| ("PILL_SANDBOX_BOAT_DEADLINE_MS", ms)).into_iter().collect();
        mock.run_with(&["endpoint", "--", "sbx_e", "--port", port], None, &env)
    };

    // Refused again after the unhost: no second one.
    let mock = relay_mock();
    mock.state.lock().unwrap().route_refusals = vec![route_taken(true); 3];
    check(&mock, &ask(&mock, "8897", None), &["host true", "unhost 8897", "host true"]);

    // The unhost fails.
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.route_refusals = vec![route_taken(true)];
        s.unhost_refusal = Some(500);
    }
    check(&mock, &ask(&mock, "8897", None), &["host true", "unhost 8897"]);

    // A port boat.dev keeps for itself is never unhosted.
    for port in ["6080", "8190"] {
        let mock = relay_mock();
        mock.state.lock().unwrap().route_refusals = vec![route_taken(true)];
        check(&mock, &ask(&mock, port, None), &["host true"]);
    }

    // The call's time is spent before the unhost, or before the ask after it.
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.route_refusals = vec![route_taken(true)];
        s.route_delay = Duration::from_millis(610);
    }
    check(&mock, &ask(&mock, "8897", Some("800")), &["host true"]);
    let mock = relay_mock();
    {
        let mut s = mock.state.lock().unwrap();
        s.route_refusals = vec![route_taken(true)];
        s.unhost_delay = Duration::from_millis(1850);
    }
    check(&mock, &ask(&mock, "8897", Some("2000")), &["host true", "unhost 8897"]);
}

#[test]
fn endpoint_never_unhosts_for_another_failure_of_boat_dev_s_host() {
    let mock = relay_mock();
    mock.state.lock().unwrap().route_refusals = vec![(true, "certificate has expired".into())];
    let out = mock.run(&["endpoint", "--", "sbx_e", "--port", "8897"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("host_failed")), "{}", out.stdout);
    assert_eq!(port_asks(&mock), ["host true"]);
}

#[test]
fn resume_waits_out_a_stop_and_believes_only_boat_dev_s_202() {
    let mock = Mock::start();
    mock.add("sbx_s", "archived", "default", json!({}));
    // Two `409 sandbox_stopping`s, a look reading `running` between them:
    // asked again until the `202`, never taken for running before it.
    mock.state.lock().unwrap().stopping_posts = 2;
    let out = mock.run(&["resume", "--", "sbx_s"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_s", "state": "running" })), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_s/resume").len(), 3);
    let seen = mock.state.lock().unwrap().seen.iter().map(|(m, t, _, _)| format!("{m} {t}")).collect::<Vec<_>>();
    let first_202 = seen.iter().rposition(|r| r.ends_with("/resume")).unwrap();
    assert!(seen[first_202..].iter().any(|r| r.starts_with("GET") && r.ends_with("/sandboxes/sbx_s")), "{seen:?}");

    // A stop that outlasts the call: its `sandbox_stopping`, not running.
    mock.add("sbx_t", "archived", "default", json!({}));
    mock.state.lock().unwrap().stopping_posts = 1000;
    let out = mock.run_with(&["resume", "--", "sbx_t"], None, &[("PILL_SANDBOX_BOAT_RESUME_WAIT_MS", "400")]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("sandbox_stopping")), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(3));
    mock.state.lock().unwrap().stopping_posts = 0;
}

/// boat.dev ends a stop still going when it is asked to resume, and gives
/// the machine back: asked at once, never waited out (saving a disk may
/// outlast the call).
#[test]
fn resume_ends_a_stop_still_going() {
    let mock = Mock::start();
    let posts = |id: &str| bodies(&mock, "POST", &format!("/sandboxes/{id}/resume")).len();
    for state in ["archiving", "stopping"] {
        // It never gets to `archived` by itself.
        mock.add(state, state, "default", json!({}));
        let out = mock.run_with(&["resume", "--", state], None, &LASTING);
        assert_eq!((out.code, out.json.clone()), (0, json!({ "id": state, "state": "running" })), "{}", out.stdout);
        assert_eq!(posts(state), 1);
    }

    // Taken, by the first ask or after a `sandbox_stopping`, and looks read
    // the stop a while longer: waited for, never `resume_failed`.
    for (id, answers) in [("sbx_a", vec![(202, "archiving")]), ("sbx_b", vec![(409, "archiving"), (202, "archiving")])] {
        mock.add(id, "archiving", "default", json!({}));
        let asked = answers.len();
        mock.state.lock().unwrap().resume_answers = answers;
        let done = later(&mock, id, Duration::from_millis(400), "running");
        let out = mock.run(&["resume", "--", id]);
        done.join().unwrap();
        assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{id}: {}", out.stdout);
        assert_eq!(posts(id), asked, "{id}");
    }

    // Taken, but it ends stopped all the same: `resume_failed`.
    mock.add("sbx_c", "archiving", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(202, "archived")];
    let out = mock.run(&["resume", "--", "sbx_c"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("resume_failed")), "{}", out.stdout);
}

#[test]
fn resume_waits_out_a_stop_that_refuses_it() {
    let mock = Mock::start();
    let posts = |id: &str| at(&mock, "POST", &format!("/sandboxes/{id}/resume"));
    // Refused while the stop goes on: a look, then asked again.
    mock.add("sbx_h", "archiving", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(RESUME_HELD, "archiving"); 2];
    let out = mock.run(&["resume", "--", "sbx_h"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    let (asks, looks) = (posts("sbx_h"), at(&mock, "GET", "/sandboxes/sbx_h"));
    assert_eq!(asks.len(), 3);
    assert!(asks.windows(2).all(|p| looks.iter().any(|l| (p[0]..p[1]).contains(l))), "{asks:?} {looks:?}");

    // A busy boat.dev too.
    mock.add("sbx_z", "archiving", "default", json!({}));
    mock.state.lock().unwrap().raw_posts = vec![("/resume", 503, BUSY)];
    let out = mock.run(&["resume", "--", "sbx_z"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert_eq!(posts("sbx_z").len(), 2);

    // Refused just as the stop ends: that refusal was the stop's, so it is
    // asked once more.
    mock.add("sbx_e", "archiving", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(RESUME_HELD, "archived")];
    let out = mock.run(&["resume", "--", "sbx_e"]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert_eq!(posts("sbx_e").len(), 2);

    // Asked once it is stopped, a refusal is given back at once, as ever.
    mock.add("sbx_o", "archiving", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(RESUME_HELD, "archiving"), (RESUME_HELD, "archived"), (RESUME_HELD, "archived")];
    let out = mock.run(&["resume", "--", "sbx_o"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("sandbox_busy")), "{}", out.stdout);
    assert_eq!(posts("sbx_o").len(), 3);

    // After a `sandbox_stopping` too: no look follows that would end it.
    mock.add("sbx_g", "archiving", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(409, "archiving"), (RESUME_HELD, "archived")];
    let out = mock.run(&["resume", "--", "sbx_g"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("sandbox_busy")), "{}", out.stdout);
    assert_eq!(posts("sbx_g").len(), 2);

    // Refused as the stop ends, and too little time left to ask again: that
    // refusal, coded as the stop's (or a look cut short), never a bare
    // `timeout`.
    mock.add("sbx_i", "archiving", "default", json!({}));
    {
        let mut s = mock.state.lock().unwrap();
        s.resume_answers = vec![(RESUME_HELD, "archived"); 5];
        s.look_delay = Duration::from_millis(900);
    }
    let out = mock.run_with(&["resume", "--", "sbx_i"], None, &[("PILL_SANDBOX_BOAT_RESUME_WAIT_MS", "2900"), ("PILL_SANDBOX_BOAT_POLL_MS", "50")]);
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(matches!(out.json["error"]["code"].as_str(), Some("sandbox_stopping" | "network")), "{}", out.stdout);
    {
        let mut s = mock.state.lock().unwrap();
        (s.resume_answers, s.look_delay) = (Vec::new(), Duration::ZERO);
    }

    // One that lasts is given back at the call's end, never a bare
    // `timeout`, its asks a whole poll apart (at 0, 1 and 2 s). It is coded
    // as the stop's, in boat.dev's words: the hub tries that again, and no
    // `sandbox_busy`.
    let wait = [("PILL_SANDBOX_BOAT_RESUME_WAIT_MS", "2900"), ("PILL_SANDBOX_BOAT_POLL_MS", "1000")];
    mock.add("sbx_l", "archiving", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(RESUME_HELD, "archiving"); 50];
    let out = mock.run_with(&["resume", "--", "sbx_l"], None, &wait);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("sandbox_stopping")), "{}", out.stdout);
    let said = out.json["error"]["message"].as_str().unwrap();
    assert!(said.contains("409 (sandbox_busy)") && said.contains("a resume holds the machine"), "{said}");
    let asked = posts("sbx_l").len();
    assert!((2..=3).contains(&asked), "{asked}");
    mock.state.lock().unwrap().resume_answers = Vec::new();
    mock.add("sbx_y", "archiving", "default", json!({}));
    mock.state.lock().unwrap().raw_posts = vec![("/resume", 503, BUSY); 50];
    let out = mock.run_with(&["resume", "--", "sbx_y"], None, &LASTING);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("overloaded")), "{}", out.stdout);
}

/// A look sooner than a poll after the `202` may not show the resume yet:
/// one that reads `archived` is no failure.
#[test]
fn resume_believes_no_stopped_look_right_after_its_202() {
    let mock = Mock::start();
    mock.add("sbx_v", "archived", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(202, "archived")];
    let done = later(&mock, "sbx_v", Duration::from_millis(700), "running");
    let out = mock.run_with(&["resume", "--", "sbx_v"], None, &[("PILL_SANDBOX_BOAT_POLL_MS", "3000")]);
    done.join().unwrap();
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_v/resume").len(), 1);
}

/// Runs `then` on the mock `after` its first resume `POST` of `id`.
fn after_post(mock: &Mock, id: &str, after: Duration, then: impl FnOnce(&mut State) + Send + 'static) -> std::thread::JoinHandle<()> {
    let (shared, path) = (mock.state.clone(), format!("/sandboxes/{id}/resume"));
    std::thread::spawn(move || {
        let by = Instant::now() + Duration::from_secs(20);
        while !shared.lock().unwrap().seen.iter().any(|(m, t, _, _)| m == "POST" && t.ends_with(&path)) {
            assert!(Instant::now() < by, "never asked");
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(after);
        then(&mut shared.lock().unwrap());
    })
}

/// What counts is when a look was sent: one sent 250 ms after the `202` and
/// answered past a whole poll still reads what was so before the resume.
#[test]
fn resume_believes_no_slow_stopped_look_sent_right_after_its_202() {
    let mock = Mock::start();
    mock.add("sbx_v", "archived", "default", json!({}));
    {
        let mut s = mock.state.lock().unwrap();
        s.resume_answers = vec![(202, "archived")];
        s.look_delay = Duration::from_millis(900);
    }
    // Sent 0.25 s after the `202` and answered at 1.15 s; the next at 1.65 s.
    let done = after_post(&mock, "sbx_v", Duration::from_millis(900), |s| s.sandboxes.get_mut("sbx_v").unwrap()["state"] = json!("running"));
    let out = mock.run_with(&["resume", "--", "sbx_v"], None, &[("PILL_SANDBOX_BOAT_POLL_MS", "1000")]);
    done.join().unwrap();
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_v/resume").len(), 1);
}

/// The look after a `409` fails for a moment: looked at again, then asked.
#[test]
fn resume_looks_again_when_the_look_after_a_409_fails() {
    for (state, refusal) in [("archiving", 503), ("archiving", 0), ("archived", 503), ("archived", 0)] {
        let mock = Mock::start();
        mock.add("sbx_m", state, "default", json!({}));
        {
            let mut s = mock.state.lock().unwrap();
            s.resume_answers = vec![(RESUME_HELD, state)];
            (s.look_refusal, s.looks_before_refusal) = (Some(refusal), 1);
        }
        let done = after_post(&mock, "sbx_m", Duration::from_millis(200), |s| s.look_refusal = None);
        let out = mock.run(&["resume", "--", "sbx_m"]);
        done.join().unwrap();
        assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{state} {refusal}: {}", out.stdout);
        assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_m/resume").len(), 2, "{state} {refusal}");
    }
}

/// A `409` asked past, and a look that answers after it with too little
/// time left to ask again: that `409`, never a bare `timeout`. It is coded
/// as a stop's only if a stop was behind it.
///
/// The last answer comes 190 ms before the call's end, by the mock's clock
/// since the first request: always under the 200 ms one more request needs,
/// as that clock starts after the call's. A runner too slow for that cuts
/// it short (`network`), which shows nothing, so it is run again; only a
/// run that had every answer, and gave the `409` back, passes.
#[test]
fn resume_gives_a_409_back_though_a_later_look_answers() {
    const WAIT_MS: u64 = 1500;
    const TRIES: usize = 8;
    // Its looks' answers, the state its one `409` leaves, and its code.
    type Case = (&'static [(u16, &'static str)], &'static str, &'static str);
    let cases: [Case; 4] = [
        // Stopped all along, and the look after the `409` failed.
        (&[(200, "archived"), (503, ""), (200, "archived")], "archived", "sandbox_busy"),
        // Read stopped before the `409`, stopping right after it, and
        // stopped again.
        (&[(200, "archived"), (200, "archiving"), (200, "archived")], "archiving", "sandbox_stopping"),
        // The `409` itself leaves no time for the look after it.
        (&[(200, "archived")], "archived", "sandbox_busy"),
        (&[(200, "archiving")], "archiving", "sandbox_stopping"),
    ];
    for (looks, left, code) in cases {
        // Each look, and the one `POST`: the last of them is the late one.
        let asked = looks.len() + 1;
        let shown = (0..TRIES).any(|_| {
            let mock = Mock::start();
            mock.add("sbx_m", looks[0].1, "default", json!({}));
            {
                let mut s = mock.state.lock().unwrap();
                s.look_answers = looks.to_vec();
                s.resume_answers = vec![(RESUME_HELD, left)];
                s.held = Some((asked, Duration::from_millis(WAIT_MS - 190)));
            }
            let out = mock.run_with(&["resume", "--", "sbx_m"], None, &[("PILL_SANDBOX_BOAT_RESUME_WAIT_MS", WAIT_MS.to_string().as_str()), ("PILL_SANDBOX_BOAT_POLL_MS", "200")]);
            let said = out.json["error"]["code"].as_str();
            assert!(out.code == 1 && (said == Some(code) || said == Some("network")), "{looks:?} {code}: {}", out.stdout);
            assert!(bodies(&mock, "POST", "/sandboxes/sbx_m/resume").len() <= 1, "{looks:?} {code}: asked again");
            let seen = mock.state.lock().unwrap().seen.len();
            assert!(seen <= asked, "{looks:?} {code}: {seen} requests");
            said == Some(code) && seen == asked
        });
        assert!(shown, "{looks:?} {code}: cut short in each of {TRIES} tries");
    }
}

/// With the 2 s poll boat.dev is asked at by default, a sandbox up in a
/// moment is seen running well before two polls (4 s, what two looks took).
#[test]
fn create_and_resume_see_a_quick_start_at_once() {
    let poll = [("PILL_SANDBOX_BOAT_POLL_MS", "2000")];
    let mock = Mock::start();
    mock.state.lock().unwrap().refused_once = true;
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_q"], None, &poll);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert!(out.took < Duration::from_millis(3000), "{:?}", out.took);
    assert_eq!(bodies(&mock, "GET", "/sandboxes/sbx_1").len(), 2);

    mock.add("sbx_r", "archived", "default", json!({}));
    let out = mock.run_with(&["resume", "--", "sbx_r"], None, &poll);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{}", out.stdout);
    assert!(out.took < Duration::from_millis(3000), "{:?}", out.took);
    assert_eq!(bodies(&mock, "GET", "/sandboxes/sbx_r").len(), 3);
}

#[test]
fn resume_fails_fast_falls_back_and_says_starting_at_its_deadline() {
    let mock = Mock::start();
    // Back to `archived` after the `202`: failed at once, with boat.dev's error.
    mock.add("sbx_f", "archived", "default", json!({}));
    mock.state.lock().unwrap().falls_back = true;
    let out = mock.run(&["resume", "--", "sbx_f"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("resume_failed")), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("its machine was lost"));
    assert!(out.took < Duration::from_secs(2), "{:?}", out.took);
    mock.state.lock().unwrap().falls_back = false;

    // Still waking when its time is up: `starting`, never a timeout.
    mock.add("sbx_w", "archived", "default", json!({}));
    mock.state.lock().unwrap().stuck_waking = true;
    let out = mock.run_with(&["resume", "--", "sbx_w"], None, &[("PILL_SANDBOX_BOAT_RESUME_WAIT_MS", "300")]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_w", "state": "starting" })), "{}", out.stdout);

    // pill's `PILL_SANDBOX_TIMEOUT_S` bounds it: 4 s leaves it 1 s.
    let out = mock.run_with(&["resume", "--", "sbx_w"], None, &[("PILL_SANDBOX_TIMEOUT_S", "4"), ("PILL_SANDBOX_BOAT_POLL_MS", "100")]);
    assert_eq!((out.code, out.json["state"].as_str()), (0, Some("starting")), "{}", out.stdout);
    assert!(out.took >= Duration::from_millis(700) && out.took < Duration::from_secs(3), "{:?}", out.took);
}

#[test]
fn resume_believes_a_look_after_a_lost_answer_that_took_effect() {
    let mock = Mock::start();
    // Running, or still waking, on the look after the lost answer.
    for (id, left) in [("sbx_r", "running"), ("sbx_w", "resuming")] {
        mock.add(id, "archived", "default", json!({ "pill.thread": "thr_1", "pill.lifetime": "thread" }));
        mock.state.lock().unwrap().resume_answers = vec![(0, left)];
        let out = mock.run(&["resume", "--", id]);
        assert_eq!((out.code, out.json.clone()), (0, json!({ "id": id, "state": "running" })), "{left}: {}", out.stdout);
        assert_eq!(bodies(&mock, "POST", &format!("/sandboxes/{id}/resume")).len(), 1, "{left}: never asked twice");
        assert_eq!(bodies(&mock, "PATCH", &format!("/sandboxes/{id}")), vec![json!({ "ttlSeconds": 86400, "extendOnly": true })], "{left}");
    }
}

#[test]
fn resume_asks_again_after_a_lost_answer_that_took_no_effect() {
    let mock = Mock::start();
    mock.add("sbx_l", "archived", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(0, "archived")];
    let out = mock.run(&["resume", "--", "sbx_l"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_l", "state": "running" })), "{}", out.stdout);
    let posts = at(&mock, "POST", "/sandboxes/sbx_l/resume");
    assert_eq!(posts.len(), 2);
    let looks = at(&mock, "GET", "/sandboxes/sbx_l");
    assert!(looks.iter().any(|l| (posts[0]..posts[1]).contains(l)), "looked before asking again: {posts:?} {looks:?}");
}

/// A `resume` whose trouble lasts to its deadline: time for many asks a
/// poll apart, so a slow runner still makes a few.
const LASTING: [(&str, &str); 2] = [("PILL_SANDBOX_BOAT_RESUME_WAIT_MS", "1500"), ("PILL_SANDBOX_BOAT_POLL_MS", "50")];
/// The most asks of one kind [`LASTING`] has time for.
const LASTING_MOST: usize = 1500 / 50;

#[test]
fn resume_gives_a_lasting_network_error_back_at_its_deadline() {
    let mock = Mock::start();
    // One look answered, then nothing: `network`, not a bare `timeout`.
    mock.add("sbx_n", "archived", "default", json!({}));
    {
        let mut s = mock.state.lock().unwrap();
        s.resume_answers = vec![(0, "archived"); 50];
        (s.look_refusal, s.looks_before_refusal) = (Some(0), 1);
    }
    let out = mock.run_with(&["resume", "--", "sbx_n"], None, &LASTING);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("network")), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(10), "{:?}", out.took);
    // Asked past it until then, a poll apart: never given up at once, never spun.
    let looks = bodies(&mock, "GET", "/sandboxes/sbx_n").len();
    assert!((2..=LASTING_MOST).contains(&looks), "{looks}");
}

#[test]
fn resume_gives_a_resume_never_answered_back_though_looks_answer() {
    let mock = Mock::start();
    mock.add("sbx_p", "archived", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(0, "archived"); 50];
    let out = mock.run_with(&["resume", "--", "sbx_p"], None, &LASTING);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("network")), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(10), "{:?}", out.took);
    // Asked again until then, a look before each ask, a poll apart.
    let (posts, looks) = (at(&mock, "POST", "/sandboxes/sbx_p/resume"), at(&mock, "GET", "/sandboxes/sbx_p"));
    assert!((2..=LASTING_MOST).contains(&posts.len()), "{posts:?}");
    assert!(posts.windows(2).all(|p| looks.iter().any(|l| (p[0]..p[1]).contains(l))), "{posts:?} {looks:?}");

    // The look after the lost answer leaves too little time to ask again:
    // still that `network`, not a bare `timeout`.
    mock.add("sbx_e", "archived", "default", json!({}));
    mock.state.lock().unwrap().look_delay = Duration::from_millis(900);
    let out = mock.run_with(&["resume", "--", "sbx_e"], None, &[("PILL_SANDBOX_BOAT_RESUME_WAIT_MS", "2000"), ("PILL_SANDBOX_BOAT_POLL_MS", "50")]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("network")), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_e/resume").len(), 1);
}

#[test]
fn resume_asks_past_a_409_only_after_a_lost_answer() {
    let mock = Mock::start();
    // The lost resume may be what refuses the next: looked at again, a poll
    // later, then asked again.
    mock.add("sbx_l", "archived", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(0, "archived"), (RESUME_HELD, "archived")];
    let out = mock.run(&["resume", "--", "sbx_l"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_l", "state": "running" })), "{}", out.stdout);
    let (posts, looks) = (at(&mock, "POST", "/sandboxes/sbx_l/resume"), at(&mock, "GET", "/sandboxes/sbx_l"));
    assert_eq!(posts.len(), 3);
    assert_eq!(looks.iter().filter(|l| (posts[1]..posts[2]).contains(l)).count(), 2, "the `409`'s look, then another: {posts:?} {looks:?}");

    // One that lasts is given back, at the call's end.
    mock.add("sbx_b", "archived", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = [vec![(0, "archived")], vec![(RESUME_HELD, "archived"); 50]].concat();
    let out = mock.run_with(&["resume", "--", "sbx_b"], None, &LASTING);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("sandbox_busy")), "{}", out.stdout);
    let posts = bodies(&mock, "POST", "/sandboxes/sbx_b/resume").len();
    assert!((3..=LASTING_MOST).contains(&posts), "{posts}");

    // At once with no answer lost before it, or on a sandbox that failed.
    for (id, answers) in [("sbx_o", vec![(RESUME_HELD, "archived")]), ("sbx_f", vec![(0, "archived"), (RESUME_HELD, "error")])] {
        mock.add(id, "archived", "default", json!({}));
        let asked = answers.len();
        mock.state.lock().unwrap().resume_answers = answers;
        let out = mock.run(&["resume", "--", id]);
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("sandbox_busy")), "{id}: {}", out.stdout);
        assert_eq!(bodies(&mock, "POST", &format!("/sandboxes/{id}/resume")).len(), asked, "{id}");
    }
}

#[test]
fn resume_believes_no_look_after_a_stopping_409_and_a_lost_answer() {
    let mock = Mock::start();
    // `running` is the stop's stale state until the `202`.
    mock.add("sbx_s", "archived", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = vec![(409, "running"), (0, "running"), (202, "resuming")];
    let out = mock.run(&["resume", "--", "sbx_s"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_s", "state": "running" })), "{}", out.stdout);
    let (posts, looks) = (at(&mock, "POST", "/sandboxes/sbx_s/resume"), at(&mock, "GET", "/sandboxes/sbx_s"));
    assert_eq!(posts.len(), 3);
    assert!(!looks.iter().any(|l| (posts[0]..posts[2]).contains(l)), "only asked until the `202`: {posts:?} {looks:?}");
    assert!(looks.iter().any(|l| *l > posts[2]), "running only by a look after the `202`: {posts:?} {looks:?}");

    // No `202` ever: the newest error, never `running`.
    mock.add("sbx_t", "archived", "default", json!({}));
    mock.state.lock().unwrap().resume_answers = [vec![(409, "running")], vec![(0, "running"); 50]].concat();
    let out = mock.run_with(&["resume", "--", "sbx_t"], None, &LASTING);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("network")), "{}", out.stdout);
}

#[test]
fn warm_save_waits_for_the_new_artifact_and_times_out_cleanly() {
    let mock = Mock::start();
    mock.add("sbx_w", "running", "default", json!({}));
    // Replacing a base: a look that still reads the old one's `ready` is not
    // taken for the new save.
    let old = json!({ "name": "pill-base", "status": "ready", "snapshotId": "11111111-1111-1111-1111-111111111111", "sourceSandboxId": "bx_0", "sizeBytes": 1_000_000_000u64, "createdAt": "2026-11-01T00:00:00Z" });
    {
        let mut s = mock.state.lock().unwrap();
        s.snapshots.insert("pill-base".into(), old.clone());
        s.replace_queue = vec![old];
    }
    let out = mock.run(&["warm", "save", "--name", "pill-base", "--", "sbx_w"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json["id"], "7417be09-d419-4ae0-b3fc-7f04a5a71ef1");
    assert_eq!(out.json["gb"], 5.12);
    assert!(mock.state.lock().unwrap().replace_queue.is_empty());
    assert_eq!(bodies(&mock, "GET", "/saved-snapshots/pill-base").len(), 4, "a look before, the old one's, saving, ready");

    // Still saving when its time is up: `timeout`, saying it goes on.
    mock.state.lock().unwrap().save_stuck = true;
    let out = mock.run_with(&["warm", "save", "--name", "slow", "--", "sbx_w"], None, &[("PILL_SANDBOX_BOAT_SAVE_WAIT_MS", "300")]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("timeout")), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("warm list"));
    assert!(out.took < Duration::from_secs(3));
}

/// A pause between looks that outlasts the save's time (a busy machine) is
/// still `still saving`, not the plain timeout: the plugin is stopped in its
/// first pause and let go once its time is up.
#[cfg(unix)]
#[test]
fn warm_save_says_still_saving_when_a_pause_outlasts_its_time() {
    const WAIT: Duration = Duration::from_millis(2_000);
    let mock = Mock::start();
    mock.add("sbx_w", "running", "default", json!({}));
    mock.state.lock().unwrap().save_stuck = true;
    let child = Command::new(BIN)
        .args(["warm", "save", "--name", "slow", "--", "sbx_w"])
        .env_clear()
        .env("BOAT_API_URL", &mock.url)
        .env("BOAT_API_KEY", TOKEN)
        .env("PILL_SANDBOX_BOAT_POLL_MS", "1000")
        .env("PILL_SANDBOX_BOAT_SAVE_WAIT_MS", WAIT.as_millis().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let signal = |name: &str| assert!(Command::new("kill").args([name, &child.id().to_string()]).status().unwrap().success());
    let started = Instant::now();
    while bodies(&mock, "POST", "/saved-snapshots").is_empty() {
        assert!(started.elapsed() < Duration::from_secs(10), "the save was never asked");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Its time began before the save was asked, so it is up `WAIT` from here.
    std::thread::sleep(Duration::from_millis(300));
    signal("-STOP");
    std::thread::sleep(WAIT);
    signal("-CONT");
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let json: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!((out.status.code(), json["error"]["code"].as_str()), (Some(1), Some("timeout")), "{stdout}");
    let message = json["error"]["message"].as_str().unwrap();
    assert!(message.contains("still saving") && message.contains("warm list"), "{message}");
    assert!(!message.contains("did not finish within"), "{message}");
}

#[test]
fn create_isolated_and_a_key_without_network_write() {
    let mock = Mock::start();
    mock.state.lock().unwrap().refused_once = true;
    mock.state.lock().unwrap().snapshots.insert("pill-base".into(), json!({ "name": "pill-base", "status": "ready", "sourceSandboxId": "bx_1", "createdAt": "2026-12-01T00:00:00Z" }));
    // Isolated from a base, with pill's default image: `noEnv`, no
    // `keepFiles`, and the base's own size.
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_c", "--from", "pill-base", "--isolated", "--inbound", "boat-only"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let made = bodies(&mock, "POST", "/sandboxes").pop().unwrap();
    assert_eq!((&made["noEnv"], &made["from"], &made["network"]), (&json!(true), &json!("pill-base"), &json!({ "inbound": "boat-only" })));
    assert!(made.get("keepFiles").is_none() && made.get("type").is_none(), "{made}");
    // The flag may come anywhere among the options.
    let out = mock.run(&["create", "--isolated", "--image", "small", "--thread", "thr_d"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes").pop().unwrap(), json!({ "type": "small", "ttlSeconds": 86400, "name": "pill-thr_d", "labels": { "pill.thread": "thr_d", "pill.lifetime": "thread" }, "noEnv": true }));

    // A key without `network.write`: told as it is, not as a bad key.
    mock.state.lock().unwrap().no_network_write = true;
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_e", "--inbound", "boat-only"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("api_key_action_forbidden")), "{}", out.stdout);
    // Without `--inbound` the same key still creates.
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_f"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
}

/// `--ephemeral`, anywhere among the options, asks a sandbox without
/// background snapshots; without it boat.dev's default holds, unsaid.
#[test]
fn create_ephemeral_asks_for_no_background_snapshots() {
    let mock = Mock::start();
    mock.state.lock().unwrap().refused_once = true;
    for args in [
        vec!["create", "--image", "default", "--thread", "t", "--ephemeral"],
        vec!["create", "--image", "default", "--thread", "t", "--isolated", "--ephemeral"],
        vec!["create", "--ephemeral", "--image", "default", "--isolated", "--thread", "t", "--ttl", "4500", "--job", "job_e"],
    ] {
        let out = mock.run(&args);
        assert_eq!((out.code, out.json["state"].as_str()), (0, Some("running")), "{args:?}: {}", out.stdout);
        let made = bodies(&mock, "POST", "/sandboxes").pop().unwrap();
        assert_eq!(made["snapshots"], false, "{args:?}: {made}");
        assert_eq!(made.get("noEnv").is_some(), args.contains(&"--isolated"), "{args:?}: {made}");
    }
    for args in [vec!["create", "--image", "default", "--thread", "t"], vec!["create", "--image", "default", "--thread", "t", "--isolated"]] {
        let out = mock.run(&args);
        assert_eq!(out.code, 0, "{args:?}: {}", out.stdout);
        let made = bodies(&mock, "POST", "/sandboxes").pop().unwrap();
        assert!(made.get("snapshots").is_none(), "{args:?}: {made}");
    }
}

/// A sandbox without snapshots is erased by the stop `destroy` asks first:
/// the delete after it finds nothing (`404`), and it is destroyed.
#[test]
fn destroy_takes_an_ephemeral_sandbox_erased_by_its_stop_as_destroyed() {
    let mock = Mock::start();
    mock.state.lock().unwrap().refused_once = true;
    let made = mock.run(&["create", "--image", "default", "--thread", "t", "--ephemeral"]);
    assert_eq!((made.code, made.json["id"].as_str()), (0, Some("sbx_1")), "{}", made.stdout);
    let out = mock.run(&["destroy", "--", "sbx_1"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_1", "state": "destroyed" })), "{}", out.stdout);
    // Refused while it ran, stopped, then asked again and not found.
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_1/stop").len(), 1);
    assert_eq!(asked(&mock).deletes.len(), 2);
    assert!(!mock.state.lock().unwrap().sandboxes.contains_key("sbx_1"));
}

/// A job's sandbox is labelled with its job from the request that makes it,
/// and `list` says the job back, so one whose answer is lost is found.
#[test]
fn a_job_s_sandbox_is_listed_by_its_job() {
    let mock = Mock::start();
    mock.state.lock().unwrap().refused_once = true;
    let made = mock.run(&["create", "--image", "default", "--thread", "thr_j", "--ttl", "4500", "--job", "job_j"]);
    assert_eq!(made.code, 0, "{}", made.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes").pop().unwrap()["labels"], json!({ "pill.thread": "thr_j", "pill.job": "job_j" }));
    let own = mock.run(&["create", "--image", "default", "--thread", "thr_j"]);
    assert_eq!(own.code, 0, "{}", own.stdout);
    // boat.dev's list comes in two pages.
    let pages = [mock.run(&["list"]).json, mock.run(&["list", "--cursor", "p2"]).json];
    let listed: Vec<&Value> = pages.iter().flat_map(|p| p["sandboxes"].as_array().unwrap()).collect();
    let said: Vec<(Option<&str>, Option<&str>)> = listed.iter().map(|i| (i["job"].as_str(), i["kind"].as_str())).collect();
    assert_eq!(said, [(Some("job_j"), Some("job")), (None, None)], "{listed:?}");
}

#[test]
fn create_says_the_size_it_started_at() {
    let mock = Mock::start();
    mock.state.lock().unwrap().refused_once = true;
    // pill's own image names that are not boat.dev sizes: a default
    // sandbox, said, so the job can tell it is not the one asked for.
    for (asked, size) in [("pill-rust", "default"), ("ubuntu:24.04", "default"), ("default", "default"), ("small", "small"), ("large", "large"), ("xlarge", "xlarge")] {
        let out = mock.run(&["create", "--image", asked, "--thread", "thr_s"]);
        assert_eq!((out.code, out.json["state"].as_str(), out.json["image"].as_str()), (0, Some("running"), Some(size)), "{asked}: {}", out.stdout);
        assert_eq!(bodies(&mock, "POST", "/sandboxes").pop().unwrap()["type"], size, "{asked}");
    }
    // Still starting when its wait is up: said too.
    let out = mock.run_with(&["create", "--image", "pill-rust", "--thread", "thr_t"], None, &[("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "0")]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json["state"], "starting", "{}", out.stdout);
    assert_eq!(out.json["image"], "default", "{}", out.stdout);
    let out = mock.run_with(&["create", "--image", "large", "--thread", "thr_u"], None, &[("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "0")]);
    assert_eq!((out.json["state"].as_str(), out.json["image"].as_str()), (Some("starting"), Some("large")), "{}", out.stdout);
    // From a warm base, starting or running: unsaid (the base's size).
    mock.state.lock().unwrap().snapshots.insert("pill-base".into(), json!({ "name": "pill-base", "status": "ready", "sourceSandboxId": "bx_1", "createdAt": "2026-12-01T00:00:00Z" }));
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_v", "--from", "pill-base"], None, &[("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "0")]);
    assert_eq!(out.json["state"], "starting", "{}", out.stdout);
    assert!(out.json.get("image").is_none(), "{}", out.stdout);
    let out = mock.run(&["create", "--image", "pill-rust", "--thread", "thr_w", "--from", "pill-base"]);
    assert_eq!(out.json, json!({ "id": out.json["id"], "state": "running" }), "{}", out.stdout);
}

/// Sets a sandbox's state after `after`, as boat.dev's own work would.
fn later(mock: &Mock, id: &str, after: Duration, state: &str) -> std::thread::JoinHandle<()> {
    let (shared, id, state) = (mock.state.clone(), id.to_owned(), state.to_owned());
    std::thread::spawn(move || {
        std::thread::sleep(after);
        shared.lock().unwrap().sandboxes.get_mut(&id).unwrap()["state"] = json!(state);
    })
}

#[test]
fn an_updating_sandbox_is_counted_listed_and_starting() {
    let mock = Mock::start();
    mock.add("sbx_u", "updating", "default", json!({ "pill.thread": "thr_1" }));
    mock.add("sbx_z", "archived", "default", json!({}));
    assert_eq!(mock.run(&["count"]).json, json!({ "active": 1 }));
    let listed = mock.run(&["list"]);
    let ids: Vec<&str> = listed.json["sandboxes"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["sbx_u"], "{}", listed.stdout);
    let status = mock.run(&["status", "--", "sbx_u"]);
    assert_eq!((status.code, status.json.clone()), (0, json!({ "id": "sbx_u", "state": "starting" })), "{}", status.stdout);
}

#[test]
fn resume_waits_out_an_update() {
    let mock = Mock::start();
    // Updated, then running: running, and no wake is asked.
    mock.add("sbx_r", "updating", "default", json!({}));
    let done = later(&mock, "sbx_r", Duration::from_millis(150), "running");
    let out = mock.run(&["resume", "--", "sbx_r"]);
    done.join().unwrap();
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_r", "state": "running" })), "{}", out.stdout);
    assert!(bodies(&mock, "POST", "/sandboxes/sbx_r/resume").is_empty());
    assert!(bodies(&mock, "GET", "/sandboxes/sbx_r").len() >= 2);

    // Updated, then archived: resumed, never `resume_failed`.
    mock.add("sbx_a", "updating", "default", json!({}));
    let done = later(&mock, "sbx_a", Duration::from_millis(150), "archived");
    let out = mock.run(&["resume", "--", "sbx_a"]);
    done.join().unwrap();
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_a", "state": "running" })), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_a/resume"), vec![json!({})]);

    // A resume refused (`409`) as boat.dev begins an update: waited out,
    // never `resume_failed`, then resumed once it ends stopped.
    mock.add("sbx_q", "archived", "default", json!({}));
    mock.state.lock().unwrap().resume_updating = true;
    let shared = mock.state.clone();
    let done = std::thread::spawn(move || {
        // Once the refused resume began the update, it ends archived.
        let began = Instant::now();
        while shared.lock().unwrap().sandboxes["sbx_q"]["state"] != "updating" {
            assert!(began.elapsed() < Duration::from_secs(5), "sbx_q never began updating");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(150));
        shared.lock().unwrap().sandboxes.get_mut("sbx_q").unwrap()["state"] = json!("archived");
    });
    let out = mock.run(&["resume", "--", "sbx_q"]);
    done.join().unwrap();
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_q", "state": "running" })), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_q/resume").len(), 2, "refused, then asked again after the update");
    assert!(bodies(&mock, "GET", "/sandboxes/sbx_q").len() >= 3, "looked at while it updated");

    // Still updating when its time is up: `starting`, and pill asks `status` after.
    mock.add("sbx_s", "updating", "default", json!({}));
    let out = mock.run_with(&["resume", "--", "sbx_s"], None, &[("PILL_SANDBOX_BOAT_RESUME_WAIT_MS", "300")]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_s", "state": "starting" })), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(3), "{:?}", out.took);
    assert!(bodies(&mock, "POST", "/sandboxes/sbx_s/resume").is_empty());
}

#[test]
fn stop_and_destroy_wait_out_an_update() {
    let mock = Mock::start();
    // `400 stop_failed` while boat.dev updates it: asked again, then stopped.
    mock.add("sbx_s", "running", "default", json!({}));
    mock.state.lock().unwrap().stop_updating = 2;
    let out = mock.run(&["stop", "--", "sbx_s"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_s", "state": "stopped" })), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_s/stop").len(), 3);
    assert_eq!(mock.state.lock().unwrap().sandboxes["sbx_s"]["state"], "stopped");

    // A `409` while it reads `updating`: waited out, never said stopped before it is.
    mock.add("sbx_k", "updating", "default", json!({}));
    let done = later(&mock, "sbx_k", Duration::from_millis(150), "running");
    let out = mock.run(&["kill", "--", "sbx_k"]);
    done.join().unwrap();
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_k", "state": "stopped" })), "{}", out.stdout);
    assert!(bodies(&mock, "POST", "/sandboxes/sbx_k/stop").len() >= 2);
    assert_eq!(mock.state.lock().unwrap().sandboxes["sbx_k"]["state"], "stopped");

    // One that outlasts the call: its refusal, never stopped.
    mock.add("sbx_l", "running", "default", json!({}));
    mock.state.lock().unwrap().stop_updating = 10_000;
    let out = mock.run_with(&["stop", "--", "sbx_l"], None, &[("PILL_SANDBOX_BOAT_DEADLINE_MS", "400")]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("stop_failed")), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(3), "{:?}", out.took);
    assert_eq!(mock.state.lock().unwrap().sandboxes["sbx_l"]["state"], "running");
    mock.state.lock().unwrap().stop_updating = 0;

    // Destroyed while boat.dev updates it: its stop refused (`409`) until
    // the update is done, then asked again, never taken for stopped before.
    mock.add("sbx_v", "updating", "default", json!({}));
    let done = later(&mock, "sbx_v", Duration::from_millis(150), "running");
    let out = mock.run(&["destroy", "--", "sbx_v"]);
    done.join().unwrap();
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_v", "state": "destroyed" })), "{}", out.stdout);
    assert!(bodies(&mock, "POST", "/sandboxes/sbx_v/stop").len() >= 2, "asked again after the update");
    assert!(!mock.state.lock().unwrap().sandboxes.contains_key("sbx_v"));

    // Destroyed: its stop asked again after the update, then deleted.
    mock.add("sbx_d", "running", "default", json!({}));
    mock.state.lock().unwrap().stop_updating = 2;
    let out = mock.run(&["destroy", "--", "sbx_d"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_d", "state": "destroyed" })), "{}", out.stdout);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_d/stop").len(), 3);
    assert!(!mock.state.lock().unwrap().sandboxes.contains_key("sbx_d"));
}

/// Runs `verb` on `sbx_c`, in `state`, its stops refused by `conflicts`:
/// what it said, its stops and its deletes, and the state it is left in
/// (none once deleted).
fn conflicted(verb: &str, state: &str, conflicts: &[&'static str], look: Option<u16>, extra: &[(&str, &str)]) -> (Out, usize, usize, Option<String>) {
    let mock = Mock::start();
    mock.add("sbx_c", state, "default", json!({}));
    {
        let mut s = mock.state.lock().unwrap();
        s.stop_conflicts = conflicts.to_vec();
        s.look_refusal = look;
    }
    let out = mock.run_with(&[verb, "--", "sbx_c"], None, extra);
    let (stops, deletes) = (bodies(&mock, "POST", "/sandboxes/sbx_c/stop").len(), bodies(&mock, "DELETE", "/sandboxes/sbx_c").len());
    let left = mock.state.lock().unwrap().sandboxes.get("sbx_c").map(|sb| sb["state"].as_str().unwrap().to_owned());
    (out, stops, deletes, left)
}

/// An update that ends between a stop's `409` and the look after it reads
/// `running`: the stop is asked again, never given back nor taken for done.
#[test]
fn a_stop_refused_as_the_update_ends_is_asked_again() {
    for (verb, said, left) in [("stop", "stopped", Some("stopped")), ("kill", "stopped", Some("stopped")), ("destroy", "destroyed", None)] {
        let done = json!({ "id": "sbx_c", "state": said });
        let deletes = |n: usize| if verb == "destroy" { n } else { 0 };

        let (out, stops, deleted, now) = conflicted(verb, "updating", &["running"], None, &[]);
        assert_eq!((out.code, &out.json), (0, &done), "{verb}: {}", out.stdout);
        assert_eq!((stops, deleted, now.as_deref()), (2, deletes(2), left), "{verb}");

        // Another update between them starts the count again, whether a look
        // reads it or the stop's own `400 stop_failed` names it.
        for update in ["updating", STOP_FAILED] {
            let (out, stops, deleted, now) = conflicted(verb, "updating", &["running", "running", update, "running", "running"], None, &[]);
            assert_eq!((out.code, &out.json), (0, &done), "{verb} {update}: {}", out.stdout);
            assert_eq!((stops, deleted, now.as_deref()), (6, deletes(3), left), "{verb} {update}");
        }

        // Stopped by the time of the look: not asked again.
        let (out, stops, deleted, now) = conflicted(verb, "running", &["stopped"], None, &[]);
        assert_eq!((out.code, &out.json), (0, &done), "{verb}: {}", out.stdout);
        assert_eq!((stops, deleted, now.as_deref()), (1, deletes(2), left), "{verb}");
    }
}

/// A stop refused `409` for good while the sandbox runs is given back
/// promptly, and never taken for stopped: `destroy` asks no second delete.
#[test]
fn a_lasting_stop_conflict_is_given_back_promptly() {
    for verb in ["stop", "kill", "destroy"] {
        let deletes = usize::from(verb == "destroy");
        let (out, stops, deleted, now) = conflicted(verb, "running", &["running"; 50], None, &[]);
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("sandbox_busy")), "{verb}: {}", out.stdout);
        assert_eq!((stops, deleted, now.as_deref()), (3, deletes, Some("running")), "{verb}");
        assert!(out.took < Duration::from_secs(5), "{verb}: {:?}", out.took);

        // No time for the pause before the last ask: the `409`, never `timeout`.
        let (out, stops, deleted, now) = conflicted(verb, "running", &["running"; 50], None, &[("PILL_SANDBOX_BOAT_DEADLINE_MS", "4000"), ("PILL_SANDBOX_BOAT_POLL_MS", "10000")]);
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("sandbox_busy")), "{verb}: {}", out.stdout);
        assert_eq!((stops, deleted, now.as_deref()), (2, deletes, Some("running")), "{verb}");
    }
}

/// A look that fails after a stop's `409` says nothing of the sandbox: the
/// `409` is given back, never taken for stopped. One that finds it gone is
/// what `kill` and `destroy` asked for.
#[test]
fn a_failed_look_after_a_stop_conflict_is_never_taken_for_stopped() {
    for verb in ["stop", "kill", "destroy"] {
        let deletes = usize::from(verb == "destroy");
        for look in [500, 502, 404, 410] {
            let (out, stops, deleted, now) = conflicted(verb, "running", &["running"; 50], Some(look), &[]);
            if look < 500 && verb != "stop" {
                let said = if verb == "kill" { "stopped" } else { "destroyed" };
                assert_eq!((out.code, &out.json), (0, &json!({ "id": "sbx_c", "state": said })), "{verb} {look}: {}", out.stdout);
            } else {
                assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("sandbox_busy")), "{verb} {look}: {}", out.stdout);
            }
            assert_eq!((stops, deleted, now.as_deref()), (1, deletes, Some("running")), "{verb} {look}");
        }
    }
}

#[test]
fn exec_says_a_refusal_no_wait_gets_past_at_once() {
    let mock = Mock::start();
    mock.add("sbx_e", "running", "default", json!({}));
    mock.state.lock().unwrap().refused_once = true;
    let not_ready = |message: &str| json!({ "error": { "code": "sandbox_not_ready", "message": message } });
    for refused in [
        not_ready("Sandbox is not ready (state: archived)"),
        not_ready("Sandbox is not ready (state: error)"),
        not_ready("Sandbox sbx_e is in error: disk lost"),
        json!({ "error": { "code": "sandbox_running_stop_first", "message": "stop it first" } }),
        // Stopped under the command (boat.dev's auto-stop): no wait wakes it.
        json!({ "error": { "code": "machine_not_running", "message": "Sandbox sbx_e is stopped. Run `boat resume sbx_e`, then retry." } }),
    ] {
        mock.state.lock().unwrap().seen.clear();
        mock.state.lock().unwrap().conflicts = vec![refused.clone(); 50];
        let out = mock.run(&["exec", "--", "sbx_e", "true"]);
        assert_eq!((out.code, &out.json["error"]["code"]), (1, &refused["error"]["code"]), "{refused}: {}", out.stdout);
        // One ask, never the 3 s `exec` waits for a sandbox being made.
        assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_e/commands").len(), 1, "{refused}");
        assert!(out.took < Duration::from_secs(2), "{refused}: {:?}", out.took);
    }

    // Still being made or updated: asked again until it runs.
    mock.state.lock().unwrap().seen.clear();
    mock.state.lock().unwrap().conflicts = vec![
        not_ready("still provisioning"),
        not_ready("Sandbox is not ready (state: updating)"),
        json!({ "error": { "code": "sandbox_restoring", "message": "restoring" } }),
        json!({ "error": { "code": "machine_not_running", "message": "the machine is starting" } }),
    ];
    let out = mock.run_with(&["exec", "--", "sbx_e", "cat"], Some(b"ran"), &[]);
    assert_eq!((out.code, out.stdout.as_str()), (0, "ran"), "{} / {}", out.stdout, out.stderr);
    assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_e/commands").len(), 5);
}

/// What creating asked of boat.dev.
struct Asked {
    /// Each create's key.
    keys: Vec<Option<String>>,
    /// How many creates were asked.
    posts: usize,
    /// Each sandbox deleted, and the id its delete confirmed.
    deletes: Vec<(String, Option<String>)>,
}

fn asked(mock: &Mock) -> Asked {
    let s = mock.state.lock().unwrap();
    let posts = s.seen.iter().filter(|(m, t, _, _)| m == "POST" && t.ends_with("/sandboxes")).count();
    let deletes = s.seen.iter().filter(|(m, t, _, _)| m == "DELETE" && t.contains("/sandboxes/")).map(|(_, t, _, c)| (t.rsplit('/').next().unwrap_or("").to_owned(), c.clone())).collect();
    Asked { keys: s.keys.clone(), posts, deletes }
}

fn distinct(keys: &[Option<String>]) -> bool {
    keys.iter().all(Option::is_some) && keys.iter().collect::<std::collections::BTreeSet<_>>().len() == keys.len()
}

#[test]
fn create_retries_when_a_sandbox_lands_in_error_and_succeeds_on_a_fresh_one() {
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.boot_fails = 1;
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_r"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_2", "state": "running", "image": "default" }));
    let Asked { keys, posts, deletes } = asked(&mock);
    assert_eq!(posts, 2);
    // A fresh key: never answered the sandbox it deleted.
    assert!(keys.len() == 2 && distinct(&keys), "{keys:?}");
    assert_eq!(deletes, [("sbx_1".to_owned(), Some("sbx_1".to_owned()))]);
    assert!(!mock.state.lock().unwrap().sandboxes.contains_key("sbx_1"));
}

#[test]
fn create_fails_with_create_failed_after_exhausting_attempts() {
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.boot_fails = 5;
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_x"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("create_failed")), "{}", out.stdout);
    let message = out.json["error"]["message"].as_str().unwrap();
    assert!(message.contains("sbx_3 did not start (it is error)") && message.ends_with("(after 3 attempts)"), "{message}");
    let Asked { keys, posts, deletes } = asked(&mock);
    assert_eq!(posts, 3, "three attempts, no more");
    assert!(keys.len() == 3 && distinct(&keys), "{keys:?}");
    let deleted: Vec<_> = deletes.iter().map(|(id, confirmed)| (id.as_str(), confirmed.as_deref())).collect();
    assert_eq!(deleted, [("sbx_1", Some("sbx_1")), ("sbx_2", Some("sbx_2")), ("sbx_3", Some("sbx_3"))]);
    assert!(mock.state.lock().unwrap().sandboxes.is_empty(), "none left behind");
}

#[test]
fn create_retries_when_work_dir_setup_fails_on_first_sandbox() {
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.mkdir_fails = 1;
    }
    let out = mock.run(&["create", "--image", "small", "--thread", "thr_m"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_2", "state": "running", "image": "small" }));
    let Asked { keys, posts, deletes } = asked(&mock);
    assert_eq!(posts, 2);
    assert!(keys.len() == 2 && distinct(&keys), "{keys:?}");
    // The running one was stopped, then deleted: never left running.
    assert!(deletes.iter().all(|(id, confirmed)| id == "sbx_1" && confirmed.as_deref() == Some("sbx_1")) && !deletes.is_empty(), "{deletes:?}");
    let s = mock.state.lock().unwrap();
    assert!(!s.sandboxes.contains_key("sbx_1") && s.sandboxes["sbx_2"]["state"] == "ready");
    let mkdirs = s.seen.iter().filter(|(m, t, b, _)| m == "POST" && t.ends_with("/commands") && b["command"] == "mkdir -p /home/user/work").count();
    assert_eq!(mkdirs, 2);
}

#[test]
fn create_does_not_retry_non_transient_post_errors_or_past_create_wait() {
    // A refusal (the key, the account, the ask, the quota) is passed on at once.
    for (status, code) in [(403, "api_key_action_forbidden"), (429, "rate_limited"), (400, "invalid_request"), (422, "capacity_exhausted")] {
        let mock = Mock::start();
        mock.state.lock().unwrap().create_refusal = Some((status, code));
        let out = mock.run(&["create", "--image", "default", "--thread", "thr_n"]);
        assert_eq!(out.code, 1, "{status}: {}", out.stdout);
        assert_ne!(out.json["error"]["code"], "create_failed", "{status}: {}", out.stdout);
        let Asked { keys, posts, .. } = asked(&mock);
        assert_eq!((posts, keys.len()), (1, 1), "{status}: asked once, not again");
    }
    // No time left for another sandbox after a broken one: failed at once,
    // within the wait, with no attempt count to tell.
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.boot_fails = 3;
        s.fails_at_once = true;
    }
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_o"], None, &[("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "2000"), ("PILL_SANDBOX_BOAT_POLL_MS", "5000")]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("create_failed")), "{}", out.stdout);
    let message = out.json["error"]["message"].as_str().unwrap();
    assert!(message.contains("sbx_1 did not start (it is error)") && !message.contains("attempts"), "{message}");
    assert!(out.took < Duration::from_secs(2), "{:?}", out.took);
    let Asked { keys, posts, deletes } = asked(&mock);
    assert_eq!((posts, keys.len(), deletes.len()), (1, 1, 1));
}

/// pill's time for the call (`PILL_SANDBOX_TIMEOUT_S`) bounds `exec`: its
/// command's own time and its request's end before it, the command's
/// first, so boat.dev says it timed out before pill stops waiting; its
/// wait for a sandbox being made too. A command stopped says the time it
/// was given. Without it, 115 s as ever.
#[test]
fn pill_s_call_time_bounds_exec() {
    let mock = Mock::start();
    mock.add("sbx_t", "running", "default", json!({}));
    mock.state.lock().unwrap().refused_once = true;
    let last_timeout = |mock: &Mock| bodies(mock, "POST", "/sandboxes/sbx_t/commands").last().unwrap()["timeoutSeconds"].as_u64().unwrap();
    let given = [("PILL_SANDBOX_TIMEOUT_S", "60")];

    let out = mock.run_with(&["exec", "--", "sbx_t", "true"], None, &given);
    assert_eq!(out.code, 0, "{} / {}", out.stdout, out.stderr);
    let timeout = last_timeout(&mock);
    // 60 s given, 57 s to answer in: its request ends by then, and the
    // command a margin before it.
    assert!((40..57).contains(&timeout), "{timeout}");

    let out = mock.run(&["exec", "--", "sbx_t", "true"]);
    assert_eq!(out.code, 0, "{} / {}", out.stdout, out.stderr);
    assert_eq!(last_timeout(&mock), 115, "given no time: as ever");

    // Stopped by boat.dev: says the time it was given, not 115.
    for slow in ["slow", "slow408"] {
        let out = mock.run_with(&["exec", "--", "sbx_t", slow], None, &given);
        assert_eq!(out.code, 124, "{slow}: {} / {}", out.stdout, out.stderr);
        let timeout = last_timeout(&mock);
        assert!(timeout < 57 && out.stderr.contains(&format!("ran past {timeout} s and was stopped")), "{slow}: {timeout}: {}", out.stderr);
    }

    // pill's shortest call (5 s: 2 s to answer in) still runs its command.
    let out = mock.run_with(&["exec", "--", "sbx_t", "cat"], Some(b"quick"), &[("PILL_SANDBOX_TIMEOUT_S", "5")]);
    assert_eq!((out.code, out.stdout.as_str()), (0, "quick"), "{}", out.stderr);
    assert_eq!(last_timeout(&mock), 1);

    // A request boat.dev never answers is let go within the call's time.
    let out = mock.run_with(&["exec", "--", "sbx_t", "hang"], None, &[("PILL_SANDBOX_TIMEOUT_S", "6")]);
    assert_ne!(out.code, 0, "{} / {}", out.stdout, out.stderr);
    assert!(out.took < Duration::from_secs(5), "{:?}", out.took);

    // A sandbox still being made is waited for within the call's time, a
    // longer wait asked or not.
    let not_ready = json!({ "error": { "code": "sandbox_not_ready", "message": "still provisioning" } });
    mock.state.lock().unwrap().conflicts = vec![not_ready; 10_000];
    let out = mock.run_with(&["exec", "--", "sbx_t", "true"], None, &[("PILL_SANDBOX_TIMEOUT_S", "6"), ("PILL_SANDBOX_BOAT_EXEC_WAIT_MS", "30000"), ("PILL_SANDBOX_BOAT_POLL_MS", "50")]);
    assert_eq!(out.code, 1, "{} / {}", out.stdout, out.stderr);
    assert!(out.took < Duration::from_secs(5), "{:?}", out.took);
    mock.state.lock().unwrap().conflicts.clear();
}

/// A lost answer to `POST /sandboxes` (503) is asked again under the same
/// key: boat.dev makes one sandbox for it, never two.
#[test]
fn create_asks_a_transient_post_failure_again_under_the_same_key() {
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.post_busy = 1;
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_b"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_1", "state": "running", "image": "default" }));
    let Asked { keys, posts, deletes } = asked(&mock);
    assert_eq!(posts, 2);
    assert!(keys.len() == 2 && keys[0].is_some() && keys[0] == keys[1], "{keys:?}");
    assert!(deletes.is_empty(), "{deletes:?}");
    assert_eq!(mock.state.lock().unwrap().made, 1);
}

/// `create`'s answer for a sandbox that failed (`why`) and could not be deleted:
/// `starting`, with its id, and both reasons on one line of stderr.
fn kept(out: &Out, id: &str, why: &str) {
    assert_eq!((out.code, &out.json), (0, &json!({ "id": id, "state": "starting", "image": "default" })), "{}", out.stdout);
    let said = out.stderr.lines().collect::<Vec<_>>();
    assert!(said.len() == 1 && said[0].starts_with(&format!("warning: sandbox {id} failed and could not be deleted")) && said[0].contains(why) && said[0].contains("; its delete: "), "{}", out.stderr);
}

/// A failed sandbox boat.dev will not delete ends the tries: no fresh one
/// runs beside it, and it is answered by its id so pill can destroy it.
#[test]
fn create_asks_no_fresh_sandbox_when_the_failed_one_cannot_be_deleted() {
    // Failed to start, and its delete refused.
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.boot_fails = 3;
        s.delete_answer = Some(500);
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_d"]);
    kept(&out, "sbx_1", "sbx_1 did not start (it is error)");
    assert!(out.stderr.contains("500"), "{}", out.stderr);
    let Asked { posts, deletes, .. } = asked(&mock);
    assert_eq!((posts, deletes.len()), (1, 1));
    assert_eq!(mock.state.lock().unwrap().made, 1);

    // Running without its work folder, and its delete refused.
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.mkdir_fails = 3;
        s.delete_answer = Some(500);
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_e"]);
    kept(&out, "sbx_1", "sbx_1 could not make /home/user/work");
    let Asked { posts, .. } = asked(&mock);
    assert_eq!(posts, 1);
    assert_eq!(mock.state.lock().unwrap().made, 1);

    // The last attempt's sandbox not deleted: that one is answered.
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.boot_fails = 3;
        s.deletes_before_answer = 2;
        s.delete_answer = Some(500);
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_f"]);
    kept(&out, "sbx_3", "sbx_3 did not start (it is error)");
    assert_eq!(asked(&mock).posts, 3);

    // Already gone (404 or 410) is deleted: a fresh one is asked.
    for status in [404, 410] {
        let mock = Mock::start();
        {
            let mut s = mock.state.lock().unwrap();
            s.refused_once = true;
            s.boot_fails = 1;
            s.delete_answer = Some(status);
        }
        let out = mock.run(&["create", "--image", "default", "--thread", "thr_g"]);
        assert_eq!(out.code, 0, "{status}: {}", out.stdout);
        assert_eq!(out.json["id"], "sbx_2", "{status}");
        assert_eq!(asked(&mock).posts, 2, "{status}");
    }
}

/// A fresh sandbox is asked only while the wait leaves a `POST` its least
/// time (5 s): one begun later could not answer before pill stops waiting.
#[test]
fn create_asks_no_fresh_sandbox_without_time_for_its_post() {
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.boot_fails = 3;
        s.fails_at_once = true;
    }
    // 4 s: once the poll's pause (10 ms) would leave time, not the POST's 5 s.
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_p"], None, &[("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "4000")]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("create_failed")), "{}", out.stdout);
    let message = out.json["error"]["message"].as_str().unwrap();
    assert!(message.contains("sbx_1 did not start (it is error)") && !message.contains("attempts"), "{message}");
    let Asked { posts, deletes, .. } = asked(&mock);
    assert_eq!((posts, deletes.len()), (1, 1));
    assert!(out.took < Duration::from_secs(4), "{:?}", out.took);
}

/// A lost answer to `POST /sandboxes` is asked again only while the wait
/// leaves that `POST` its least time: otherwise the trouble is passed on.
#[test]
fn create_asks_a_lost_post_again_only_with_time_for_it() {
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.post_busy = 1;
    }
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_l"], None, &[("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "4000")]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("unavailable")), "{}", out.stdout);
    let Asked { keys, posts, .. } = asked(&mock);
    assert_eq!((posts, keys.len()), (1, 1));
    assert_eq!(mock.state.lock().unwrap().made, 0);
    assert!(out.took < Duration::from_secs(4), "{:?}", out.took);
}

/// A failed sandbox's delete that meets a moment's trouble (503) is asked
/// again once: deleted, so a fresh sandbox is asked.
#[test]
fn create_asks_a_failed_sandbox_s_delete_again_after_a_moment_s_trouble() {
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.boot_fails = 1;
        s.delete_busy = 1;
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_t"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_2", "state": "running", "image": "default" }));
    let Asked { posts, deletes, .. } = asked(&mock);
    assert_eq!(posts, 2);
    assert_eq!(deletes, [("sbx_1".to_owned(), Some("sbx_1".to_owned())), ("sbx_1".to_owned(), Some("sbx_1".to_owned()))]);
    assert!(!mock.state.lock().unwrap().sandboxes.contains_key("sbx_1"));
}

/// A lost answer to `POST /sandboxes` met, under the same key, with
/// `409 idempotency_in_progress` (boat.dev still making the sandbox for it)
/// is asked again under that key until boat.dev answers with the sandbox:
/// one made, never a second, and none left behind.
#[test]
fn create_asks_a_key_still_minting_again_under_the_same_key() {
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.post_busy = 1;
        s.post_minting = 2;
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_m"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_1", "state": "running", "image": "default" }));
    let Asked { keys, posts, deletes } = asked(&mock);
    assert_eq!(posts, 4);
    assert!(keys.len() == 4 && keys[0].is_some() && keys.iter().all(|k| *k == keys[0]), "{keys:?}");
    assert!(deletes.is_empty(), "{deletes:?}");
    assert_eq!(mock.state.lock().unwrap().made, 1);

    // Still making it when the wait leaves no time for another `POST`:
    // boat.dev's answer passed on, within the wait, under the one key.
    let mock = Mock::start();
    mock.state.lock().unwrap().post_minting = 10_000;
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_n"], None, &[("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "6000"), ("PILL_SANDBOX_BOAT_POLL_MS", "200")]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("idempotency_in_progress")), "{}", out.stdout);
    let Asked { keys, posts, .. } = asked(&mock);
    // A poll (200 ms) apart, and only while a poll and the `POST`'s 5 s
    // still fit the 6 s wait (begun before 0.8 s): 5 at most. Never asked
    // again without the pause.
    assert!((2..=5).contains(&posts), "{posts}");
    assert!(keys.iter().all(|k| k.is_some() && *k == keys[0]), "{keys:?}");
    assert_eq!(mock.state.lock().unwrap().made, 0);
    assert!(out.took < Duration::from_secs(6), "{:?}", out.took);
}

/// After `POST /sandboxes`, every call `create` makes ends within what is
/// left of its wait, never a fixed 25 s past it: a look, a failed one's
/// delete, and its work folder (left to `exec` when too little is left).
#[test]
fn create_ends_its_calls_after_the_post_within_the_wait() {
    let short = [("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "3000")];

    // A look boat.dev never answers: let go when the wait is up, starting.
    let mock = Mock::start();
    mock.state.lock().unwrap().look_hangs = true;
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_h"], None, &short);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_1", "state": "starting", "image": "default" }));
    assert!(out.took < Duration::from_secs(5), "{:?}", out.took);

    // Running with less than 5 s of the wait left: said running, its work
    // folder left to `exec`.
    let mock = Mock::start();
    mock.state.lock().unwrap().refused_once = true;
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_r"], None, &short);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_1", "state": "running", "image": "default" }));
    assert!(bodies(&mock, "POST", "/sandboxes/sbx_1/commands").is_empty());

    // A failed one's delete boat.dev never answers: let go within the
    // wait, and said with its id.
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.boot_fails = 1;
        s.fails_at_once = true;
        s.delete_hangs = true;
    }
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_x"], None, &short);
    kept(&out, "sbx_1", "sbx_1 did not start (it is error)");
    assert!(out.took < Duration::from_secs(5), "{:?}", out.took);
    assert_eq!((asked(&mock).posts, mock.state.lock().unwrap().made), (1, 1));
}

/// `destroy` asks a delete that met a moment's trouble (503) again once, as
/// `create` does for a sandbox without its work folder; a pause while
/// boat.dev updates it that outlasts the call gives the refusal back, never
/// a bare `timeout`.
#[test]
fn destroy_asks_a_troubled_delete_again_and_gives_back_its_last_refusal() {
    let mock = Mock::start();
    mock.add("sbx_t", "stopped", "default", json!({}));
    mock.state.lock().unwrap().delete_busy = 1;
    let out = mock.run(&["destroy", "--", "sbx_t"]);
    assert_eq!((out.code, out.json.clone()), (0, json!({ "id": "sbx_t", "state": "destroyed" })), "{}", out.stdout);
    assert_eq!(asked(&mock).deletes.len(), 2);
    assert!(!mock.state.lock().unwrap().sandboxes.contains_key("sbx_t"));

    // Running without its work folder, and its delete troubled once:
    // stopped, deleted, and a fresh one asked.
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.mkdir_fails = 1;
        s.delete_busy = 1;
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_w"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_2", "state": "running", "image": "default" }));
    assert!(!mock.state.lock().unwrap().sandboxes.contains_key("sbx_1"));
    assert_eq!(asked(&mock).posts, 2);

    // An update that outlasts the call: its refusal, never `timeout`.
    let mock = Mock::start();
    mock.add("sbx_u", "running", "default", json!({}));
    mock.state.lock().unwrap().stop_updating = 10_000;
    let out = mock.run_with(&["destroy", "--", "sbx_u"], None, &[("PILL_SANDBOX_BOAT_DEADLINE_MS", "1500"), ("PILL_SANDBOX_BOAT_POLL_MS", "2000")]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("stop_failed")), "{}", out.stdout);
    assert!(out.took < Duration::from_secs(3), "{:?}", out.took);
    assert!(mock.state.lock().unwrap().sandboxes.contains_key("sbx_u"));
}

/// Lost answers to `POST /sandboxes` are asked again under its one key
/// whether or not boat.dev said it was still minting between them (a
/// `503`, then `409 idempotency_in_progress`, then a `502`): one sandbox
/// made, none deleted. Twice at most, as E2B: a third is passed on.
#[test]
fn create_asks_lost_answers_again_under_the_key_around_a_minting_409() {
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.post_answers = vec![503, 409, 502];
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_k"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_1", "state": "running", "image": "default" }));
    let Asked { keys, posts, deletes } = asked(&mock);
    assert_eq!(posts, 4);
    assert!(keys.len() == 4 && keys[0].is_some() && keys.iter().all(|k| *k == keys[0]), "{keys:?}");
    assert!(deletes.is_empty(), "{deletes:?}");
    assert_eq!(mock.state.lock().unwrap().made, 1);

    // A third lost answer: passed on, under the one key, nothing made.
    let mock = Mock::start();
    mock.state.lock().unwrap().post_answers = vec![503, 409, 502, 504];
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_k"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("unavailable")), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("504"), "{}", out.stdout);
    let Asked { keys, posts, deletes } = asked(&mock);
    assert_eq!(posts, 4);
    assert!(keys.iter().all(|k| k.is_some() && *k == keys[0]), "{keys:?}");
    assert!(deletes.is_empty(), "{deletes:?}");
    assert_eq!(mock.state.lock().unwrap().made, 0);
}

/// A refusal after a lost answer, or after boat.dev said it was making the
/// sandbox, is about that ask alone: one may have been made, so it is never
/// said in a code that says none was. A first ask's refusal is as it was.
#[test]
fn a_refusal_after_a_lost_answer_never_says_nothing_was_made() {
    let run = |answers: &[u16]| {
        let mock = Mock::start();
        mock.state.lock().unwrap().post_answers = answers.to_vec();
        let out = mock.run(&["create", "--image", "default", "--thread", "thr_l", "--ttl", "4500", "--job", "job_l"]);
        assert_eq!(out.code, 1, "{answers:?}: {}", out.stdout);
        assert_eq!(asked(&mock).posts, answers.len(), "{answers:?}");
        (out.json["error"]["code"].as_str().unwrap().to_owned(), out.json["error"]["message"].as_str().unwrap().to_owned())
    };
    for lost in [503, 409] {
        for refused in [429, 401, 403] {
            let (code, message) = run(&[lost, refused]);
            assert_eq!(code, "create_failed", "{lost}, {refused}: {message}");
            assert!(message.contains(&refused.to_string()) && message.contains("may have been made"), "{message}");
        }
    }
    for (refused, code) in [(429, "rate_limited"), (401, "unauthorized"), (403, "api_key_action_forbidden")] {
        assert_eq!(run(&[refused]).0, code, "a first ask's");
    }
}

/// A size the plan does not have, or too small for the warm base, is
/// `size_refused`, asked once: the hub tries the next provider and counts
/// nothing against boat.dev. With no size asked it keeps what it says, and
/// after a lost answer it never says nothing was made.
#[test]
fn a_size_boat_dev_will_not_give_is_size_refused() {
    const PLAN: &str = r#"{"error":{"code":"machine_class_plan_required","message":"xlarge needs a larger plan"}}"#;
    const SMALL: &str = r#"{"error":{"code":"type_too_small","message":"its data would not fit"}}"#;
    let run = |more: &[&str], answers: &[(u16, &'static str)]| {
        let mock = Mock::start();
        mock.state.lock().unwrap().raw_posts = answers.iter().map(|(status, body)| ("/sandboxes", *status, *body)).collect();
        let args = [&["create", "--thread", "thr_z", "--ttl", "4500", "--job", "job_z"], more].concat();
        let out = mock.run_with(&args, None, &[("PILL_SANDBOX_BOAT_POLL_MS", "50")]);
        assert_eq!(out.code, 1, "{more:?}: {}", out.stdout);
        assert_eq!((asked(&mock).posts, mock.state.lock().unwrap().made), (answers.len(), 0), "{more:?}");
        out.json["error"]["code"].as_str().unwrap().to_owned()
    };
    assert_eq!(run(&["--image", "default", "--size", "xlarge"], &[(403, PLAN)]), "size_refused");
    assert_eq!(run(&["--image", "xlarge"], &[(403, PLAN)]), "size_refused");
    assert_eq!(run(&["--image", "default", "--from", "pill-base", "--size", "default"], &[(400, SMALL)]), "size_refused");
    assert_eq!(run(&["--image", "default", "--from", "pill-base"], &[(403, PLAN)]), "unauthorized");
    assert_eq!(run(&["--image", "default", "--size", "xlarge"], &[(503, BUSY), (403, PLAN)]), "create_failed");
}

/// A `503` that says only that boat.dev is busy (its `service_unavailable`,
/// or one with no code) is asked again twice under the one key, then said
/// `overloaded`, so the hub asks later. One that names its capacity, last,
/// keeps its own code.
#[test]
fn create_says_overloaded_when_boat_dev_stays_busy() {
    for (bodies, code, message) in [
        ([BUSY; 3], "overloaded", BUSY_SAID),
        ([""; 3], "overloaded", "boat.dev answered 503 (http_503)"),
        (["<html>Service Unavailable</html>"; 3], "overloaded", "boat.dev answered 503 (http_503)"),
        ([r#"{"error":{"code":"capacity_exhausted","message":"no room"}}"#; 3], "capacity_exhausted", "boat.dev answered 503 (capacity_exhausted): no room"),
    ] {
        let mock = Mock::start();
        mock.state.lock().unwrap().raw_posts = bodies.map(|body| ("/sandboxes", 503, body)).to_vec();
        let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_q"], None, &[("PILL_SANDBOX_BOAT_POLL_MS", "100")]);
        assert_eq!((out.code, out.json["error"]["code"].as_str(), out.json["error"]["message"].as_str()), (1, Some(code), Some(message)), "{}", out.stdout);
        // A poll's pause, then two.
        assert!(out.took >= Duration::from_millis(300), "{:?}", out.took);
        let Asked { keys, posts, deletes } = asked(&mock);
        assert_eq!((posts, keys.len(), deletes.len()), (3, 3, 0));
        assert!(keys[0].is_some() && keys.iter().all(|k| *k == keys[0]), "{keys:?}");
        assert_eq!(mock.state.lock().unwrap().made, 0);
    }
}

/// A refusal after a busy `503` never says nothing was made: that answer may
/// have been lost with a sandbox behind it.
#[test]
fn create_refused_after_a_busy_503_says_one_may_have_been_made() {
    for (status, refusal) in [(401, r#"{"error":{"code":"unauthorized","message":"no"}}"#), (429, r#"{"error":{"code":"rate_limited","message":"no"}}"#)] {
        let mock = Mock::start();
        mock.state.lock().unwrap().raw_posts = vec![("/sandboxes", 503, BUSY), ("/sandboxes", status, refusal)];
        let out = mock.run(&["create", "--image", "default", "--thread", "thr_q", "--ttl", "4500", "--job", "job_q"]);
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("create_failed")), "{}", out.stdout);
        let message = out.json["error"]["message"].as_str().unwrap();
        assert!(message.contains(&status.to_string()) && message.contains("may have been made"), "{message}");
        assert_eq!(asked(&mock).posts, 2);
    }
}

/// After a lost answer, a refusal in a code that does not say nothing was
/// made keeps it, so a job may still wait for room; only one that says so is
/// `create_failed`.
#[test]
fn a_capacity_refusal_after_a_lost_answer_keeps_its_code() {
    const MINTING: &str = r#"{"error":{"code":"idempotency_in_progress","message":"retry shortly with the same key"}}"#;
    const FULL: &str = r#"{"error":{"code":"capacity_exhausted","message":"no room"}}"#;
    const BROKE: &str = r#"{"error":{"code":"internal","message":"no"}}"#;
    const NO_KEY: &str = r#"{"error":{"code":"unauthorized","message":"no"}}"#;
    const NOT_ALLOWED: &str = r#"{"error":{"code":"api_key_action_forbidden","message":"no"}}"#;
    const TOO_MANY: &str = r#"{"error":{"code":"rate_limited","message":"no"}}"#;
    for (lost, body) in [(503, BUSY), (409, MINTING)] {
        // A `503` is asked again, twice in all, whatever it names.
        let full_503s = if lost == 503 { 2 } else { 3 };
        for (status, refusal, times, code) in [
            (422, FULL, 1, "capacity_exhausted"),
            (503, FULL, full_503s, "capacity_exhausted"),
            (500, BROKE, 1, "internal"),
            (401, NO_KEY, 1, "create_failed"),
            (403, NOT_ALLOWED, 1, "create_failed"),
            (429, TOO_MANY, 1, "create_failed"),
        ] {
            let mock = Mock::start();
            let mut answers = vec![("/sandboxes", lost, body)];
            answers.extend(std::iter::repeat_n(("/sandboxes", status, refusal), times));
            let posts = answers.len();
            mock.state.lock().unwrap().raw_posts = answers;
            let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_q", "--ttl", "4500", "--job", "job_q"], None, &[("PILL_SANDBOX_BOAT_POLL_MS", "50")]);
            assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some(code)), "{lost}, {status}: {}", out.stdout);
            let message = out.json["error"]["message"].as_str().unwrap();
            assert_eq!(message.contains("may have been made"), code == "create_failed", "{lost}, {status}: {message}");
            assert_eq!(asked(&mock).posts, posts, "{lost}, {status}");
            assert_eq!(mock.state.lock().unwrap().made, 0);
        }
    }
}

/// Each re-ask needs its own pause and the `POST`'s least time (5 s) left:
/// of 7.5 s, the first (1 s) fits and the second (2 s more) does not, so it
/// is not slept for.
#[test]
fn create_asks_a_busy_boat_dev_again_only_while_the_longer_pause_fits() {
    let mock = Mock::start();
    mock.state.lock().unwrap().raw_posts = vec![("/sandboxes", 503, BUSY); 3];
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_q"], None, &[("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "7500"), ("PILL_SANDBOX_BOAT_POLL_MS", "1000")]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("overloaded")), "{}", out.stdout);
    assert_eq!(asked(&mock).posts, 2);
    assert!(out.took >= Duration::from_secs(1) && out.took < Duration::from_secs(3), "{:?}", out.took);
}

/// `resume` says a busy boat.dev `overloaded` too, asked once: the hub asks
/// again later. `exec`, whose command may have run, says it as it came.
#[test]
fn resume_says_overloaded_when_boat_dev_is_busy_and_exec_does_not() {
    for (body, own, message) in [(BUSY, "service_unavailable", BUSY_SAID), ("", "http_503", "boat.dev answered 503 (http_503)")] {
        let mock = Mock::start();
        mock.add("sbx_z", "archived", "default", json!({}));
        mock.state.lock().unwrap().raw_posts = vec![("/resume", 503, body)];
        let out = mock.run(&["resume", "--", "sbx_z"]);
        assert_eq!((out.code, out.json["error"]["code"].as_str(), out.json["error"]["message"].as_str()), (1, Some("overloaded"), Some(message)), "{}", out.stdout);
        assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_z/resume").len(), 1);

        mock.add("sbx_y", "running", "default", json!({}));
        mock.state.lock().unwrap().raw_posts = vec![("/commands", 503, body)];
        let out = mock.run(&["exec", "--", "sbx_y", "true"]);
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some(own)), "{}", out.stdout);
        assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_y/commands").len(), 1);
    }
}

/// A sandbox boat.dev made and then refuses to show is there all the same:
/// deleted, and never told as a refusal to make it. One that cannot be deleted
/// is answered by its id.
#[test]
fn a_look_refused_once_made_deletes_the_sandbox_and_says_its_id() {
    for status in [401, 403] {
        for deletes in [true, false] {
            let mock = Mock::start();
            {
                let mut s = mock.state.lock().unwrap();
                s.look_refusal = Some(status);
                s.delete_answer = (!deletes).then_some(500);
            }
            let out = mock.run(&["create", "--image", "default", "--thread", "thr_l", "--ttl", "4500", "--job", "job_l"]);
            if deletes {
                assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("create_failed")), "{status}: {}", out.stdout);
                let message = out.json["error"]["message"].as_str().unwrap();
                assert!(message.contains("sandbox sbx_1") && message.contains(&status.to_string()), "{message}");
                assert_eq!(out.stderr, "");
            } else {
                kept(&out, "sbx_1", &format!("could not be looked at: boat.dev answered {status}"));
            }
            assert_eq!(mock.state.lock().unwrap().sandboxes.contains_key("sbx_1"), !deletes, "{status}");
            assert_eq!(asked(&mock).posts, 1, "no fresh one is asked");
        }
    }
}

/// The work folder's `mkdir` ends within what is left of `create`'s wait,
/// and one cut short by that wait alone (never answered, or a sandbox still
/// being made past it) leaves the sandbox running unchecked, as one with
/// too little of the wait left to begin it: `exec` makes the folder. It is
/// never deleted, and no fresh one is asked.
#[test]
fn create_says_running_when_the_wait_alone_cuts_its_mkdir_short() {
    let wait = [("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "8000"), ("PILL_SANDBOX_BOAT_EXEC_WAIT_MS", "30000"), ("PILL_SANDBOX_BOAT_POLL_MS", "50")];
    let not_ready = json!({ "error": { "code": "sandbox_not_ready", "message": "still provisioning" } });
    for hangs in [true, false] {
        let mock = Mock::start();
        {
            let mut s = mock.state.lock().unwrap();
            s.refused_once = true;
            if hangs {
                s.mkdir_hangs = true;
            } else {
                s.conflicts = vec![not_ready.clone(); 10_000];
            }
        }
        let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_c"], None, &wait);
        assert_eq!(out.code, 0, "hangs {hangs}: {} / {}", out.stdout, out.stderr);
        assert_eq!(out.json, json!({ "id": "sbx_1", "state": "running", "image": "default" }), "hangs {hangs}");
        // Let go by the wait's end (the hub keeps 3 s past it), never the
        // `mkdir`'s own 15 s, or 10 s of asking again.
        assert!(out.took < Duration::from_secs(9), "hangs {hangs}: {:?}", out.took);
        let Asked { posts, deletes, .. } = asked(&mock);
        assert_eq!((posts, deletes.len()), (1, 0), "hangs {hangs}");
        let s = mock.state.lock().unwrap();
        assert_eq!(s.made, 1, "hangs {hangs}");
        assert_eq!(s.sandboxes["sbx_1"]["state"], "ready", "hangs {hangs}: never stopped");
        assert!(s.seen.iter().all(|(m, t, _, _)| !t.ends_with("/stop") || m != "POST"), "hangs {hangs}");
    }

    // A refusal no wait gets past still fails the sandbox: deleted, and a
    // fresh one asked.
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.conflicts = vec![json!({ "error": { "code": "sandbox_not_ready", "message": "Sandbox sbx_1 is in error: disk lost" } })];
    }
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_c"], None, &wait);
    assert_eq!(out.code, 0, "{} / {}", out.stdout, out.stderr);
    assert_eq!(out.json["id"], "sbx_2");
    assert_eq!(asked(&mock).deletes.first().map(|(id, _)| id.as_str()), Some("sbx_1"));
}

/// A work folder `mkdir` boat.dev stops at its time (`timedOut`) is kept
/// only when the wait cut that time short of the `mkdir`'s own 15 s: said
/// running, never deleted. Given its whole 15 s, it took too long: the
/// sandbox is deleted and a fresh one asked.
#[test]
fn create_keeps_a_sandbox_only_when_the_wait_cut_its_timed_out_mkdir() {
    // An 8 s wait leaves the `mkdir` about 5 s: cut, kept.
    let wait = [("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "8000"), ("PILL_SANDBOX_BOAT_EXEC_WAIT_MS", "30000"), ("PILL_SANDBOX_BOAT_POLL_MS", "50")];
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.mkdir_times_out = 1;
    }
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_c"], None, &wait);
    assert_eq!(out.code, 0, "{} / {}", out.stdout, out.stderr);
    assert_eq!(out.json, json!({ "id": "sbx_1", "state": "running", "image": "default" }));
    let mkdirs = bodies(&mock, "POST", "/sandboxes/sbx_1/commands");
    assert!(mkdirs.len() == 1 && mkdirs[0]["timeoutSeconds"].as_u64().is_some_and(|t| t < 15), "{mkdirs:?}");
    let Asked { posts, deletes, .. } = asked(&mock);
    assert_eq!((posts, deletes.len()), (1, 0));
    assert_eq!(mock.state.lock().unwrap().sandboxes["sbx_1"]["state"], "ready", "never stopped");

    // The default wait gives it all 15 s: it took too long, so that sandbox
    // is deleted and a fresh one asked.
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.mkdir_times_out = 1;
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_d"]);
    assert_eq!(out.code, 0, "{} / {}", out.stdout, out.stderr);
    assert_eq!(out.json, json!({ "id": "sbx_2", "state": "running", "image": "default" }));
    let mkdirs = bodies(&mock, "POST", "/sandboxes/sbx_1/commands");
    assert!(mkdirs.len() == 1 && mkdirs[0]["timeoutSeconds"] == 15, "{mkdirs:?}");
    let Asked { posts, deletes, .. } = asked(&mock);
    assert_eq!(posts, 2);
    assert!(!deletes.is_empty() && deletes.iter().all(|(id, _)| id == "sbx_1"), "{deletes:?}");
    assert!(!mock.state.lock().unwrap().sandboxes.contains_key("sbx_1"));

    // Every attempt's `mkdir` timed out with its whole time: `create_failed`,
    // saying it took too long.
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.refused_once = true;
        s.mkdir_times_out = 3;
    }
    let out = mock.run(&["create", "--image", "default", "--thread", "thr_e"]);
    assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("create_failed")), "{}", out.stdout);
    let message = out.json["error"]["message"].as_str().unwrap();
    assert!(message.contains("sbx_3 could not make /home/user/work: it took too long") && message.ends_with("(after 3 attempts)"), "{message}");
    let Asked { posts, deletes, .. } = asked(&mock);
    assert_eq!(posts, 3);
    assert_eq!(deletes.first().map(|(id, _)| id.as_str()), Some("sbx_1"));
    assert!(mock.state.lock().unwrap().sandboxes.is_empty(), "none left behind");
}

/// `destroy` gives back the newest refusal when its time runs out: a stop
/// that answers only as the time ends gives the delete's `409`, never a
/// bare `timeout`, and never an older `503` asked again before it.
#[test]
fn destroy_gives_back_its_newest_refusal_when_a_slow_stop_spends_its_time() {
    for busy in [0, 1] {
        let mock = Mock::start();
        mock.add("sbx_s", "running", "default", json!({}));
        {
            let mut s = mock.state.lock().unwrap();
            s.delete_busy = busy;
            s.stop_delay = Duration::from_millis(1850);
        }
        let out = mock.run_with(&["destroy", "--", "sbx_s"], None, &[("PILL_SANDBOX_BOAT_DEADLINE_MS", "2000")]);
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("sandbox_running")), "busy {busy}: {}", out.stdout);
        assert!(out.json["error"]["message"].as_str().unwrap().contains("409"), "busy {busy}: {}", out.stdout);
        assert_eq!(asked(&mock).deletes.len(), 1 + busy as usize, "busy {busy}");
        assert_eq!(mock.state.lock().unwrap().sandboxes["sbx_s"]["state"], "stopped", "busy {busy}");
    }
}

/// A stop still unanswered when its time runs out is `network` (no answer),
/// never the older refusal it was asked again after.
#[test]
fn a_stop_with_no_answer_in_time_is_not_given_back_as_an_older_refusal() {
    for verb in ["stop", "kill", "destroy"] {
        let mock = Mock::start();
        mock.add("sbx_s", "running", "default", json!({}));
        {
            let mut s = mock.state.lock().unwrap();
            s.stop_updating = 1;
            s.stop_delay = Duration::from_secs(30);
        }
        let out = mock.run_with(&[verb, "--", "sbx_s"], None, &[("PILL_SANDBOX_BOAT_DEADLINE_MS", "2500")]);
        assert_eq!((out.code, out.json["error"]["code"].as_str()), (1, Some("network")), "{verb}: {}", out.stdout);
        assert!(out.took < Duration::from_secs(10), "{verb}: {:?}", out.took);
        assert_eq!(bodies(&mock, "POST", "/sandboxes/sbx_s/stop").len(), 2, "{verb}");
    }
}

/// A new sandbox stuck starting past its boot wait is deleted and a fresh
/// one asked under a new key, long before `create`'s whole wait is up.
#[test]
fn create_deletes_a_sandbox_stuck_starting_and_succeeds_on_a_fresh_one() {
    for stuck in ["provisioning", "starting"] {
        let mock = Mock::start();
        {
            let mut s = mock.state.lock().unwrap();
            s.refused_once = true;
            s.stuck_boots = vec![stuck];
        }
        let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_s"], None, &[("PILL_SANDBOX_BOAT_BOOT_WAIT_MS", "1200")]);
        assert_eq!(out.code, 0, "{stuck}: {}", out.stdout);
        assert_eq!(out.json, json!({ "id": "sbx_2", "state": "running", "image": "default" }), "{stuck}");
        assert!(out.took >= Duration::from_millis(1200) && out.took < Duration::from_secs(10), "{stuck}: {:?}", out.took);
        let Asked { keys, posts, deletes } = asked(&mock);
        assert_eq!(posts, 2, "{stuck}");
        assert!(keys.len() == 2 && distinct(&keys), "{stuck}: {keys:?}");
        assert_eq!(deletes, [("sbx_1".to_owned(), Some("sbx_1".to_owned()))], "{stuck}");
        assert!(!mock.state.lock().unwrap().sandboxes.contains_key("sbx_1"), "{stuck}");
    }
}

/// One stuck starting that boat.dev will not delete is handed back
/// `starting`, so pill knows of it and can delete it later: no fresh one is
/// asked, and the rest of the wait is not spent on it. It is given up at its
/// boot wait, not a poll later: the 3.2 s fall between two polls (3 s
/// apart), so it is back before the second, at 6 s.
#[test]
fn create_hands_back_starting_when_the_stuck_one_cannot_be_deleted() {
    let mock = Mock::start();
    {
        let mut s = mock.state.lock().unwrap();
        s.stuck_boots = vec!["starting"];
        s.delete_answer = Some(500);
    }
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_d"], None, &[("PILL_SANDBOX_BOAT_BOOT_WAIT_MS", "3200"), ("PILL_SANDBOX_BOAT_POLL_MS", "3000")]);
    assert_eq!(out.code, 0, "{} / {}", out.stdout, out.stderr);
    assert_eq!(out.json, json!({ "id": "sbx_1", "state": "starting", "image": "default" }));
    assert!(out.took >= Duration::from_millis(3200) && out.took < Duration::from_secs(6), "{:?}", out.took);
    let Asked { posts, deletes, .. } = asked(&mock);
    assert_eq!((posts, deletes.len()), (1, 1), "{deletes:?}");
    let s = mock.state.lock().unwrap();
    assert_eq!(s.made, 1);
    assert!(s.sandboxes.contains_key("sbx_1"), "still there for pill to delete");
}

/// The last sandbox `create` may make is never given up early: it is kept,
/// and said starting once the whole wait is up.
#[test]
fn create_keeps_its_last_sandbox_when_every_one_is_stuck_starting() {
    let mock = Mock::start();
    mock.state.lock().unwrap().stuck_boots = vec!["starting"; 3];
    let out = mock.run_with(&["create", "--image", "default", "--thread", "thr_a"], None, &[("PILL_SANDBOX_BOAT_BOOT_WAIT_MS", "200"), ("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "8000")]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!(out.json, json!({ "id": "sbx_3", "state": "starting", "image": "default" }));
    assert!(out.took >= Duration::from_secs(8), "{:?}", out.took);
    let Asked { keys, posts, deletes } = asked(&mock);
    assert_eq!(posts, 3);
    assert!(keys.len() == 3 && distinct(&keys), "{keys:?}");
    let deleted: Vec<_> = deletes.iter().map(|(id, confirmed)| (id.as_str(), confirmed.as_deref())).collect();
    assert_eq!(deleted, [("sbx_1", Some("sbx_1")), ("sbx_2", Some("sbx_2"))]);
    assert!(mock.state.lock().unwrap().sandboxes.contains_key("sbx_3"));
}

/// `create` leaves its one sandbox alone past `boot_wait` ms, and says it
/// starting once the whole wait is up. The wait (6.5 s) leaves time for a
/// fresh one's `POST` (5 s) well past the boot wait, so only what `set`
/// and `args` ask keeps the sandbox.
fn left_starting(set: impl FnOnce(&mut State), args: &[&str], boot_wait: &str) {
    let mock = Mock::start();
    set(&mut mock.state.lock().unwrap());
    let args = [&["create", "--image", "default", "--thread", "thr_k"], args].concat();
    let out = mock.run_with(&args, None, &[("PILL_SANDBOX_BOAT_BOOT_WAIT_MS", boot_wait), ("PILL_SANDBOX_BOAT_CREATE_WAIT_MS", "6500")]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    assert_eq!((out.json["id"].as_str(), out.json["state"].as_str()), (Some("sbx_1"), Some("starting")), "{}", out.stdout);
    assert!(out.took >= Duration::from_millis(6500), "{:?}", out.took);
    let Asked { posts, deletes, .. } = asked(&mock);
    assert_eq!((posts, deletes.len()), (1, 0), "{deletes:?}");
    assert!(mock.state.lock().unwrap().sandboxes.contains_key("sbx_1"));
}

#[test]
fn create_never_gives_up_a_sandbox_starting_from_a_warm_base() {
    let base = json!({ "name": "pill-base", "status": "ready", "sourceSandboxId": "bx_1", "createdAt": "2026-12-01T00:00:00Z" });
    left_starting(
        |s| {
            s.stuck_boots = vec!["starting"];
            s.snapshots.insert("pill-base".into(), base);
        },
        &["--from", "pill-base"],
        "200",
    );
}

#[test]
fn create_never_gives_up_a_sandbox_boat_dev_is_updating() {
    left_starting(|s| s.stuck_boots = vec!["updating"], &[], "200");
}

/// boat.dev's API is what is in trouble, not the sandbox.
#[test]
fn create_never_gives_up_a_sandbox_no_look_has_reached() {
    left_starting(|s| s.look_refusal = Some(503), &[], "200");
    // Looks asked too often: no refusal of the sandbox, made already.
    left_starting(|s| s.look_refusal = Some(429), &[], "200");
    left_starting(|s| s.look_hangs = true, &[], "200");
}

/// Said starting once, then no look answered: it may run by now, so what
/// boat.dev last said of it is not enough to delete it. The boot wait is
/// long enough that a slow first look still ends within it.
#[test]
fn create_never_gives_up_a_sandbox_the_latest_look_did_not_reach() {
    left_starting(
        |s| {
            s.stuck_boots = vec!["starting"];
            s.looks_before_refusal = 1;
            s.look_refusal = Some(503);
        },
        &[],
        "1000",
    );
}

#[test]
fn create_never_gives_up_a_sandbox_early_with_a_boot_wait_of_zero() {
    left_starting(|s| s.stuck_boots = vec!["starting"], &[], "0");
}
