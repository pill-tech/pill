//! `pill-sandbox-modal` run as pill runs it, against a stand-in Modal
//! (gRPC over HTTP/2, tests/support) that keeps sandboxes, builds images,
//! routes commands, and hands out connect tokens and tunnels.

mod support;

use base64::Engine;
use pill_sandbox_modal::proto;
use pill_sandbox_sdk::testing::{conformance, Fault, MockApi, Plugin, Reply, Seen};
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use support::{method, ok, sent, stream, Bridge};

const TOKEN_ID: &str = "ak-test0id0123456";
const TOKEN_SECRET: &str = "as-test0secret0abcdef";
/// The command router's key: never printed, success or failure.
const JWT: &str = "eyJhbGciOiJ.router-jwt-9f8e7d";
/// A connect token: printed by `endpoint` alone, never on a failure.
const CONNECT: &str = "ct-0123456789abcdef";

#[derive(Default)]
struct Sbx {
    tags: Vec<(String, String)>,
    created_at: f64,
    /// Ended (terminated): no task, a result.
    ended: bool,
    /// Still starting: no task yet.
    starting: bool,
}

#[derive(Default)]
struct State {
    sandboxes: BTreeMap<String, Sbx>,
    made: u32,
    /// The router's address (the bridge), set once it runs.
    router: String,
    /// Each command's args, its stdin and whether stdin was closed.
    commands: Vec<Vec<String>>,
    stdin: Vec<u8>,
    stdin_offsets: Vec<u64>,
    stdin_eof: bool,
    /// What the next command answers: stdout, stderr, how it ended.
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    exit: Option<proto::ExitStatus>,
    /// The app is not there for a look-up.
    no_app: bool,
    /// The image builds (answers no result) before it is ready.
    building: bool,
    /// The image build fails.
    build_fails: bool,
    /// The router echoes its key back in an error.
    router_leaks: bool,
    /// The connect token's URL is plain `http://` to a host.
    plain_url: bool,
    /// The router's address is never given: the ask stalls.
    router_stalls: bool,
    /// The list ignores its tag filter.
    list_ignores_tags: bool,
    /// A sandbox is made already ended; terminating one is refused.
    made_ended: bool,
    terminate_refused: bool,
}

struct Modal {
    mock: MockApi,
    bridge: Bridge,
    state: Arc<Mutex<State>>,
}

fn sandbox_tags(s: &Sbx) -> Vec<proto::SandboxTag> {
    s.tags.iter().map(|(k, v)| proto::SandboxTag { tag_name: k.clone(), tag_value: v.clone() }).collect()
}

fn answer(state: &Mutex<State>, req: &Seen) -> Reply {
    let mut st = state.lock().unwrap();
    let not_found = || Reply::error(404, "not_found", "no such sandbox");
    match method(req) {
        "AppGetOrCreate" => {
            let r: proto::AppGetOrCreateRequest = sent(req);
            if st.no_app && r.object_creation_type == 0 {
                return Reply::error(404, "not_found", "no such app");
            }
            ok(&proto::AppGetOrCreateResponse { app_id: "ap-1".into() })
        }
        "ImageGetOrCreate" => {
            let result = (!st.building).then(|| proto::GenericResult { status: 1, ..Default::default() });
            ok(&proto::ImageGetOrCreateResponse { image_id: "im-1".into(), result })
        }
        "ImageJoinStreaming" => {
            let status = if st.build_fails { 2 } else { 1 };
            stream(&[
                proto::ImageJoinStreamingResponse { result: None, entry_id: "e1".into(), eof: false },
                proto::ImageJoinStreamingResponse { result: Some(proto::GenericResult { status, exception: "apt failed".into(), exitcode: 1 }), entry_id: "e2".into(), eof: true },
            ])
        }
        "SandboxCreate" => {
            let r: proto::SandboxCreateRequest = sent(req);
            st.made += 1;
            let (made, ended) = (st.made, st.made_ended);
            let id = format!("sb-{made}");
            let tags = r.tags.iter().map(|t| (t.tag_name.clone(), t.tag_value.clone())).collect();
            st.sandboxes.insert(id.clone(), Sbx { tags, created_at: 1_000.0 + f64::from(made), ended, ..Default::default() });
            ok(&proto::SandboxCreateResponse { sandbox_id: id })
        }
        "SandboxGetTaskId" => {
            let r: proto::SandboxGetTaskIdRequest = sent(req);
            let Some(s) = st.sandboxes.get(&r.sandbox_id) else { return not_found() };
            let res = match (s.ended, s.starting) {
                (true, _) => proto::SandboxGetTaskIdResponse { task_id: None, task_result: Some(proto::GenericResult { status: 3, ..Default::default() }) },
                (false, true) => proto::SandboxGetTaskIdResponse::default(),
                _ => proto::SandboxGetTaskIdResponse { task_id: Some(format!("ta-{}", r.sandbox_id)), task_result: None },
            };
            ok(&res)
        }
        "SandboxWait" => {
            let r: proto::SandboxWaitRequest = sent(req);
            let Some(s) = st.sandboxes.get(&r.sandbox_id) else { return not_found() };
            ok(&proto::SandboxWaitResponse { result: s.ended.then(|| proto::GenericResult { status: 3, ..Default::default() }) })
        }
        "SandboxTerminate" if st.terminate_refused => Reply::error(403, "e", "not now"),
        "SandboxTerminate" => {
            let r: proto::SandboxTerminateRequest = sent(req);
            let Some(s) = st.sandboxes.get_mut(&r.sandbox_id) else { return not_found() };
            s.ended = true;
            ok(&proto::SandboxTerminateResponse::default())
        }
        "SandboxList" => {
            let r: proto::SandboxListRequest = sent(req);
            let want: Vec<(String, String)> = r.tags.iter().map(|t| (t.tag_name.clone(), t.tag_value.clone())).collect();
            let ignores = st.list_ignores_tags;
            let mut live: Vec<(&String, &Sbx)> = st.sandboxes.iter().filter(|(_, s)| !s.ended && (ignores || want.iter().all(|w| s.tags.contains(w)))).filter(|(_, s)| r.before_timestamp == 0.0 || s.created_at < r.before_timestamp).collect();
            // Newest first, two to a page.
            live.sort_by(|a, b| b.1.created_at.total_cmp(&a.1.created_at));
            let sandboxes = live
                .iter()
                .take(2)
                .map(|(id, s)| proto::SandboxInfo {
                    id: (*id).clone(),
                    created_at: s.created_at,
                    tags: sandbox_tags(s),
                    resource_info: Some(proto::ResourceInfo { memory_mb: Some(proto::ResourceValue { value: 8192 }), milli_cpu: Some(proto::ResourceValue { value: 2000 }), gpu_type: String::new() }),
                    ..Default::default()
                })
                .collect();
            ok(&proto::SandboxListResponse { sandboxes })
        }
        "TaskGetCommandRouterAccess" if st.router_stalls => Reply::fault(Fault::Stall(std::time::Duration::from_secs(30))),
        "TaskGetCommandRouterAccess" => ok(&proto::TaskGetCommandRouterAccessResponse { jwt: JWT.into(), url: st.router.clone() }),
        "SandboxCreateConnectToken" => {
            let r: proto::SandboxCreateConnectTokenRequest = sent(req);
            if !st.sandboxes.contains_key(&r.sandbox_id) {
                return not_found();
            }
            let url = if st.plain_url { "http://sb.modal.test".to_owned() } else { format!("https://{}-{}.modal.test", r.sandbox_id, r.port.unwrap_or(8080)) };
            ok(&proto::SandboxCreateConnectTokenResponse { url, token: CONNECT.into() })
        }
        // The command router.
        "TaskExecStart" => {
            if st.router_leaks {
                let said = format!("bad key {}", req.header("authorization").unwrap_or(""));
                return Reply::error(500, "e", &said);
            }
            let r: proto::TaskExecStartRequest = sent(req);
            assert_eq!(req.header("authorization"), Some(format!("Bearer {JWT}").as_str()), "the router is asked with its key");
            assert!(req.header("x-modal-token-secret").is_none(), "the router never gets the token");
            assert_eq!((r.stdout_config, r.stderr_config, r.timeout_secs.is_some()), (1, 1, true));
            st.commands.push(r.command_args);
            st.stdin.clear();
            st.stdin_offsets.clear();
            st.stdin_eof = false;
            ok(&proto::TaskExecStartResponse {})
        }
        "TaskExecStdinWrite" => {
            let r: proto::TaskExecStdinWriteRequest = sent(req);
            assert_eq!(r.offset as usize, st.stdin.len(), "each write follows the last");
            st.stdin_offsets.push(r.offset);
            st.stdin.extend_from_slice(&r.data);
            st.stdin_eof |= r.eof;
            ok(&proto::TaskExecStdinWriteResponse {})
        }
        "TaskExecStdioRead" => {
            let r: proto::TaskExecStdioReadRequest = sent(req);
            let data = if r.file_descriptor == proto::FD_STDOUT { st.stdout.clone() } else { st.stderr.clone() };
            // Two chunks, as a stream.
            let half = data.len() / 2;
            stream(&[proto::TaskExecStdioReadResponse { data: data[..half].to_vec() }, proto::TaskExecStdioReadResponse { data: data[half..].to_vec() }])
        }
        "TaskExecWait" => ok(&proto::TaskExecWaitResponse { exit_status: st.exit.or(Some(proto::ExitStatus::Code(0))), stop_reason: 0 }),
        other => Reply::error(404, "unimplemented", &format!("no method {other}")),
    }
}

impl Modal {
    fn start() -> Modal {
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        let mock = MockApi::start(move |req| answer(&shared, req));
        let bridge = Bridge::start(&mock);
        state.lock().unwrap().router = bridge.url.clone();
        Modal { mock, bridge, state }
    }

    fn plugin(&self) -> Plugin {
        Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-modal"))
            .env("MODAL_SERVER_URL", &self.bridge.url)
            .env("PILL_SANDBOX_MODAL_POLL_MS", "10")
        .env("PILL_SANDBOX_MODAL_EXEC_WAIT_MS", "2000")
            .secret("MODAL_TOKEN_ID", TOKEN_ID)
            .secret("MODAL_TOKEN_SECRET", TOKEN_SECRET)
            .never_print(JWT)
            .never_print_on_failure(CONNECT)
    }

    fn calls(&self, name: &str) -> Vec<Seen> {
        self.mock.seen().into_iter().filter(|s| method(s) == name).collect()
    }

    fn add(&self, id: &str, thread: &str) {
        let tags = vec![("pill".into(), "1".into()), ("pill_thread".into(), thread.into())];
        let mut st = self.state.lock().unwrap();
        let at = 2_000.0 + st.sandboxes.len() as f64;
        st.sandboxes.insert(id.into(), Sbx { tags, created_at: at, ..Default::default() });
    }
}

#[test]
fn create_builds_sizes_tags_and_waits_until_it_runs() {
    let m = Modal::start();
    m.state.lock().unwrap().building = true;
    let plugin = m.plugin();
    let out = plugin.run(&["create", "--image", "pill-rust", "--thread", "thr_1", "--project", "web", "--ttl", "7200", "--size", "large", "--gpu", "T4"]);
    assert_eq!((out.code, &out.json), (0, &json!({ "id": "sb-1", "state": "running", "image": "ubuntu:24.04" })), "{}", out.stdout);
    // Every control call carries the token, as Modal's metadata.
    for call in m.mock.seen().iter().filter(|s| s.path().starts_with("/modal.client.")) {
        assert_eq!((call.header("x-modal-token-id"), call.header("x-modal-token-secret")), (Some(TOKEN_ID), Some(TOKEN_SECRET)), "{}", call.path());
        assert_eq!((call.header("content-type"), call.header("x-modal-client-type")), (Some("application/grpc"), Some("9")));
        assert_eq!(call.header("x-modal-host"), Some("127.0.0.1"), "the host called, as Modal's clients say it");
        // A Go SDK version Modal can read, or it makes no apps (FAILED_PRECONDITION).
        assert_eq!(call.header("x-modal-libmodal-version"), Some("modal-go/0.12.0"), "{}", call.path());
    }
    let app: proto::AppGetOrCreateRequest = sent(&m.calls("AppGetOrCreate")[0]);
    assert_eq!((app.app_name.as_str(), app.object_creation_type), ("pill-sandboxes", 1));
    let image: proto::ImageGetOrCreateRequest = sent(&m.calls("ImageGetOrCreate")[0]);
    // A builder version Modal's current clients use: 2024.10 is refused (FAILED_PRECONDITION).
    assert_eq!(image.builder_version, "2025.06");
    assert_eq!(image.image.unwrap().dockerfile_commands, ["FROM ubuntu:24.04"]);
    assert_eq!(m.calls("ImageJoinStreaming").len(), 1, "a build in progress is waited for");
    let made: proto::SandboxCreateRequest = sent(&m.calls("SandboxCreate")[0]);
    let def = made.definition.unwrap();
    let r = def.resources.unwrap();
    assert_eq!((def.image_id.as_str(), def.timeout_secs, r.milli_cpu, r.memory_mb), ("im-1", 7200, 2000, 8192));
    assert_eq!(r.gpu_config, Some(proto::GpuConfig { count: 1, gpu_type: "T4".into() }));
    // No port open to the Internet: a connect token needs none.
    assert!(def.open_ports.is_none());
    let tags: Vec<(String, String)> = made.tags.iter().map(|t| (t.tag_name.clone(), t.tag_value.clone())).collect();
    assert_eq!(tags, [("pill".to_owned(), "1".to_owned()), ("pill_thread".into(), "thr_1".into()), ("pill_project".into(), "web".into())]);
    // The work folder is made in it before it is called running.
    assert_eq!(m.state.lock().unwrap().commands, [vec!["mkdir".to_owned(), "-p".into(), "/root/work".into()]]);
}

#[test]
fn a_thread_s_sandbox_lives_24_hours_and_a_job_s_its_ttl() {
    let m = Modal::start();
    let plugin = m.plugin();
    // A thread's create passes no `--ttl`: it cannot be resumed once it
    // ends, so it lives the most Modal allows; the hub reaps it when idle.
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "thr_t"]).code, 0);
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "job", "--ttl", "1800"]).code, 0);
    assert_eq!(plugin.run(&["create", "--image", "default", "--thread", "job", "--ttl", "999999"]).code, 0);
    let lives: Vec<u32> = m.calls("SandboxCreate").iter().map(|c| sent::<proto::SandboxCreateRequest>(c).definition.unwrap().timeout_secs).collect();
    assert_eq!(lives, [86_400, 1800, 86_400]);
}

#[test]
fn create_never_outlives_its_call_and_never_orphans_a_running_sandbox() {
    let m = Modal::start();
    m.state.lock().unwrap().router_stalls = true;
    let plugin = m.plugin();
    // pill gives the call 8 s: the router never answering, the work folder is
    // given up in time and the sandbox (running) handed on, never killed.
    let out = plugin.run_with(&["create", "--image", "default", "--thread", "t"], None, &[("PILL_SANDBOX_TIMEOUT_S", "8")]);
    assert_eq!((out.code, &out.json["state"], &out.json["id"]), (0, &json!("running"), &json!("sb-1")), "{}", out.stdout);
    assert!(out.took <= conformance::answer_budget(8), "took {:?}", out.took);
    assert!(m.calls("SandboxTerminate").is_empty());
    // Too little time left to try: answered at once, running.
    let quick = plugin.run_with(&["create", "--image", "default", "--thread", "t"], None, &[("PILL_SANDBOX_MODAL_CREATE_WAIT_MS", "1500")]);
    assert_eq!((quick.code, &quick.json["state"]), (0, &json!("running")), "{}", quick.stdout);
}

#[test]
fn a_failed_build_is_create_failed_and_a_gpu_modal_has_not_is_refused_first() {
    let m = Modal::start();
    {
        let mut st = m.state.lock().unwrap();
        st.building = true;
        st.build_fails = true;
    }
    let plugin = m.plugin();
    let out = plugin.run(&["create", "--image", "default", "--thread", "t"]);
    assert_eq!((out.code, out.error_code()), (1, Some("create_failed")), "{}", out.stdout);
    assert!(out.json["error"]["message"].as_str().unwrap().contains("apt failed"));
    assert!(m.calls("SandboxCreate").is_empty());
    m.mock.forget();
    for bad in ["A10G", "a100", "H100x8"] {
        let out = plugin.run(&["create", "--image", "default", "--thread", "t", "--gpu", bad]);
        assert_eq!((out.code, out.error_code()), (2, Some("invalid_input")), "{bad}: {}", out.stdout);
    }
    let out = plugin.run(&["create", "--image", "default", "--thread", "t", "--vcpu", "64"]);
    assert_eq!(out.error_code(), Some("invalid_input"));
    assert!(m.mock.seen().is_empty(), "{:?}", m.mock.seen());
}

#[test]
fn exec_passes_stdin_stdout_stderr_and_the_exit_through() {
    let m = Modal::start();
    m.add("sb-x", "thr_1");
    {
        let mut st = m.state.lock().unwrap();
        st.stdout = b"hello out\n".to_vec();
        st.stderr = b"oops\n".to_vec();
        st.exit = Some(proto::ExitStatus::Code(7));
    }
    let plugin = m.plugin();
    // 2.5 MiB of stdin: three writes, the last closing it.
    let input: Vec<u8> = (0..(2 * 1024 * 1024 + 512 * 1024)).map(|i| (i % 251) as u8).collect();
    let out = plugin.run_with(&["exec", "--", "sb-x", "sh", "-c", "cat > f; exit 7"], Some(&input), &[]);
    assert_eq!((out.code, out.stdout.as_str(), out.stderr.as_str()), (7, "hello out\n", "oops\n"));
    let st = m.state.lock().unwrap();
    assert_eq!(st.commands.last().unwrap(), &["sh".to_owned(), "-c".into(), "mkdir -p /root/work && cd /root/work && sh -c 'cat > f; exit 7'".into()]);
    assert_eq!((st.stdin == input, st.stdin_eof, st.stdin_offsets.clone()), (true, true, vec![0, 1024 * 1024, 2 * 1024 * 1024]));
    drop(st);
    // No stdin: closed at once, so a command reading it never waits.
    m.state.lock().unwrap().exit = Some(proto::ExitStatus::Signal(9));
    let out = plugin.run(&["exec", "--", "sb-x", "true"]);
    assert_eq!(out.code, 137);
    let st = m.state.lock().unwrap();
    assert_eq!((st.stdin.len(), st.stdin_eof), (0, true));
}

#[test]
fn exec_on_an_ended_sandbox_is_not_found_and_the_router_key_is_never_shown() {
    let m = Modal::start();
    m.add("sb-x", "t");
    m.state.lock().unwrap().sandboxes.get_mut("sb-x").unwrap().ended = true;
    let plugin = m.plugin();
    let out = plugin.run(&["exec", "--", "sb-x", "true"]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_found")), "{}", out.stdout);
    m.state.lock().unwrap().sandboxes.get_mut("sb-x").unwrap().ended = false;
    m.state.lock().unwrap().router_leaks = true;
    // The runner fails the test if the JWT the router echoes is printed.
    let out = plugin.run(&["exec", "--", "sb-x", "true"]);
    assert_eq!((out.code, out.error_code()), (1, Some("provider_internal")), "{}", out.stdout);
    assert!(out.stdout.contains("[redacted]"), "{}", out.stdout);
}

#[test]
fn status_stop_kill_and_destroy() {
    let m = Modal::start();
    m.add("sb-a", "t");
    m.add("sb-s", "t");
    m.state.lock().unwrap().sandboxes.get_mut("sb-s").unwrap().starting = true;
    let plugin = m.plugin();
    assert_eq!(plugin.run(&["status", "--", "sb-a"]).json, json!({ "id": "sb-a", "state": "running" }));
    assert_eq!(plugin.run(&["status", "--", "sb-s"]).json, json!({ "id": "sb-s", "state": "starting" }));
    assert_eq!(plugin.run(&["status", "--", "sb-none"]).error_code(), Some("not_found"));
    assert_eq!(plugin.run(&["stop", "--", "sb-a"]).json, json!({ "id": "sb-a", "state": "stopped" }));
    // Ended (terminated) never runs again: gone, never `stopped`.
    let out = plugin.run(&["status", "--", "sb-a"]);
    assert_eq!((out.code, out.error_code()), (1, Some("not_found")), "{}", out.stdout);
    // Gone: `kill` and `destroy` are done all the same, `stop` says so.
    assert_eq!(plugin.run(&["kill", "--", "sb-none"]).json, json!({ "id": "sb-none", "state": "stopped" }));
    assert_eq!(plugin.run(&["stop", "--", "sb-none"]).error_code(), Some("not_found"));
    for _ in 0..2 {
        let out = plugin.run(&["destroy", "--", "sb-s"]);
        assert_eq!((out.code, &out.json), (0, &json!({ "id": "sb-s", "state": "destroyed" })));
    }
    assert_eq!(plugin.run(&["destroy", "--", "sb-never"]).json["state"], "destroyed");
}

#[test]
fn list_and_count_page_by_time_and_show_pill_s_sandboxes_alone() {
    let m = Modal::start();
    for (i, thread) in ["t1", "t2", "t3"].iter().enumerate() {
        m.add(&format!("sb-{i}"), thread);
    }
    m.state.lock().unwrap().sandboxes.insert("sb-other".into(), Sbx { tags: vec![("team".into(), "x".into())], created_at: 9_999.0, ..Default::default() });
    let plugin = m.plugin();
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 3 }));
    let first = plugin.run(&["list"]);
    let ids: Vec<&str> = first.json["sandboxes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["sb-2", "sb-1"]);
    assert_eq!(first.json["sandboxes"][0]["thread"], "t3");
    assert_eq!((first.json["sandboxes"][0]["vcpu"].as_u64(), first.json["sandboxes"][0]["mem_gb"].as_u64()), (Some(4), Some(8)));
    let next = first.json["next"].as_str().unwrap().to_owned();
    let second = plugin.run(&["list", "--cursor", &next]);
    assert_eq!(second.json["sandboxes"].as_array().unwrap().len(), 1);
    let last = plugin.run(&["list", "--cursor", second.json["next"].as_str().unwrap()]);
    assert_eq!(last.json, json!({ "sandboxes": [], "next": null }));
    // A list that ignores the tag filter: pill's own alone all the same.
    m.state.lock().unwrap().list_ignores_tags = true;
    let all = plugin.run(&["list"]);
    let ids: Vec<&str> = all.json["sandboxes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert!(!ids.contains(&"sb-other") && ids.contains(&"sb-2"), "{ids:?}");
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 3 }));
    m.state.lock().unwrap().list_ignores_tags = false;
    // Every list asks for pill's tag.
    let asked: proto::SandboxListRequest = sent(&m.calls("SandboxList")[0]);
    assert_eq!((asked.tags[0].tag_name.as_str(), asked.include_finished), ("pill", false));
    // No app yet: nothing, and nothing made by a look.
    m.state.lock().unwrap().no_app = true;
    assert_eq!(plugin.run(&["count"]).json, json!({ "active": 0 }));
    assert_eq!(plugin.run(&["list"]).json, json!({ "sandboxes": [], "next": null }));
}

#[test]
fn endpoint_is_a_connect_token_in_a_header_and_never_public() {
    let m = Modal::start();
    m.add("sb-e", "t");
    let plugin = m.plugin();
    let out = plugin.run(&["endpoint", "--port", "41932", "--", "sb-e"]);
    assert_eq!(
        (out.code, &out.json),
        (0, &json!({ "url": "https://sb-e-41932.modal.test", "port": 41932, "public": false, "headers": { "Authorization": format!("Bearer {CONNECT}") } })),
        "{}",
        out.stdout
    );
    assert!(!out.stderr.contains(CONNECT));
    let asked: proto::SandboxCreateConnectTokenRequest = sent(&m.calls("SandboxCreateConnectToken")[0]);
    assert_eq!(asked.port, Some(41932));
    // `--public`, options after the id too: refused, nothing asked, as no
    // sandbox has a port open to the Internet.
    m.mock.forget();
    for port in ["41932", "8080"] {
        let public = plugin.run(&["endpoint", "--", "sb-e", "--port", port, "--public"]);
        assert_eq!((public.code, public.error_code()), (3, Some("unsupported")), "{}", public.stdout);
    }
    assert!(m.mock.seen().is_empty(), "{:?}", m.mock.seen());
    assert_eq!(plugin.run(&["endpoint", "--port", "80", "--", "sb-gone"]).error_code(), Some("not_found"));
    // A URL a key may not be sent to: refused, the token never shown.
    m.state.lock().unwrap().plain_url = true;
    let plain = plugin.run(&["endpoint", "--port", "41932", "--", "sb-e"]);
    assert_eq!((plain.code, plain.error_code()), (1, Some("bad_answer")), "{}", plain.stdout);
}

/// A ustar file entry.
fn entry(out: &mut Vec<u8>, name: &str, data: &[u8]) {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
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
    out.extend_from_slice(&h);
    out.extend_from_slice(data);
    out.resize(out.len() + (512 - data.len() % 512) % 512, 0);
}

#[test]
fn sync_unpacks_the_work_folder() {
    let m = Modal::start();
    m.add("sb-w", "t");
    let mut tar = Vec::new();
    entry(&mut tar, "a.txt", b"hello");
    tar.resize(tar.len() + 1024, 0);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    let packed = base64::engine::general_purpose::STANDARD.encode(gz.finish().unwrap());
    m.state.lock().unwrap().stdout = format!("{packed}\n").into_bytes();
    let dir = std::env::temp_dir().join(format!("pill-modal-sync-{}", std::process::id()));
    let out = m.plugin().run(&["sync", "--to", dir.to_str().unwrap(), "--", "sb-w"]);
    assert_eq!((out.code, out.json["files"].as_u64()), (0, Some(1)), "{}", out.stdout);
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "hello");
    let _ = std::fs::remove_dir_all(&dir);
    m.state.lock().unwrap().exit = Some(proto::ExitStatus::Code(2));
    assert_eq!(m.plugin().run(&["sync", "--to", "/tmp/x", "--", "sb-w"]).error_code(), Some("sync_failed"));
}

#[test]
fn the_token_may_come_packed_in_pill_s_credential() {
    let m = Modal::start();
    m.add("sb-c", "t");
    let packed = json!({ "token_id": TOKEN_ID, "token_secret": TOKEN_SECRET }).to_string();
    let plugin = Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-modal")).env("MODAL_SERVER_URL", &m.bridge.url).secret("PILL_SANDBOX_CREDENTIAL", &packed).never_print(TOKEN_ID).never_print(TOKEN_SECRET);
    assert_eq!(plugin.run(&["status", "--", "sb-c"]).json["state"], "running");
    let seen = m.mock.seen().pop().unwrap();
    assert_eq!((seen.header("x-modal-token-id"), seen.header("x-modal-token-secret")), (Some(TOKEN_ID), Some(TOKEN_SECRET)));
    // No token at all: `no_credential`, and nothing asked.
    m.mock.forget();
    let bare = Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-modal")).env("MODAL_SERVER_URL", &m.bridge.url);
    assert_eq!(bare.run(&["status", "--", "sb-c"]).error_code(), Some("no_credential"));
    assert!(m.mock.seen().is_empty());
    // Plain http:// to a host: refused before the token is sent.
    let clear = Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-modal")).env("MODAL_SERVER_URL", "http://api.modal.example").secret("MODAL_TOKEN_ID", TOKEN_ID).secret("MODAL_TOKEN_SECRET", TOKEN_SECRET);
    let out = clear.run(&["status", "--", "sb-c"]);
    assert!(out.code != 0 && out.json["error"]["message"].as_str().unwrap().contains("https://"), "{}", out.stdout);
}

#[test]
fn describe_needs_no_key_and_no_network() {
    let out = Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-modal")).run(&["describe"]);
    assert_eq!((out.code, out.json["name"].as_str()), (0, Some("Modal")));
    assert_eq!(out.json["resources"]["gpus"].as_array().map(Vec::len), Some(10));
    assert!(out.took < std::time::Duration::from_secs(2));
}

#[test]
fn a_failed_sandbox_that_cannot_be_terminated_is_starting() {
    let m = Modal::start();
    let plugin = m.plugin();
    let create = ["create", "--image", "default", "--thread", "t"];
    // It did not start, or could not make its work folder.
    for (n, ended) in [(1, true), (3, false)] {
        {
            let mut st = m.state.lock().unwrap();
            (st.made_ended, st.terminate_refused) = (ended, true);
            st.exit = Some(proto::ExitStatus::Code(1));
        }
        let out = plugin.run(&create);
        assert_eq!((out.code, &out.json), (0, &json!({ "id": format!("sb-{n}"), "state": "starting", "image": "ubuntu:24.04" })), "{}", out.stdout);
        assert!(out.stderr.contains("could not be deleted, and is said to be starting"), "{}", out.stderr);
        m.state.lock().unwrap().terminate_refused = false;
        let out = plugin.run(&create);
        assert_eq!((out.code, out.error_code()), (1, Some("create_failed")), "{}", out.stdout);
    }
}
