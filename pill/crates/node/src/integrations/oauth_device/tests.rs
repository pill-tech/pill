//! The node's own OAuth device sign-in against a mock of the service on
//! loopback: the flow, how often it asks, how it ends otherwise, what is
//! kept and what is never said, and the sign-out.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, IntegrationRunSpec, OauthDeviceRun, OwnerStep, OwnerStepSessionState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::{in_line, owner_step, read_secrets, Clipboard, Runner};
use super::{DEVICE_GRANT, INTERVAL_UNIT, PROFILE_REMOVED, TEST_HOSTS};

const TOKEN: &str = "mock-access-token-0001";
const DEVICE_CODE: &str = "mock-device-code-0001";
const TOKEN_ENV: &str = "EXAMPLE_API_TOKEN";

/// One answer of the mock: a status and a body.
type Answer = (u16, &'static str);

/// What the mock answers and what it was asked.
#[derive(Default)]
struct Mock {
    /// The token's answers, in turn: a status and a body; none left, the token.
    polls: VecDeque<(u16, &'static str)>,
    /// The device request's answer, where it is not a code.
    device: Option<(u16, &'static str)>,
    /// `expires_in` and `interval`, as its answer says them.
    expires_in: Option<u64>,
    interval: Option<u64>,
    /// How the revocation is answered; none: 200, with no body.
    revoke: Option<u16>,
    /// Every request: its path and its form.
    asked: Vec<(String, String)>,
    /// When each poll came.
    times: Vec<tokio::time::Instant>,
    /// A path whose answer waits until told.
    hold: Option<(&'static str, Arc<tokio::sync::Notify>)>,
}

fn respond(mock: &mut Mock, path: &str, form: &str) -> (u16, String) {
    mock.asked.push((path.to_owned(), form.to_owned()));
    match path {
        "/oauth/authorize_device" => match mock.device {
            Some((status, body)) => (status, body.to_owned()),
            None => (
                200,
                serde_json::json!({
                    "device_code": DEVICE_CODE, "user_code": "PWBGK9MF",
                    "verification_uri": "https://auth.example.com/oauth/device",
                    "verification_uri_complete": "https://auth.example.com/oauth/device?user_code=PWBGK9MF",
                    "expires_in": mock.expires_in.unwrap_or(300), "interval": mock.interval.unwrap_or(5),
                })
                .to_string(),
            ),
        },
        "/oauth/token" => {
            mock.times.push(tokio::time::Instant::now());
            match mock.polls.pop_front() {
                Some((status, body)) => (status, body.to_owned()),
                None => (200, serde_json::json!({ "access_token": TOKEN, "token_type": "Bearer", "scope": "read_user" }).to_string()),
            }
        }
        "/oauth/revoke" => (mock.revoke.unwrap_or(200), String::new()),
        _ => (404, String::new()),
    }
}

/// The mock on loopback, standing in for `host` alone.
async fn serve(host: &str, mock: Mock) -> Arc<Mutex<Mock>> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    TEST_HOSTS.lock().unwrap().insert(host.to_owned(), format!("http://{}", listener.local_addr().unwrap()));
    let state = Arc::new(Mutex::new(mock));
    let shared = state.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let state = shared.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let whole = loop {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&raw).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let length = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").and_then(|n| n.trim().parse::<usize>().ok())).unwrap_or(0);
                    if body.len() >= length {
                        assert!(head.to_ascii_lowercase().contains("content-type: application/x-www-form-urlencoded"), "{head}");
                        break (head.split_whitespace().nth(1).unwrap_or_default().to_owned(), body.to_owned());
                    }
                };
                let ((status, body), hold) = {
                    let mut mock = state.lock().unwrap();
                    let hold = mock.hold.clone().filter(|(path, _)| *path == whole.0);
                    (respond(&mut mock, &whole.0, &whole.1), hold)
                };
                if let Some((_, hold)) = hold {
                    hold.notified().await;
                }
                let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    state
}

fn pending() -> (u16, &'static str) {
    (400, r#"{"error":"authorization_pending","error_description":"mock"}"#)
}

fn runner(name: &str) -> Runner {
    let dir = std::env::temp_dir().join(format!("pill-oauthdevice-{name}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::fs::canonicalize(dir).unwrap();
    let runner = Runner { data: dir.join("data"), path: std::ffi::OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
    std::fs::create_dir_all(runner.bin()).unwrap();
    runner
}

fn spec(host: &str) -> IntegrationRunSpec {
    IntegrationRunSpec {
        integration_id: "example".into(),
        profile: "work".into(),
        program: "ex-tool".into(),
        secret_envs: vec![TOKEN_ENV.into(), "EXAMPLE_OTHER".into()],
        allowed_hosts: vec![host.to_owned()],
        oauth_device: Some(OauthDeviceRun {
            device_url: format!("https://{host}/oauth/authorize_device"),
            token_url: format!("https://{host}/oauth/token"),
            revoke_url: Some(format!("https://{host}/oauth/revoke")),
            client_id: "public-client-1".into(),
            scopes: vec!["read_user".into(), "write_databases".into()],
            token_env: TOKEN_ENV.into(),
        }),
        ..IntegrationRunSpec::default()
    }
}

fn keep(runner: &Runner, kept: &[(&str, &str)]) {
    let kept: BTreeMap<String, String> = kept.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    runner.write_secrets(&runner.secrets_file("example", "work").unwrap(), &kept).unwrap();
}

fn kept(runner: &Runner) -> BTreeMap<String, String> {
    read_secrets(&runner.secrets_file("example", "work").unwrap()).unwrap()
}

/// How a sign-in went: its end, why, and all it said.
struct Ended {
    state: OwnerStepSessionState,
    error: Option<String>,
    said: String,
    parsed: Vec<pill_proto::integrations_exec::OwnerStepParsed>,
}

async fn start(runner: &Runner, run: IntegrationRunSpec) -> String {
    let id = format!("oauthdev_{}", uuid::Uuid::new_v4().simple());
    match runner.answer(IntegrationOp::OwnerStepStart { session_id: id.clone(), run, step: OwnerStep::Login, timeout_ms: 60_000, stdin_pipe: false }).await {
        IntegrationResult::OwnerStepStarted { session_id } => assert_eq!(session_id, id),
        other => panic!("{other:?}"),
    }
    id
}

async fn follow(id: &str) -> Ended {
    let (mut seq, mut said, mut seen) = (0, String::new(), Vec::new());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        assert!(tokio::time::Instant::now() < deadline, "the sign-in never ended: {said}");
        let answer = owner_step::poll(id, seq, 2_000).await;
        // Nothing the node hands the hub holds the token or the device code.
        let wire = serde_json::to_string(&answer).unwrap();
        assert!(!wire.contains(TOKEN) && !wire.contains(DEVICE_CODE), "{wire}");
        match answer {
            IntegrationResult::OwnerStepEvents { state, seq: now, parsed, error, chunks, .. } => {
                seq = now;
                chunks.iter().for_each(|chunk| said.push_str(&chunk.text));
                seen.push(parsed);
                if state.is_terminal() {
                    return Ended { state, error, said, parsed: seen };
                }
            }
            other => panic!("{other:?}"),
        }
    }
}

/// The code and its page are shown, the token is polled for no sooner than
/// the interval (longer after `slow_down`), a busy service is asked again,
/// and the token is kept beside the profile's other secrets, never said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_sign_in_shows_its_code_and_keeps_the_token_here_alone() {
    let host = "happy.example.com";
    let runner = runner("happy");
    keep(&runner, &[("EXAMPLE_OTHER", "kept-before")]);
    let mock = serve(host, Mock { polls: [pending(), (400, r#"{"error":"slow_down"}"#), (503, ""), pending()].into(), ..Mock::default() }).await;
    let ended = follow(&start(&runner, spec(host)).await).await;
    assert_eq!((ended.state, ended.error), (OwnerStepSessionState::Done, None), "{}", ended.said);
    let shown = ended.parsed.iter().find(|parsed| parsed.device_code.is_some()).expect("the code was shown");
    assert_eq!(shown.device_code.as_deref(), Some("PWBGK9MF"));
    assert_eq!(shown.verification_uri.as_deref(), Some("https://auth.example.com/oauth/device?user_code=PWBGK9MF"), "the complete page over the plain one");
    assert_eq!(shown.expires_in_secs, Some(300));
    assert_eq!(kept(&runner), [(TOKEN_ENV.to_owned(), TOKEN.to_owned()), ("EXAMPLE_OTHER".to_owned(), "kept-before".to_owned())].into());
    let mock = mock.lock().unwrap();
    assert_eq!(mock.asked[0], ("/oauth/authorize_device".to_owned(), "client_id=public-client-1&scope=read_user+write_databases".to_owned()));
    let form = &mock.asked[1].1;
    assert!(form.contains(&format!("grant_type={}", DEVICE_GRANT.replace(':', "%3A"))) && form.contains(&format!("device_code={DEVICE_CODE}")) && form.contains("client_id=public-client-1"), "{form}");
    let gaps: Vec<Duration> = mock.times.windows(2).map(|two| two[1] - two[0]).collect();
    assert_eq!(gaps.len(), 4);
    assert!(gaps[0] >= INTERVAL_UNIT * 5, "{gaps:?}");
    assert!(gaps[1..].iter().all(|gap| *gap >= INTERVAL_UNIT * 10), "slow_down adds five for good: {gaps:?}");
    assert!(!mock.asked.iter().any(|(path, _)| path == "/oauth/revoke"));
}

/// Whatever interval the service names, it is never asked more often than
/// every five seconds.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shorter_interval_is_held_to_five_seconds() {
    let host = "interval.example.com";
    let runner = runner("interval");
    let mock = serve(host, Mock { interval: Some(1), polls: [pending(), pending()].into(), ..Mock::default() }).await;
    assert_eq!(follow(&start(&runner, spec(host)).await).await.state, OwnerStepSessionState::Done);
    let times = mock.lock().unwrap().times.clone();
    assert!(times.windows(2).all(|two| two[1] - two[0] >= INTERVAL_UNIT * 5), "{times:?}");
}

/// Turned down, run out, refused or answered with what no program can use:
/// each ends as it is, in words that hold only the service's code, and
/// nothing is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_that_does_not_finish_says_how_and_keeps_nothing() {
    use OwnerStepSessionState::{Expired, Failed};
    let cases: [(&str, (u16, &'static str), OwnerStepSessionState, &str); 10] = [
        ("denied", (400, r#"{"error":"access_denied","error_description":"private words"}"#), Failed, "The sign-in was turned down on its page"),
        ("expired", (400, r#"{"error":"expired_token"}"#), Expired, ""),
        ("client", (401, r#"{"error":"invalid_client","error_description":"private words"}"#), Failed, "The sign-in did not finish: the service said invalid_client"),
        ("moved", (302, ""), Failed, "The sign-in did not finish: the service said http_302"),
        ("dpop", (200, r#"{"access_token":"bound-token-0001","token_type":"DPoP"}"#), Failed, "The sign-in did not finish: the service said unsupported_token_type"),
        // A kind that is no word at all is no bearer token either.
        ("kindnumber", (200, r#"{"access_token":"bound-token-0001","token_type":7}"#), Failed, "The sign-in did not finish: the service said unsupported_token_type"),
        ("kindnull", (200, r#"{"access_token":"bound-token-0001","token_type":null}"#), Failed, "The sign-in did not finish: the service said unsupported_token_type"),
        ("kindlist", (200, r#"{"access_token":"bound-token-0001","token_type":["Bearer"]}"#), Failed, "The sign-in did not finish: the service said unsupported_token_type"),
        ("empty", (200, r#"{"token_type":"Bearer"}"#), Failed, "The sign-in did not finish: the service said no_access_token"),
        ("short", (200, r#"{"access_token":"abc","token_type":"Bearer"}"#), Failed, "The sign-in did not finish: the service said no_access_token"),
    ];
    for (name, answer, state, why) in cases {
        let host = format!("{name}.example.com");
        let runner = runner(name);
        serve(&host, Mock { polls: [answer].into(), ..Mock::default() }).await;
        let ended = follow(&start(&runner, spec(&host)).await).await;
        assert_eq!((ended.state, ended.error.as_deref().unwrap_or_default()), (state, why), "{name}");
        assert!(!ended.said.contains("private words") && kept(&runner).is_empty(), "{name}: {}", ended.said);
    }
    // One that gives no code at all.
    for (name, answer, why) in [
        ("nodevice", (400, r#"{"error":"unauthorized_client"}"#), "The sign-in could not start: the service said unauthorized_client"),
        ("nopage", (200, r#"{"device_code":"d-123456","user_code":"ABCD-EFGH","verification_uri":"http://auth.example.com/device"}"#), "The sign-in could not start: the service gave no code, or no page to enter it on"),
    ] {
        let host = format!("{name}.example.com");
        let runner = runner(name);
        serve(&host, Mock { device: Some(answer), ..Mock::default() }).await;
        let ended = follow(&start(&runner, spec(&host)).await).await;
        assert_eq!((ended.state, ended.error.as_deref()), (Failed, Some(why)), "{name}");
    }
}

/// A code that runs out with nobody approving it ends as expired by this
/// machine's own clock.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_code_nobody_approves_runs_out() {
    let host = "runsout.example.com";
    let runner = runner("runsout");
    serve(host, Mock { expires_in: Some(1), polls: std::iter::repeat_n(pending(), 500).collect(), ..Mock::default() }).await;
    let ended = follow(&start(&runner, spec(host)).await).await;
    assert_eq!((ended.state, ended.error), (OwnerStepSessionState::Expired, None));
    assert!(kept(&runner).is_empty());
}

/// Called off while it waits: it ends at once, the service is asked no
/// more, and nothing is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_called_off_ends_at_once_and_keeps_nothing() {
    let host = "cancel.example.com";
    let runner = runner("cancel");
    let mock = serve(host, Mock { polls: std::iter::repeat_n(pending(), 500).collect(), ..Mock::default() }).await;
    let id = start(&runner, spec(host)).await;
    while mock.lock().unwrap().times.is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(matches!(runner.answer(IntegrationOp::OwnerStepCancel { session_id: id }).await, IntegrationResult::OwnerStepCancelled { cancelled: true, .. }));
    // One poll may have been on its way.
    tokio::time::sleep(INTERVAL_UNIT * 6).await;
    let polls = mock.lock().unwrap().times.len();
    tokio::time::sleep(INTERVAL_UNIT * 12).await;
    assert_eq!(mock.lock().unwrap().times.len(), polls, "asked no more");
    assert!(kept(&runner).is_empty());
}

/// Its profile wiped while it waits: the sign-in ends, and the wiped
/// profile's file is never made again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_wiped_meanwhile_keeps_no_token() {
    let host = "wiped.example.com";
    let runner = runner("wiped");
    let mock = serve(host, Mock { polls: std::iter::repeat_n(pending(), 3).collect(), ..Mock::default() }).await;
    let id = start(&runner, spec(host)).await;
    while mock.lock().unwrap().times.is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    super::super::local_import::note_wipe(&runner, "example", "work");
    let ended = follow(&id).await;
    assert_eq!((ended.state, ended.error.as_deref()), (OwnerStepSessionState::Cancelled, Some("this profile was removed before the sign-in finished")));
    assert!(!runner.secrets_file("example", "work").unwrap().exists());
}

async fn wipe(runner: &Runner) {
    let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "work".into() }).await;
    assert!(matches!(wiped, IntegrationResult::ProfileWiped { .. }), "{wiped:?}");
}

async fn asked_for(mock: &Arc<Mutex<Mock>>, path: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while !mock.lock().unwrap().asked.iter().any(|(asked, _)| asked == path) {
        assert!(tokio::time::Instant::now() < deadline, "{path} was never asked for");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Its profile removed while the service is asked for a step of it, by the
/// removal itself or by its count alone: it ends as called off and says so,
/// whatever the service then answers; the next step is never asked for, no
/// code is shown, and the removed profile's file is never made again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_removed_between_steps_ends_its_sign_in() {
    let cases: [(&str, &str, Option<Answer>); 4] = [
        ("device", "/oauth/authorize_device", None),
        ("token", "/oauth/token", None),
        ("ranout", "/oauth/token", Some((400, r#"{"error":"expired_token"}"#))),
        ("denied", "/oauth/token", Some((400, r#"{"error":"access_denied"}"#))),
    ];
    for (told, (name, path, poll)) in [true, false].into_iter().flat_map(|told| cases.map(|case| (told, case))) {
        let host = format!("removed-{name}-{told}.example.com");
        let runner = runner(&format!("removed-{name}"));
        let hold = Arc::new(tokio::sync::Notify::new());
        let mock = serve(&host, Mock { hold: Some((path, hold.clone())), polls: poll.into_iter().collect(), ..Mock::default() }).await;
        let id = start(&runner, spec(&host)).await;
        asked_for(&mock, path).await;
        if told {
            wipe(&runner).await;
        } else {
            super::super::local_import::note_wipe(&runner, "example", "work");
        }
        hold.notify_one();
        let ended = follow(&id).await;
        assert_eq!((ended.state, ended.error.as_deref()), (OwnerStepSessionState::Cancelled, Some(PROFILE_REMOVED)), "{name} {told}");
        assert!(name != "device" || ended.parsed.iter().all(|parsed| parsed.device_code.is_none()), "a code shown for a profile that is gone");
        assert!(!runner.secrets_file("example", "work").unwrap().exists(), "{name} {told}");
        let polls = mock.lock().unwrap().times.len();
        assert_eq!(polls, usize::from(name != "device"), "{name} {told}: asked for more after its profile went");
    }
}

/// With the token in hand it waits for the profile's lock behind the
/// removal: nothing is kept, and the token is revoked. One whose turn to
/// start comes after the removal never starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_behind_its_profiles_removal_keeps_nothing_and_never_starts() {
    let host = "behind.example.com";
    let runner = runner("behind");
    let hold = Arc::new(tokio::sync::Notify::new());
    let mock = serve(host, Mock { hold: Some(("/oauth/token", hold.clone())), ..Mock::default() }).await;
    let id = start(&runner, spec(host)).await;
    asked_for(&mock, "/oauth/token").await;
    let lock = runner.profile_lock("example", "work");
    let turn = lock.clone().lock_owned().await;
    let held = Arc::strong_count(&lock);
    let wiping = tokio::spawn({
        let runner = runner.clone();
        async move { wipe(&runner).await }
    });
    in_line(&lock, held).await;
    hold.notify_one();
    in_line(&lock, held + 1).await;
    drop(turn);
    wiping.await.unwrap();
    let ended = follow(&id).await;
    assert_eq!((ended.state, ended.error.as_deref()), (OwnerStepSessionState::Cancelled, Some(PROFILE_REMOVED)));
    assert!(!runner.secrets_file("example", "work").unwrap().exists());
    asked_for(&mock, "/oauth/revoke").await;

    let host = "neverstarts.example.com";
    let mock = serve(host, Mock::default()).await;
    let turn = lock.clone().lock_owned().await;
    let held = Arc::strong_count(&lock);
    let starting = tokio::spawn({
        let runner = runner.clone();
        async move { runner.answer(IntegrationOp::OwnerStepStart { session_id: format!("oauthdev_{}", uuid::Uuid::new_v4().simple()), run: spec(host), step: OwnerStep::Login, timeout_ms: 60_000, stdin_pipe: false }).await }
    });
    in_line(&lock, held).await;
    super::super::local_import::note_wipe(&runner, "example", "work");
    drop(turn);
    assert!(matches!(starting.await.unwrap(), IntegrationResult::Refused { reason } if reason == PROFILE_REMOVED));
    assert!(mock.lock().unwrap().asked.is_empty());

    // Signing out what keeps no token writes nothing either.
    let out = runner.answer(IntegrationOp::OwnerStep { run: spec(host), step: OwnerStep::Logout, timeout_ms: 30_000, code: None }).await;
    assert!(matches!(out, IntegrationResult::Ran(ran) if ran.exit_code == Some(0)));
    assert!(!runner.secrets_file("example", "work").unwrap().exists());
}

/// Signed out: the token is revoked at the service and forgotten here, the
/// profile's other secrets left; a service that cannot be told is said so,
/// and the token is forgotten all the same; with none kept, nothing is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_out_revokes_the_token_and_forgets_it() {
    for (name, revoke, says) in [("signout", None, "Signed out.\n"), ("signoutbusy", Some(503), "Signed out. The service could not be told; the sign-in was forgotten here.\n")] {
        let host = format!("{name}.example.com");
        let runner = runner(name);
        keep(&runner, &[(TOKEN_ENV, TOKEN), ("EXAMPLE_OTHER", "kept-before")]);
        let mock = serve(&host, Mock { revoke, ..Mock::default() }).await;
        let out = || async { runner.answer(IntegrationOp::OwnerStep { run: spec(&host), step: OwnerStep::Logout, timeout_ms: 30_000, code: None }).await };
        match out().await {
            IntegrationResult::Ran(ran) => assert_eq!((ran.exit_code, ran.stdout.as_str()), (Some(0), says)),
            other => panic!("{other:?}"),
        }
        assert_eq!(kept(&runner), [("EXAMPLE_OTHER".to_owned(), "kept-before".to_owned())].into());
        assert_eq!(mock.lock().unwrap().asked, [("/oauth/revoke".to_owned(), format!("client_id=public-client-1&token={TOKEN}"))]);
        assert!(matches!(out().await, IntegrationResult::Ran(ran) if ran.exit_code == Some(0) && ran.stdout == "Signed out.\n"));
        assert_eq!(mock.lock().unwrap().asked.len(), 1, "nothing kept, nothing asked");
    }
}

/// A service slow to take the token back holds up nothing else of the
/// profile's: the token is gone from it already, and its lock free, while
/// the answer is waited for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_out_waits_for_the_service_with_the_profile_free() {
    let host = "signoutslow.example.com";
    let runner = runner("signoutslow");
    keep(&runner, &[(TOKEN_ENV, TOKEN), ("EXAMPLE_OTHER", "kept-before")]);
    let answer = Arc::new(tokio::sync::Notify::new());
    let mock = serve(host, Mock { hold: Some(("/oauth/revoke", answer.clone())), ..Mock::default() }).await;
    let out = tokio::spawn({
        let runner = runner.clone();
        async move { runner.answer(IntegrationOp::OwnerStep { run: spec(host), step: OwnerStep::Logout, timeout_ms: 30_000, code: None }).await }
    });
    asked_for(&mock, "/oauth/revoke").await;
    assert_eq!(kept(&runner), [("EXAMPLE_OTHER".to_owned(), "kept-before".to_owned())].into(), "forgotten first");
    let lock = runner.profile_lock("example", "work");
    assert!(tokio::time::timeout(Duration::from_secs(5), lock.lock_owned()).await.is_ok(), "the profile is free meanwhile");
    assert!(!out.is_finished());
    answer.notify_one();
    assert!(matches!(out.await.unwrap(), IntegrationResult::Ran(ran) if ran.exit_code == Some(0) && ran.stdout == "Signed out.\n"));
}

/// A run whose addresses its manifest's network does not name, or whose
/// token is no secret of the profile's, is refused before anything is
/// asked; so is a one-shot sign-in, which could show no code in time.
#[tokio::test]
async fn a_run_out_of_its_bounds_is_refused_here_too() {
    let runner = runner("bounds");
    let refusal = |run: IntegrationRunSpec, step: OwnerStep, live: bool| {
        let runner = runner.clone();
        async move {
            let op = if live { IntegrationOp::OwnerStepStart { session_id: "oauthdev_bounds".into(), run, step, timeout_ms: 5_000, stdin_pipe: false } } else { IntegrationOp::OwnerStep { run, step, timeout_ms: 5_000, code: None } };
            match runner.answer(op).await {
                IntegrationResult::Refused { reason } => reason,
                other => panic!("{other:?}"),
            }
        }
    };
    let with = |change: &dyn Fn(&mut IntegrationRunSpec)| {
        let mut run = spec("bounds.example.com");
        change(&mut run);
        run
    };
    for step in [OwnerStep::Login, OwnerStep::Logout] {
        let live = step == OwnerStep::Login;
        let elsewhere = with(&|run| run.allowed_hosts = vec!["other.example.com".into()]);
        assert!(refusal(elsewhere, step, live).await.contains("which permissions.network does not name"));
        let unnamed = with(&|run| run.secret_envs.retain(|var| var != TOKEN_ENV));
        assert_eq!(refusal(unnamed, step, live).await, format!("{TOKEN_ENV} is not one of the profile's secrets"));
        let plain = with(&|run| run.oauth_device.as_mut().unwrap().token_url = "http://bounds.example.com/oauth/token".into());
        assert!(refusal(plain, step, live).await.contains("token_url is not https://"));
    }
    assert!(refusal(spec("bounds.example.com"), OwnerStep::Login, false).await.contains("runs as a live session"));
    assert!(refusal(spec("bounds.example.com"), OwnerStep::Probe, true).await.contains("signs in alone"));
    // Asked to wait for a pasted code: said to take none, not that it is
    // some other step than its sign-in.
    let piped = IntegrationOp::OwnerStepStart { session_id: "oauthdev_piped".into(), run: spec("bounds.example.com"), step: OwnerStep::Login, timeout_ms: 5_000, stdin_pipe: true };
    match runner.answer(piped).await {
        IntegrationResult::Refused { reason } => assert_eq!(reason, "an OAuth device sign-in is approved on its page: it takes no pasted code"),
        other => panic!("{other:?}"),
    }
}

/// What an adoption cut short left open of a profile is closed in the very
/// turn a device sign-in starts in, its token is kept in, or a sign-out is
/// made in: no later start puts what was before over it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_adoption_left_open_is_closed_as_a_device_sign_in_starts_is_kept_or_ends() {
    use super::super::local_signin::{sweep, tests::left_open};
    let host = "adopted.example.com";
    let runner = runner("adopted");
    // PlanetScale's: signed in so, and one whose own CLI's sign-in is adopted.
    let run = || IntegrationRunSpec { integration_id: "planetscale".into(), ..spec(host) };
    let file = runner.secrets_file("planetscale", "work").unwrap();
    let kept = || read_secrets(&file).unwrap();
    let other = ("EXAMPLE_OTHER".to_owned(), "kept-before".to_owned());
    runner.write_secrets(&file, &[other.clone()].into()).unwrap();
    let answer = Arc::new(tokio::sync::Notify::new());
    let mock = serve(host, Mock { hold: Some(("/oauth/token", answer.clone())), ..Mock::default() }).await;
    // Left open before it starts, and again while it waits.
    let before = left_open(&runner, "planetscale", "work");
    let id = start(&runner, run()).await;
    assert!(!before.exists() && kept() == [other.clone()].into(), "put back before it starts");
    asked_for(&mock, "/oauth/token").await;
    let meanwhile = left_open(&runner, "planetscale", "work");
    answer.notify_one();
    assert_eq!(follow(&id).await.state, OwnerStepSessionState::Done);
    assert!(!meanwhile.exists() && sweep(&runner.data) == 0);
    assert_eq!(kept(), [other.clone(), (TOKEN_ENV.to_owned(), TOKEN.to_owned())].into());
    // Signed out over one left open.
    let last = left_open(&runner, "planetscale", "work");
    let sign_out = || runner.answer(IntegrationOp::OwnerStep { run: run(), step: OwnerStep::Logout, timeout_ms: 10_000, code: None });
    assert!(matches!(sign_out().await, IntegrationResult::Ran(_)));
    assert!(!last.exists() && sweep(&runner.data) == 0);
    assert_eq!(kept(), [other].into());
    // And one that waits while the profile is removed changes nothing.
    let turn = runner.profile_lock("planetscale", "work").lock_owned().await;
    let mut waiting = Box::pin(sign_out());
    assert!(tokio::time::timeout(Duration::from_millis(50), &mut waiting).await.is_err());
    super::super::local_import::note_wipe(&runner, "planetscale", "work");
    drop(turn);
    assert_eq!(waiting.await, IntegrationResult::Refused { reason: PROFILE_REMOVED.to_owned() });
}
