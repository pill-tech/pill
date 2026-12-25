//! Codex's bare standby ([`zeron_harness::BareStandby`]) against the fake
//! app-server (`tests/fixtures/fake-codex.sh`): the handshake, every MCP
//! server checked off and the ephemeral bare thread are done when it opens,
//! no `turn/start` until it is asked, and its process goes with its one turn
//! (or at once, dropped unasked).

#![cfg(unix)]

use std::path::PathBuf;
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{CancellationToken, CodexHarness, Harness, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel, UserInputAnswer};

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("fake-codex.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

fn harness() -> CodexHarness {
    CodexHarness::new().with_executable(fixture_path()).with_graces(Duration::from_millis(50), Duration::from_millis(300))
}

fn request(dir: &std::path::Path, bare: bool) -> RunRequest {
    let mut env = std::collections::BTreeMap::new();
    env.insert("FAKE_CODEX_PIDFILE".to_owned(), dir.join("pid").to_string_lossy().into_owned());
    env.insert("FAKE_CODEX_TURN_MARK".to_owned(), dir.join("turn").to_string_lossy().into_owned());
    RunRequest {
        mcp: None,
        prompt: String::new(),
        prompt_prefix: None,
        harness: None,
        model: Some("gpt-6-luna".into()),
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: String::new(),
        sandbox: SandboxLevel::ReadOnly,
        auto_approve: false,
        access: Default::default(),
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        env,
        bare_system_prompt: bare.then(|| "Clean up the dictated transcript.".to_owned()),
        extra_mcp: Vec::new(),
    }
}

fn controls() -> (RunControls, CancellationToken) {
    let (_steer_tx, steer_rx) = mpsc::channel(1);
    let token = CancellationToken::new();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel::<Vec<UserInputAnswer>>();
            drop(tx);
            rx
        }),
        steering: steer_rx,
        interrupt: token.clone(),
        turn: Default::default(),
    };
    (controls, token)
}

fn pid(dir: &std::path::Path) -> i32 {
    std::fs::read_to_string(dir.join("pid")).unwrap().trim().parse().unwrap()
}

async fn gone(pid: i32) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    // SAFETY: signal 0 only probes whether the pid exists.
    while unsafe { libc::kill(pid, 0) } == 0 {
        if std::time::Instant::now() > deadline {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("the standby's app-server outlived it");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_standby_starts_its_bare_thread_and_no_turn_until_asked() {
    let dir = tempfile::tempdir().unwrap();
    let standby = harness().open_bare(request(dir.path(), true)).await.expect("opens").expect("a bare job gets a standby");
    // Its thread is started and its MCP servers checked; its turn is not.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(standby.is_alive());
    assert!(!dir.path().join("turn").exists(), "no turn/start before the ask: no tokens spent");
    let pid = pid(dir.path());

    let (controls, _token) = controls();
    let stream = standby.ask("scenario:standby <transcript>um the words</transcript>".into(), controls).await.expect("asked");
    let events: Vec<AgentEvent> = tokio::time::timeout(Duration::from_secs(10), stream.map(|e| e.expect("event")).collect())
        .await
        .expect("the turn ends");
    assert!(events.iter().any(|e| matches!(e, AgentEvent::TextDelta { text } if text == "clean words")), "{events:?}");
    assert!(
        matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Completed, .. })),
        "the stream ends at its completed Done: {events:?}"
    );
    let turn = std::fs::read_to_string(dir.path().join("turn")).unwrap();
    assert!(turn.contains("\"method\":\"turn/start\"") && turn.contains("um the words"), "{turn}");
    // The fake sleeps after its turn: only the standby ending it ends it.
    gone(pid).await;
}

#[tokio::test]
async fn a_standby_dropped_unasked_ends_its_app_server_with_no_turn() {
    let dir = tempfile::tempdir().unwrap();
    let standby = harness().open_bare(request(dir.path(), true)).await.unwrap().unwrap();
    let pid = pid(dir.path());
    drop(standby);
    gone(pid).await;
    assert!(!dir.path().join("turn").exists(), "cancelled before the ask: not one turn");
}

#[tokio::test]
async fn a_standby_whose_thread_keeps_an_mcp_server_on_never_opens() {
    let dir = tempfile::tempdir().unwrap();
    let mut req = request(dir.path(), true);
    req.env.insert("FAKE_CODEX_LIVE_MCP".into(), "1".into());
    let failed = match harness().open_bare(req).await {
        Err(e) => e.to_string(),
        Ok(_) => panic!("a standby with an MCP server on opened"),
    };
    assert!(failed.contains("MCP servers test stay enabled"), "{failed}");
    gone(pid(dir.path())).await;
    assert!(!dir.path().join("turn").exists());
}

#[tokio::test]
async fn only_a_bare_system_job_gets_a_standby() {
    let dir = tempfile::tempdir().unwrap();
    assert!(harness().open_bare(request(dir.path(), false)).await.unwrap().is_none());
    assert!(!dir.path().join("pid").exists(), "nothing was started for it");
}
