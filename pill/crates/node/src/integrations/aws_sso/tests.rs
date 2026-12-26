//! The node's own IAM Identity Center sign-in against a mock of AWS's OIDC
//! service and access portal on loopback: the device flow, minting before a
//! run, refresh, the session's end, sign-out, and scrubbing.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};

use pill_proto::integrations_exec::{AwsSsoRun, IntegrationOp, IntegrationResult, IntegrationRunSpec, OwnerStep, OwnerStepSessionState, AWS_SSO_CREDENTIAL_ENVS};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::{in_line, owner_step, read_secrets, Clipboard, Runner};
use super::{error_code, fingerprint, mint_headroom, secret_parts, Session, EXPIRED, PROFILE_REMOVED, SESSION_KEY, TEST_ENDPOINTS};

const ACCESS: &str = "mock-access-token-0001";
const REFRESH: &str = "mock-refresh-token-0001";
const CLIENT_SECRET: &str = "mock-client-secret-0001";
const ROLE_SECRET: &str = "mock-role-secret-0001";
const ROLE_SESSION: &str = "mock-role-session-token-0001";
const ROTATED: &str = "mock-refresh-token-0002";

/// What the mock answers and what it was asked.
#[derive(Default)]
struct Mock {
    /// Polls answered `authorization_pending` before the token.
    pending: usize,
    /// The device grant's answer once pending is spent: an error code, or
    /// the token.
    device_error: Option<&'static str>,
    /// The refresh grant's answer: an error code, or a new token.
    refresh_error: Option<&'static str>,
    /// Role calls answered 401 first.
    role_unauthorized: usize,
    /// Role calls answered 500 first.
    role_broken: usize,
    /// How long each role call is held before it is answered.
    role_delay_ms: u64,
    /// Role calls are held until this is notified.
    hold_role: Option<Arc<tokio::sync::Notify>>,
    /// Calls to this path (`/client/register` and the like), each counted
    /// as it comes, are held until the other is notified.
    hold: Option<(&'static str, Arc<tokio::sync::Notify>)>,
    /// The refresh grant turns the refresh token over ([`ROTATED`]).
    rotate: bool,
    /// Device-grant polls answered `slow_down` first.
    slow_down: usize,
    /// Device-grant polls answered 503 first.
    token_busy: usize,
    /// How long each device-grant poll is held before it is answered.
    token_delay_ms: u64,
    /// `StartDeviceAuthorization` answered `invalid_client` first.
    device_invalid_client: usize,
    /// `RegisterClient` says no `clientSecretExpiresAt`.
    register_no_expiry: bool,
    /// What `StartDeviceAuthorization` says of `expiresIn`; none: 600.
    device_expires_in: Option<i64>,
    registers: usize,
    devices: usize,
    polls: usize,
    /// When each device-grant poll came.
    poll_times: Vec<tokio::time::Instant>,
    refreshes: usize,
    roles: usize,
    logouts: usize,
    /// The bearer each role call carried.
    bearers: Vec<String>,
    /// The query each role call carried.
    queries: Vec<String>,
}

/// A mock of AWS's two services on loopback, for `region` alone.
async fn serve(region: &str, mock: Mock) -> Arc<Mutex<Mock>> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    TEST_ENDPOINTS.lock().unwrap().insert(region.to_owned(), (base.clone(), base));
    let state = Arc::new(Mutex::new(mock));
    let shared = state.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let state = shared.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let head_end = loop {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
                let length = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                while raw.len() < head_end + length {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
                let body: Value = serde_json::from_slice(&raw[head_end..]).unwrap_or(Value::Null);
                let line = head.lines().next().unwrap_or_default().to_owned();
                let bearer = head.lines().find_map(|line| line.to_ascii_lowercase().starts_with("x-amz-sso_bearer_token:").then(|| line.split_once(':').unwrap().1.trim().to_owned()));
                let (status, answer, delay_ms) = answer(&state, &line, &body, bearer);
                let hold = if line.contains("/federation/credentials") { state.lock().unwrap().hold_role.clone() } else { None };
                let hold = hold.or_else(|| state.lock().unwrap().hold.clone().filter(|(path, _)| line.split_whitespace().nth(1) == Some(*path)).map(|(_, hold)| hold));
                if let Some(hold) = hold {
                    hold.notified().await;
                }
                if delay_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                }
                let text = answer.to_string();
                let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    state
}

fn answer(state: &Mutex<Mock>, line: &str, body: &Value, bearer: Option<String>) -> (u16, Value, u64) {
    let (status, value) = respond(state, line, body, bearer);
    let mock = state.lock().unwrap();
    let path = line.split_whitespace().nth(1).unwrap_or_default();
    let delay = if path.starts_with("/federation/credentials") {
        mock.role_delay_ms
    } else if path == "/token" && body["grantType"] != "refresh_token" {
        mock.token_delay_ms
    } else {
        0
    };
    (status, value, delay)
}

fn respond(state: &Mutex<Mock>, line: &str, body: &Value, bearer: Option<String>) -> (u16, Value) {
    let mut mock = state.lock().unwrap();
    let path = line.split_whitespace().nth(1).unwrap_or_default().to_owned();
    let error = |code: &str| (400, json!({ "error": code, "error_description": "mock" }));
    if path == "/client/register" {
        mock.registers += 1;
        assert_eq!(body["clientType"], "public");
        assert_eq!(body["clientName"], "pill", "Pill's own name, nothing of the person's");
        if mock.register_no_expiry {
            return (200, json!({ "clientId": "mock-client-id", "clientSecret": CLIENT_SECRET }));
        }
        return (200, json!({ "clientId": "mock-client-id", "clientSecret": CLIENT_SECRET, "clientSecretExpiresAt": 4_000_000_000_i64 }));
    }
    if path == "/device_authorization" {
        mock.devices += 1;
        assert_eq!(body["startUrl"], "https://d-1234567890.awsapps.com/start");
        if mock.device_invalid_client > 0 {
            mock.device_invalid_client -= 1;
            return (400, json!({ "error": "invalid_client" }));
        }
        assert_eq!(body["clientSecret"], CLIENT_SECRET);
        let expires_in = mock.device_expires_in.unwrap_or(600);
        return (200, json!({ "deviceCode": "mock-device-code-0001", "userCode": "ABCD-EFGH", "verificationUri": "https://device.sso.example.com/", "verificationUriComplete": "https://device.sso.example.com/?user_code=ABCD-EFGH", "expiresIn": expires_in, "interval": 1 }));
    }
    if path == "/token" {
        if body["grantType"] == "refresh_token" {
            mock.refreshes += 1;
            assert!(body["refreshToken"] == REFRESH || body["refreshToken"] == ROTATED, "{body}");
            if let Some(code) = mock.refresh_error {
                return error(code);
            }
            let refresh = if mock.rotate { ROTATED } else { REFRESH };
            return (200, json!({ "accessToken": "mock-access-token-0002", "expiresIn": 3600, "refreshToken": refresh, "tokenType": "Bearer" }));
        }
        mock.polls += 1;
        mock.poll_times.push(tokio::time::Instant::now());
        assert_eq!(body["deviceCode"], "mock-device-code-0001");
        if mock.slow_down > 0 {
            mock.slow_down -= 1;
            return error("slow_down");
        }
        if mock.token_busy > 0 {
            mock.token_busy -= 1;
            return (503, json!({ "__type": "InternalServerException" }));
        }
        if mock.pending > 0 {
            mock.pending -= 1;
            // AWS also says the code in its header and as a type.
            return (400, json!({ "__type": "com.amazonaws.ssooidc#AuthorizationPendingException" }));
        }
        if let Some(code) = mock.device_error {
            return error(code);
        }
        return (200, json!({ "accessToken": ACCESS, "expiresIn": 3600, "refreshToken": REFRESH, "tokenType": "Bearer" }));
    }
    if path.starts_with("/federation/credentials") {
        mock.roles += 1;
        mock.bearers.push(bearer.unwrap_or_default());
        mock.queries.push(path.split_once('?').map(|(_, q)| q.to_owned()).unwrap_or_default());
        if mock.role_unauthorized > 0 {
            mock.role_unauthorized -= 1;
            return (401, json!({ "message": "Session token not found or invalid" }));
        }
        if mock.role_broken > 0 {
            mock.role_broken -= 1;
            return (500, json!({ "message": "mock" }));
        }
        let expires = (super::now() + 3600) * 1000;
        return (200, json!({ "roleCredentials": { "accessKeyId": format!("ASIAMOCK{:04}", mock.roles), "secretAccessKey": ROLE_SECRET, "sessionToken": ROLE_SESSION, "expiration": expires } }));
    }
    if path == "/logout" {
        mock.logouts += 1;
        return (200, json!({}));
    }
    (404, json!({}))
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-awssso-{name}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

/// A runner whose `aws` prints what it was given.
fn runner(dir: &std::path::Path) -> Runner {
    let runner = Runner { data: dir.join("data"), path: std::ffi::OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
    std::fs::create_dir_all(runner.bin()).unwrap();
    let file = runner.bin().join("aws");
    crate::test_files::write_executable(&file, format!("#!/bin/sh\necho \"key=$AWS_ACCESS_KEY_ID secret=$AWS_SECRET_ACCESS_KEY token=$AWS_SESSION_TOKEN region=$AWS_REGION\"\necho \"leaked={ACCESS} {REFRESH} {CLIENT_SECRET}\"\necho \"args=$*\"\n"));
    runner
}

fn sso(region: &str) -> AwsSsoRun {
    AwsSsoRun { start_url: "https://d-1234567890.awsapps.com/start".into(), sso_region: region.into(), account_id: "123456789012".into(), role_name: "ReadOnly+Ops".into(), registration_scopes: vec!["sso:account:access".into()] }
}

fn spec(region: &str) -> IntegrationRunSpec {
    IntegrationRunSpec {
        integration_id: "aws".into(),
        profile: "work".into(),
        program: "aws".into(),
        argv: vec!["sts".into(), "get-caller-identity".into()],
        secret_envs: AWS_SSO_CREDENTIAL_ENVS.iter().map(|var| (*var).to_owned()).collect(),
        profile_env: [("AWS_REGION".to_owned(), "eu-west-1".to_owned())].into(),
        aws_sso: Some(sso(region)),
        ..IntegrationRunSpec::default()
    }
}

/// A signed-in session, its access token lasting `access_for` seconds
/// more, with no credentials minted yet.
fn keep_session(runner: &Runner, region: &str, access_for: i64, extra: &[(&str, &str)]) {
    let session = Session {
        fingerprint: fingerprint(&sso(region)),
        client_id: "mock-client-id".into(),
        client_secret: CLIENT_SECRET.into(),
        client_expires_at: 4_000_000_000,
        access_token: ACCESS.into(),
        access_expires_at: super::now() + access_for,
        refresh_token: Some(REFRESH.into()),
        role: None,
        role_expires_at: 0,
    };
    let mut kept: BTreeMap<String, String> = extra.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    kept.insert(SESSION_KEY.into(), serde_json::to_string(&session).unwrap());
    runner.write_secrets(&runner.secrets_file("aws", "work").unwrap(), &kept).unwrap();
}

/// A signed-in session with the role's credentials minted, lasting
/// `role_for` seconds more.
fn keep_minted(runner: &Runner, region: &str, role_for: i64) {
    keep_session(runner, region, 3600, &[("AWS_ACCESS_KEY_ID", "ASIAKEPT0000"), ("AWS_SECRET_ACCESS_KEY", "kept-role-secret"), ("AWS_SESSION_TOKEN", "kept-role-session")]);
    let file = runner.secrets_file("aws", "work").unwrap();
    let mut kept = read_secrets(&file).unwrap();
    let mut session: Session = serde_json::from_str(&kept[SESSION_KEY]).unwrap();
    session.role = Some("123456789012/ReadOnly+Ops".into());
    session.role_expires_at = super::now() + role_for;
    kept.insert(SESSION_KEY.into(), serde_json::to_string(&session).unwrap());
    runner.write_secrets(&file, &kept).unwrap();
}

/// A live sign-in for the owner, started and followed to its end: how it
/// ended, why, and the code it showed.
async fn sign_in(runner: &Runner, region: &str) -> (OwnerStepSessionState, Option<String>, Option<String>) {
    let id = start(runner, region).await;
    follow(&id, region).await
}

/// A live sign-in started: its session's id.
async fn start(runner: &Runner, region: &str) -> String {
    let id = format!("awssso_{}", uuid::Uuid::new_v4().simple());
    match runner.answer(IntegrationOp::OwnerStepStart { session_id: id.clone(), run: spec(region), step: OwnerStep::Login, timeout_ms: 60_000, stdin_pipe: false }).await {
        IntegrationResult::OwnerStepStarted { .. } => id,
        other => panic!("{other:?}"),
    }
}

/// One started, followed to its end.
async fn follow(id: &str, region: &str) -> (OwnerStepSessionState, Option<String>, Option<String>) {
    let mut seq = 0;
    let mut code = None;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        assert!(tokio::time::Instant::now() < deadline, "the sign-in never ended in {region}");
        match owner_step::poll(id, seq, 2_000).await {
            IntegrationResult::OwnerStepEvents { state, seq: now, parsed, error, .. } => {
                seq = now;
                code = code.or(parsed.device_code);
                if state.is_terminal() {
                    return (state, error, code);
                }
            }
            other => panic!("{other:?}"),
        }
    }
}

fn kept(runner: &Runner) -> BTreeMap<String, String> {
    read_secrets(&runner.secrets_file("aws", "work").unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_sign_in_shows_its_code_then_keeps_the_session_and_the_roles_credentials() {
    let dir = scratch("signin");
    let runner = runner(&dir);
    let mock = serve("zz-signin-1", Mock { pending: 1, ..Mock::default() }).await;
    let id = format!("awssso_{}", uuid::Uuid::new_v4().simple());
    let mut run = spec("zz-signin-1");
    run.argv = vec!["sso".into(), "login".into()];
    match runner.answer(IntegrationOp::OwnerStepStart { session_id: id.clone(), run, step: OwnerStep::Login, timeout_ms: 60_000, stdin_pipe: false }).await {
        IntegrationResult::OwnerStepStarted { session_id } => assert_eq!(session_id, id),
        other => panic!("{other:?}"),
    }
    let mut seq = 0;
    let mut code = None;
    let mut page = None;
    let mut said = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    let state = loop {
        assert!(tokio::time::Instant::now() < deadline, "the sign-in never ended");
        match owner_step::poll(&id, seq, 2_000).await {
            IntegrationResult::OwnerStepEvents { state, seq: now, chunks, parsed, error, .. } => {
                seq = now;
                said.extend(chunks.into_iter().map(|chunk| chunk.text));
                code = code.or(parsed.device_code);
                page = page.or(parsed.verification_uri);
                if state.is_terminal() {
                    assert_eq!(error, None);
                    break state;
                }
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(state, OwnerStepSessionState::Done);
    assert_eq!(code.as_deref(), Some("ABCD-EFGH"));
    assert_eq!(page.as_deref(), Some("https://device.sso.example.com/?user_code=ABCD-EFGH"));
    assert!(said.contains("ABCD-EFGH") && !said.contains(CLIENT_SECRET) && !said.contains("mock-device-code"), "{said}");
    {
        let mock = mock.lock().unwrap();
        assert_eq!((mock.registers, mock.devices, mock.polls, mock.roles), (1, 1, 2, 1), "one pending poll, then the token, then one role call");
        assert_eq!(mock.bearers, vec![ACCESS.to_owned()]);
        assert!(mock.queries[0].contains("role_name=ReadOnly%2BOps") && mock.queries[0].contains("account_id=123456789012"), "{:?}", mock.queries);
    }
    let kept = kept(&runner);
    let session: Session = serde_json::from_str(&kept[SESSION_KEY]).unwrap();
    assert_eq!((session.access_token.as_str(), session.refresh_token.as_deref(), session.role.as_deref()), (ACCESS, Some(REFRESH), Some("123456789012/ReadOnly+Ops")));
    assert_eq!(kept["AWS_ACCESS_KEY_ID"], "ASIAMOCK0001");
    assert_eq!(kept["AWS_SECRET_ACCESS_KEY"], ROLE_SECRET);
    assert_eq!(kept["AWS_SESSION_TOKEN"], ROLE_SESSION);
    // Kept on this machine alone, private.
    let mode = std::fs::metadata(runner.secrets_file("aws", "work").unwrap()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(!dir.join("data").join("integrations").join("profiles").join("aws").join("work").join("home").join(".aws").exists(), "nothing in the profile's own ~/.aws");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_turned_down_or_run_out_says_so_and_keeps_nothing() {
    for (region, code, state) in [("zz-denied-1", "access_denied", OwnerStepSessionState::Failed), ("zz-runout-1", "expired_token", OwnerStepSessionState::Expired)] {
        let dir = scratch("denied");
        let runner = runner(&dir);
        let _mock = serve(region, Mock { device_error: Some(code), ..Mock::default() }).await;
        let id = format!("awssso_{}", uuid::Uuid::new_v4().simple());
        assert!(matches!(runner.answer(IntegrationOp::OwnerStepStart { session_id: id.clone(), run: spec(region), step: OwnerStep::Login, timeout_ms: 60_000, stdin_pipe: false }).await, IntegrationResult::OwnerStepStarted { .. }));
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
        let ended = loop {
            assert!(tokio::time::Instant::now() < deadline, "the sign-in never ended for {code}");
            match owner_step::poll(&id, 0, 2_000).await {
                IntegrationResult::OwnerStepEvents { state, error, .. } if state.is_terminal() => break (state, error),
                IntegrationResult::OwnerStepEvents { .. } => {}
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(ended.0, state, "{code}");
        if state == OwnerStepSessionState::Failed {
            assert!(ended.1.unwrap().contains("turned down"));
        }
        assert!(kept(&runner).is_empty(), "nothing kept for {code}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_gets_minted_credentials_in_its_environment_and_every_token_is_scrubbed() {
    let dir = scratch("exec");
    let runner = runner(&dir);
    let mock = serve("zz-exec-1", Mock::default()).await;
    keep_session(&runner, "zz-exec-1", 3600, &[]);
    let out = match runner.answer(IntegrationOp::Exec { run: spec("zz-exec-1"), timeout_ms: 10_000, max_output_bytes: 64 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
        IntegrationResult::Ran(out) => out,
        other => panic!("{other:?}"),
    };
    assert_eq!(out.exit_code, Some(0), "{out:?}");
    for secret in ["ASIAMOCK0001", ROLE_SECRET, ROLE_SESSION, ACCESS, REFRESH, CLIENT_SECRET] {
        assert!(!out.stdout.contains(secret), "{secret} came back: {}", out.stdout);
    }
    assert!(out.stdout.contains("key=[REDACTED] secret=[REDACTED] token=[REDACTED] region=eu-west-1"), "the credentials reached the program: {}", out.stdout);
    assert!(out.stdout.contains("leaked=[REDACTED] [REDACTED] [REDACTED]"), "{}", out.stdout);
    // A second run within the credentials' time mints nothing again.
    assert!(matches!(runner.answer(IntegrationOp::Exec { run: spec("zz-exec-1"), timeout_ms: 10_000, max_output_bytes: 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await, IntegrationResult::Ran(_)));
    assert_eq!(mock.lock().unwrap().roles, 1);
    assert_eq!(mock.lock().unwrap().refreshes, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_access_token_past_its_time_is_refreshed_before_minting() {
    let dir = scratch("refresh");
    let runner = runner(&dir);
    let mock = serve("zz-refresh-1", Mock::default()).await;
    keep_session(&runner, "zz-refresh-1", -10, &[]);
    runner.aws_sso_ready(&spec("zz-refresh-1"), 10_000).await.unwrap();
    let mock = mock.lock().unwrap();
    assert_eq!((mock.refreshes, mock.roles), (1, 1));
    assert_eq!(mock.bearers, vec!["mock-access-token-0002".to_owned()], "minted with the refreshed token");
    let session: Session = serde_json::from_str(&kept(&runner)[SESSION_KEY]).unwrap();
    assert_eq!(session.access_token, "mock-access-token-0002");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_the_portal_no_longer_takes_is_refreshed_once() {
    let dir = scratch("unauth");
    let runner = runner(&dir);
    let mock = serve("zz-unauth-1", Mock { role_unauthorized: 1, ..Mock::default() }).await;
    keep_session(&runner, "zz-unauth-1", 3600, &[]);
    runner.aws_sso_ready(&spec("zz-unauth-1"), 10_000).await.unwrap();
    let mock = mock.lock().unwrap();
    assert_eq!((mock.refreshes, mock.roles), (1, 2));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_that_has_ended_asks_to_sign_in_again_and_keeps_the_profile() {
    let dir = scratch("ended");
    let runner = runner(&dir);
    let mock = serve("zz-ended-1", Mock { refresh_error: Some("invalid_grant"), ..Mock::default() }).await;
    keep_session(&runner, "zz-ended-1", -10, &[]);
    let before = kept(&runner);
    // An agent's run is refused with the plain word.
    match runner.answer(IntegrationOp::Exec { run: spec("zz-ended-1"), timeout_ms: 10_000, max_output_bytes: 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
        IntegrationResult::Refused { reason } => assert_eq!(reason, EXPIRED),
        other => panic!("{other:?}"),
    }
    // The profile's check fails with it, so its screen offers a sign-in.
    match runner.answer(IntegrationOp::Probe { run: spec("zz-ended-1"), timeout_ms: 10_000, cleanup_args: Vec::new(), http: None, mcp: None, expect_json: BTreeMap::new() }).await {
        IntegrationResult::Probed { found: true, ok: false, reason } => assert_eq!(reason.as_deref(), Some(EXPIRED)),
        other => panic!("{other:?}"),
    }
    assert_eq!(kept(&runner), before, "nothing forgotten: a sign-in again picks it up");
    assert_eq!(mock.lock().unwrap().roles, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_session_or_one_for_another_portal_asks_to_sign_in_again() {
    let dir = scratch("none");
    let runner = runner(&dir);
    let _mock = serve("zz-none-1", Mock::default()).await;
    assert_eq!(runner.aws_sso_ready(&spec("zz-none-1"), 10_000).await.unwrap_err(), EXPIRED);
    keep_session(&runner, "zz-none-1", 3600, &[]);
    let mut other = spec("zz-none-1");
    other.aws_sso.as_mut().unwrap().start_url = "https://d-0000000000.awsapps.com/start".into();
    assert_eq!(runner.aws_sso_ready(&other, 10_000).await.unwrap_err(), EXPIRED);
    // A run never readied (its credentials missing) is refused by prepare too.
    assert_eq!(runner.prepare(&spec("zz-none-1"), &[], false, true).err().unwrap(), EXPIRED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signing_out_tells_the_portal_and_forgets_the_session_and_its_credentials_alone() {
    let dir = scratch("logout");
    let runner = runner(&dir);
    let mock = serve("zz-logout-1", Mock::default()).await;
    keep_session(&runner, "zz-logout-1", 3600, &[("AWS_ACCESS_KEY_ID", "ASIAOLD"), ("AWS_SECRET_ACCESS_KEY", "old-secret-value"), ("AWS_SESSION_TOKEN", "old-session-token"), ("EXAMPLE_OTHER", "kept-other-value")]);
    match runner.answer(IntegrationOp::OwnerStep { run: spec("zz-logout-1"), step: OwnerStep::Logout, timeout_ms: 10_000, code: None }).await {
        IntegrationResult::Ran(out) => assert_eq!(out.exit_code, Some(0)),
        other => panic!("{other:?}"),
    }
    assert_eq!(mock.lock().unwrap().logouts, 1);
    assert_eq!(kept(&runner), [("EXAMPLE_OTHER".to_owned(), "kept-other-value".to_owned())].into());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_cli_never_runs_its_own_sso_steps_for_an_identity_center_profile() {
    let dir = scratch("steps");
    let runner = runner(&dir);
    // A one-shot sign-in could show no code in time: refused, never `aws sso login`.
    match runner.answer(IntegrationOp::OwnerStep { run: spec("zz-steps-1"), step: OwnerStep::Login, timeout_ms: 10_000, code: None }).await {
        IntegrationResult::Refused { reason } => assert!(reason.contains("live session"), "{reason}"),
        other => panic!("{other:?}"),
    }
    match runner.answer(IntegrationOp::OwnerStepStart { session_id: format!("awssso_{}", uuid::Uuid::new_v4().simple()), run: spec("zz-steps-1"), step: OwnerStep::Logout, timeout_ms: 10_000, stdin_pipe: false }).await {
        IntegrationResult::Refused { reason } => assert!(reason.contains("signs in alone"), "{reason}"),
        other => panic!("{other:?}"),
    }
    // A bad parameter is refused before anything is called.
    let mut bad = spec("zz-steps-1");
    bad.aws_sso.as_mut().unwrap().start_url = "http://127.0.0.1/start".into();
    assert!(runner.aws_sso_ready(&bad, 10_000).await.unwrap_err().contains("https"));
    // A GovCloud or China portal is refused plainly, never signed in to.
    for region in ["us-gov-west-1", "cn-north-1"] {
        let mut far = spec("zz-steps-1");
        far.aws_sso.as_mut().unwrap().sso_region = region.into();
        assert!(runner.aws_sso_ready(&far, 10_000).await.unwrap_err().contains("GovCloud (US) or China"), "{region}");
        match runner.answer(IntegrationOp::OwnerStepStart { session_id: format!("awssso_{}", uuid::Uuid::new_v4().simple()), run: far, step: OwnerStep::Login, timeout_ms: 10_000, stdin_pipe: false }).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("GovCloud (US) or China"), "{reason}"),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn aws_error_codes_are_read_from_the_body_the_type_or_the_header() {
    assert_eq!(error_code(400, None, &json!({ "error": "authorization_pending" })), "authorization_pending");
    assert_eq!(error_code(400, None, &json!({ "__type": "com.amazonaws.ssooidc#SlowDownException" })), "slow_down");
    assert_eq!(error_code(400, Some("ExpiredTokenException:http://internal.amazon.com/coral/com.amazonaws.ssooidc/"), &Value::Null), "expired_token");
    assert_eq!(error_code(401, Some("UnauthorizedException"), &json!({ "message": "x" })), "unauthorized");
    assert_eq!(error_code(403, None, &Value::Null), "unauthorized");
    assert_eq!(error_code(500, None, &Value::Null), "http_500");
    assert_eq!(error_code(400, None, &json!({ "error": "bad\ncode <script>" })), "badcodescript", "never more than a code");
}

#[test]
fn a_sessions_tokens_and_client_secret_are_scrubbed_on_their_own() {
    let session = Session { access_token: ACCESS.into(), refresh_token: Some(REFRESH.into()), client_secret: CLIENT_SECRET.into(), client_id: "id".into(), ..Session::default() };
    let parts = secret_parts(&serde_json::to_string(&session).unwrap());
    assert_eq!(parts, vec![ACCESS.to_owned(), REFRESH.to_owned(), CLIENT_SECRET.to_owned()]);
    assert!(secret_parts("not json").is_empty());
}

/// Review 1 P2-1: a refresh that turns the refresh token over is kept at
/// once, so a role call that fails after it never loses the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refreshed_session_is_kept_even_when_the_role_call_after_it_fails() {
    let dir = scratch("rotate");
    let runner = runner(&dir);
    let mock = serve("zz-rotate-1", Mock { rotate: true, role_broken: 1, ..Mock::default() }).await;
    keep_session(&runner, "zz-rotate-1", -10, &[]);
    let why = runner.aws_sso_ready(&spec("zz-rotate-1"), 10_000).await.unwrap_err();
    assert!(why.contains("http_500") && why != EXPIRED, "{why}");
    let session: Session = serde_json::from_str(&kept(&runner)[SESSION_KEY]).unwrap();
    assert_eq!((session.access_token.as_str(), session.refresh_token.as_deref()), ("mock-access-token-0002", Some(ROTATED)), "the turned-over token is kept");
    assert_eq!(session.role_expires_at, 0, "nothing minted with it yet");
    // The next run mints with the kept token, refreshing nothing.
    runner.aws_sso_ready(&spec("zz-rotate-1"), 10_000).await.unwrap();
    let mock = mock.lock().unwrap();
    assert_eq!((mock.refreshes, mock.roles), (1, 2));
    assert_eq!(mock.bearers, vec!["mock-access-token-0002".to_owned(), "mock-access-token-0002".to_owned()]);
}

/// Review 1 P2-2: credentials that would run out before a run could end
/// are minted again first, never handed to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn credentials_that_would_not_outlast_the_run_are_minted_again() {
    assert_eq!(mint_headroom(10_000), 11 * 60);
    assert_eq!(mint_headroom(600_000), 11 * 60);
    assert_eq!(mint_headroom(900_000), 16 * 60);
    let dir = scratch("headroom");
    let runner = runner(&dir);
    let mock = serve("zz-headroom-1", Mock::default()).await;
    // Seven minutes left and a run of up to ten: minted again.
    keep_minted(&runner, "zz-headroom-1", 7 * 60);
    runner.aws_sso_ready(&spec("zz-headroom-1"), 600_000).await.unwrap();
    assert_eq!(mock.lock().unwrap().roles, 1);
    assert_eq!(kept(&runner)["AWS_ACCESS_KEY_ID"], "ASIAMOCK0001");
    // Twenty minutes left: a ten-minute run keeps them, a longer one does not.
    keep_minted(&runner, "zz-headroom-1", 20 * 60);
    runner.aws_sso_ready(&spec("zz-headroom-1"), 600_000).await.unwrap();
    assert_eq!(mock.lock().unwrap().roles, 1);
    assert_eq!(kept(&runner)["AWS_ACCESS_KEY_ID"], "ASIAKEPT0000");
    runner.aws_sso_ready(&spec("zz-headroom-1"), 1_200_000).await.unwrap();
    assert_eq!(mock.lock().unwrap().roles, 2);
}

/// Two runs at once of one profile mint once: the second waits on the
/// profile's lock, then finds the first's credentials.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_runs_at_once_mint_once() {
    let dir = scratch("together");
    let runner = runner(&dir);
    let mock = serve("zz-together-1", Mock { role_delay_ms: 500, ..Mock::default() }).await;
    keep_session(&runner, "zz-together-1", 3600, &[]);
    let (first, second) = (spec("zz-together-1"), spec("zz-together-1"));
    let (one, two) = tokio::join!(runner.aws_sso_ready(&first, 10_000), runner.aws_sso_ready(&second, 10_000));
    one.unwrap();
    two.unwrap();
    assert_eq!(mock.lock().unwrap().roles, 1);
}

/// `slow_down` widens the wait between polls by five seconds, as RFC 8628 says.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_down_widens_the_wait_between_polls() {
    let dir = scratch("slow");
    let runner = runner(&dir);
    let mock = serve("zz-slow-1", Mock { slow_down: 1, ..Mock::default() }).await;
    let (state, error, _) = sign_in(&runner, "zz-slow-1").await;
    assert_eq!((state, error), (OwnerStepSessionState::Done, None));
    let mock = mock.lock().unwrap();
    assert_eq!(mock.polls, 2);
    let waited = mock.poll_times[1] - mock.poll_times[0];
    assert!(waited >= std::time::Duration::from_millis(5_500), "{waited:?}");
}

/// A busy or unreachable IAM Identity Center is asked again until the code
/// runs out, never ending the sign-in at its first answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_identity_center_is_asked_again() {
    let dir = scratch("busy");
    let runner = runner(&dir);
    let mock = serve("zz-busy-1", Mock { token_busy: 2, ..Mock::default() }).await;
    let (state, error, _) = sign_in(&runner, "zz-busy-1").await;
    assert_eq!((state, error), (OwnerStepSessionState::Done, None));
    assert_eq!(mock.lock().unwrap().polls, 3);
    assert!(kept(&runner).contains_key(SESSION_KEY));
}

/// A client kept from before that AWS no longer takes is registered again,
/// once; one that never said when it ends is never used again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kept_client_aws_turns_down_or_that_never_said_when_it_ends_is_registered_again() {
    let dir = scratch("client");
    let runner = runner(&dir);
    let mock = serve("zz-client-1", Mock { device_invalid_client: 1, ..Mock::default() }).await;
    keep_session(&runner, "zz-client-1", 3600, &[]);
    let (state, error, _) = sign_in(&runner, "zz-client-1").await;
    assert_eq!((state, error), (OwnerStepSessionState::Done, None));
    {
        let mock = mock.lock().unwrap();
        assert_eq!((mock.registers, mock.devices), (1, 2), "turned down, registered again, started again");
    }

    let dir = scratch("client-noexpiry");
    let runner = self::runner(&dir);
    let mock = serve("zz-client-2", Mock { register_no_expiry: true, ..Mock::default() }).await;
    let (state, ..) = sign_in(&runner, "zz-client-2").await;
    assert_eq!(state, OwnerStepSessionState::Done);
    let session: Session = serde_json::from_str(&kept(&runner)[SESSION_KEY]).unwrap();
    assert_eq!(session.client_expires_at, 0);
    let (state, ..) = sign_in(&runner, "zz-client-2").await;
    assert_eq!(state, OwnerStepSessionState::Done);
    assert_eq!(mock.lock().unwrap().registers, 2, "never used again");
}

/// Review 1 m1: called off while AWS is still asked for the token, the
/// sign-in ends at once and keeps nothing, even once AWS answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_called_off_mid_flight_ends_at_once_and_keeps_nothing() {
    let dir = scratch("cancel");
    let runner = runner(&dir);
    let mock = serve("zz-cancel-1", Mock { token_delay_ms: 6_000, ..Mock::default() }).await;
    let id = format!("awssso_{}", uuid::Uuid::new_v4().simple());
    assert!(matches!(runner.answer(IntegrationOp::OwnerStepStart { session_id: id.clone(), run: spec("zz-cancel-1"), step: OwnerStep::Login, timeout_ms: 60_000, stdin_pipe: false }).await, IntegrationResult::OwnerStepStarted { .. }));
    // Its code shown, and its first poll sent (after a one-second interval).
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        assert!(tokio::time::Instant::now() < deadline, "no code shown");
        if mock.lock().unwrap().polls > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let started = tokio::time::Instant::now();
    match runner.answer(IntegrationOp::OwnerStepCancel { session_id: id }).await {
        IntegrationResult::OwnerStepCancelled { cancelled, .. } => assert!(cancelled, "ended as called off"),
        other => panic!("{other:?}"),
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "never waited for AWS: {:?}", started.elapsed());
    // Past when AWS would have answered: still nothing kept.
    tokio::time::sleep(std::time::Duration::from_secs(7)).await;
    assert!(kept(&runner).is_empty(), "{:?}", kept(&runner).keys().collect::<Vec<_>>());
    assert_eq!(mock.lock().unwrap().roles, 0);
}

/// A profile removed while its sign-in is under way never gets its secrets file back; one added again
/// under its name signs in as any does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_wiped_during_its_sign_in_is_never_made_again() {
    let region = "zz-wiped-1";
    let dir = scratch("wiped");
    let runner = runner(&dir);
    let hold = Arc::new(tokio::sync::Notify::new());
    let mock = serve(region, Mock { hold_role: Some(hold.clone()), ..Mock::default() }).await;
    let until = |met: fn(&Mock) -> bool| {
        let mock = mock.clone();
        async move {
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
            while !met(&mock.lock().unwrap()) {
                assert!(tokio::time::Instant::now() < deadline, "the sign-in never came that far");
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }
    };
    let wipe = || async {
        let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: "aws".into(), profile: "work".into() }).await;
        assert!(matches!(wiped, IntegrationResult::ProfileWiped { .. }), "{wiped:?}");
    };
    let gone = |(state, why, _): (OwnerStepSessionState, Option<String>, Option<String>)| {
        assert_eq!((state, why.as_deref()), (OwnerStepSessionState::Cancelled, Some("this profile was removed before the sign-in finished")));
        assert!(!runner.secrets_file("aws", "work").unwrap().exists(), "no file for a profile that is gone");
    };

    // Its token in hand, the role's credentials the last thing before both
    // are kept.
    let id = start(&runner, region).await;
    until(|mock| mock.roles == 1).await;
    wipe().await;
    hold.notify_one();
    gone(follow(&id, region).await);

    // Still waiting on the owner: AWS is asked no more.
    let before = {
        let mut mock = mock.lock().unwrap();
        mock.pending = 1_000;
        mock.polls
    };
    let id = start(&runner, region).await;
    until(|mock| mock.pending < 1_000).await;
    wipe().await;
    gone(follow(&id, region).await);
    {
        let mut mock = mock.lock().unwrap();
        assert!(mock.polls <= before + 2, "asked on after its profile went");
        assert_eq!(mock.roles, 1);
        (mock.pending, mock.hold_role) = (0, None);
    }

    // Added again under the same name.
    let (state, error, _) = sign_in(&runner, region).await;
    assert_eq!((state, error), (OwnerStepSessionState::Done, None));
    assert!(kept(&runner).contains_key(SESSION_KEY));
}

/// A profile removed while AWS is asked for one step of its sign-in: the
/// next step is never asked for, no code is shown for a profile that is
/// gone, and it ends as called off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_wiped_between_steps_asks_aws_nothing_more() {
    // What is held; how often a client is registered, a device flow started,
    // the token polled for and the role asked for by the end.
    // `told`: the removal's own call-off reaches it too, or its count alone.
    let steps = [("register", "/client/register", (1, 0, 0, 0)), ("device", "/device_authorization", (1, 1, 0, 0)), ("token", "/token", (1, 1, 1, 0))];
    for (n, (told, (name, path, asked))) in [true, false].into_iter().flat_map(|told| steps.map(|step| (told, step))).enumerate() {
        let region = format!("zz-steps-{}", n + 1);
        let dir = scratch(&format!("steps-{name}"));
        let runner = runner(&dir);
        let hold = Arc::new(tokio::sync::Notify::new());
        let mock = serve(&region, Mock { hold: Some((path, hold.clone())), ..Mock::default() }).await;
        let count = || {
            let mock = mock.lock().unwrap();
            (mock.registers, mock.devices, mock.polls, mock.roles)
        };
        let id = start(&runner, &region).await;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
        while count() != asked {
            assert!(tokio::time::Instant::now() < deadline, "{name}: never came that far: {:?}", count());
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        if told {
            let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: "aws".into(), profile: "work".into() }).await;
            assert!(matches!(wiped, IntegrationResult::ProfileWiped { .. }), "{name}: {wiped:?}");
        } else {
            super::super::local_import::note_wipe(&runner, "aws", "work");
        }
        hold.notify_one();
        let (state, why, code) = follow(&id, &region).await;
        assert_eq!((state, why.as_deref()), (OwnerStepSessionState::Cancelled, Some("this profile was removed before the sign-in finished")), "{name}");
        assert!(name == "token" || code.is_none(), "{name}: a code shown for a profile that is gone");
        assert_eq!(count(), asked, "{name}: AWS asked for more after its profile went");
        assert!(!runner.secrets_file("aws", "work").unwrap().exists(), "{name}");
    }
}

/// The role turned down after its profile was removed: called off, never
/// said to have failed. And a sign-in with everything in hand that waits
/// for the profile's lock while the removal holds it keeps nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_that_waits_on_its_profiles_removal_keeps_nothing() {
    for (region, broken) in [("zz-lastly-1", 0), ("zz-lastly-2", 1)] {
        let dir = scratch(region);
        let runner = runner(&dir);
        let hold = Arc::new(tokio::sync::Notify::new());
        let mock = serve(region, Mock { hold_role: Some(hold.clone()), role_broken: broken, ..Mock::default() }).await;
        let id = start(&runner, region).await;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
        while mock.lock().unwrap().roles == 0 {
            assert!(tokio::time::Instant::now() < deadline, "the role was never asked for");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        // The removal is first in line for the lock, the sign-in after it.
        let lock = runner.profile_lock("aws", "work");
        let turn = lock.clone().lock_owned().await;
        let held = Arc::strong_count(&lock);
        let wiping = tokio::spawn({
            let runner = runner.clone();
            async move { runner.answer(IntegrationOp::ProfileWipe { integration_id: "aws".into(), profile: "work".into() }).await }
        });
        in_line(&lock, held).await;
        if broken > 0 {
            // Counted, not yet told: AWS's answer comes first, and the
            // sign-in ends on it, with nothing to keep and no lock to wait for.
            super::super::local_import::note_wipe(&runner, "aws", "work");
            hold.notify_one();
            let (state, why, _) = follow(&id, region).await;
            assert_eq!((state, why.as_deref()), (OwnerStepSessionState::Cancelled, Some(PROFILE_REMOVED)), "{region}");
            drop(turn);
            assert!(matches!(wiping.await.unwrap(), IntegrationResult::ProfileWiped { .. }));
            assert!(!runner.secrets_file("aws", "work").unwrap().exists(), "{region}");
            continue;
        }
        hold.notify_one();
        in_line(&lock, held + 1).await;
        drop(turn);
        assert!(matches!(wiping.await.unwrap(), IntegrationResult::ProfileWiped { .. }));
        let (state, why, _) = follow(&id, region).await;
        assert_eq!((state, why.as_deref()), (OwnerStepSessionState::Cancelled, Some("this profile was removed before the sign-in finished")), "{region}");
        assert!(!runner.secrets_file("aws", "work").unwrap().exists(), "{region}");
    }
}

/// Its code run out once its profile is gone, by AWS's word or by its own
/// time: called off, never said to have run out. One whose turn to start
/// comes after the removal never starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_that_runs_out_after_its_profiles_removal_reads_as_called_off() {
    for (region, by_aws) in [("zz-gone-out-1", true), ("zz-gone-out-2", false)] {
        let dir = scratch(region);
        let runner = runner(&dir);
        let hold = Arc::new(tokio::sync::Notify::new());
        // AWS's own word is held; its time (2 s) runs out before a poll due
        // only after it (`slow_down`: 6 s).
        let mock = if by_aws { Mock { device_error: Some("expired_token"), hold: Some(("/token", hold.clone())), ..Mock::default() } } else { Mock { slow_down: 1, device_expires_in: Some(2), ..Mock::default() } };
        let mock = serve(region, mock).await;
        let id = start(&runner, region).await;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
        while mock.lock().unwrap().polls == 0 {
            assert!(tokio::time::Instant::now() < deadline, "the token was never asked for");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        // Its count alone, its call-off not come yet.
        super::super::local_import::note_wipe(&runner, "aws", "work");
        hold.notify_one();
        let (state, why, _) = follow(&id, region).await;
        assert_eq!((state, why.as_deref()), (OwnerStepSessionState::Cancelled, Some(PROFILE_REMOVED)), "{region}");
    }

    let dir = scratch("gone-start");
    let runner = runner(&dir);
    let mock = serve("zz-gone-start-1", Mock::default()).await;
    let lock = runner.profile_lock("aws", "work");
    let turn = lock.clone().lock_owned().await;
    let held = Arc::strong_count(&lock);
    let starting = tokio::spawn({
        let runner = runner.clone();
        async move { runner.answer(IntegrationOp::OwnerStepStart { session_id: format!("awssso_{}", uuid::Uuid::new_v4().simple()), run: spec("zz-gone-start-1"), step: OwnerStep::Login, timeout_ms: 60_000, stdin_pipe: false }).await }
    });
    in_line(&lock, held).await;
    super::super::local_import::note_wipe(&runner, "aws", "work");
    drop(turn);
    assert!(matches!(starting.await.unwrap(), IntegrationResult::Refused { reason } if reason == PROFILE_REMOVED));
    assert_eq!(mock.lock().unwrap().registers, 0);
}

/// Review 1 m3: a device code said to last for ever is held to the live
/// sign-in's own limit, never overflowing its clock.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_garbled_expiry_never_breaks_the_sign_in() {
    let dir = scratch("garbled");
    let runner = runner(&dir);
    let _mock = serve("zz-garbled-1", Mock { device_expires_in: Some(i64::MAX), ..Mock::default() }).await;
    let (state, error, code) = sign_in(&runner, "zz-garbled-1").await;
    assert_eq!((state, error, code.as_deref()), (OwnerStepSessionState::Done, None, Some("ABCD-EFGH")));
}

/// Review 1 m9: the session itself is never a program's variable.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_session_is_never_a_programs_variable() {
    let dir = scratch("session-env");
    let runner = runner(&dir);
    keep_minted(&runner, "zz-sessenv-1", 3600);
    let mut run = spec("zz-sessenv-1");
    run.secret_envs.push(SESSION_KEY.into());
    assert!(runner.prepare(&run, &[], false, true).err().unwrap().contains("cannot carry a secret"));
}

/// What an adoption cut short left open of a profile is closed in the very
/// turn an IAM Identity Center sign-in starts in, is kept in, or a sign-out
/// is made in: no later start puts what was before over it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_adoption_left_open_is_closed_as_identity_center_signs_in_or_out() {
    use super::super::local_signin::{sweep, tests::left_open};
    let region = "zz-adopted-1";
    let dir = scratch("adopted");
    let runner = runner(&dir);
    let hold = Arc::new(tokio::sync::Notify::new());
    let mock = serve(region, Mock { hold_role: Some(hold.clone()), ..Mock::default() }).await;
    let other = ("EXAMPLE_OTHER".to_owned(), "kept-other-value".to_owned());
    runner.write_secrets(&runner.secrets_file("aws", "work").unwrap(), &[other.clone()].into()).unwrap();
    // Left open before it starts, and again while it waits.
    let before = left_open(&runner, "aws", "work");
    let id = start(&runner, region).await;
    assert!(!before.exists() && kept(&runner) == [other.clone()].into(), "put back before it starts");
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    while mock.lock().unwrap().roles == 0 {
        assert!(tokio::time::Instant::now() < deadline, "the role was never asked for");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let meanwhile = left_open(&runner, "aws", "work");
    hold.notify_one();
    assert_eq!(follow(&id, region).await.0, OwnerStepSessionState::Done);
    assert!(!meanwhile.exists() && sweep(&runner.data) == 0);
    let signed_in = kept(&runner);
    assert!(signed_in.contains_key(SESSION_KEY) && signed_in.contains_key(&other.0) && !signed_in.contains_key("AN_ADOPTED_KEY"));
    // Signed out over one left open.
    let last = left_open(&runner, "aws", "work");
    let sign_out = || runner.answer(IntegrationOp::OwnerStep { run: spec(region), step: OwnerStep::Logout, timeout_ms: 10_000, code: None });
    assert!(matches!(sign_out().await, IntegrationResult::Ran(_)));
    assert!(!last.exists() && sweep(&runner.data) == 0);
    assert_eq!(kept(&runner), [other].into());
    // And one that waits while the profile is removed changes nothing.
    let lock = runner.profile_lock("aws", "work");
    let turn = lock.clone().lock_owned().await;
    let mut waiting = Box::pin(sign_out());
    assert!(tokio::time::timeout(std::time::Duration::from_millis(50), &mut waiting).await.is_err());
    super::super::local_import::note_wipe(&runner, "aws", "work");
    drop(turn);
    assert_eq!(waiting.await, IntegrationResult::Refused { reason: PROFILE_REMOVED.to_owned() });
}
