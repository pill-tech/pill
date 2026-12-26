//! A steer sent into a parked runtime holds it (bugs #9139, waves/active
//! #9454 Review 1 P2-1). Its `Steered` boundary waits for the prompt's first
//! output, so until then the session still reads as parked: the idle reaper
//! must not take the runtime (and the prompt under way) while the steer is
//! unconfirmed. Against a real `AcpHarness` (Antigravity's spec) and the fake
//! in `tests/fixtures/fake-confirm-acp.py`, with a short idle window
//! (`ZERON_SESSION_IDLE_MS`, process-wide: this binary holds this test only).

#![cfg(unix)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use zeron_doc::MessageRole;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::AcpHarness;
use zeron_proto::{HarnessId, RunRequest, SandboxLevel, SessionStatus};

const CHAT: &str = "chat-steer-idle-hold";
const IDLE_MS: u64 = 1500;

fn received(log: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn of(log: &[serde_json::Value], event: &str) -> Vec<serde_json::Value> {
    log.iter().filter(|e| e["event"] == event).cloned().collect()
}

fn prompts(log: &Path) -> Vec<String> {
    of(&received(log), "prompt")
        .iter()
        .map(|e| e["text"].as_str().unwrap().to_owned())
        .collect()
}

fn status(core: &EngineCore) -> Option<SessionStatus> {
    core.sessions.session_status(CHAT).map(|s| s.status)
}

async fn wait_for(mut predicate: impl FnMut() -> bool, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    while !predicate() {
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn the_idle_reaper_never_takes_a_runtime_still_delivering_a_steer() {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: set before the engine starts, in a binary of one test.
    unsafe { std::env::set_var("ZERON_SESSION_IDLE_MS", IDLE_MS.to_string()) };
    let dir = tempfile::tempdir().unwrap();
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-confirm-acp.py");
    let log = dir.path().join("received.jsonl");
    let wrapper = dir.path().join("fake-agy");
    // The first message answers at once; the steer's prompt says nothing
    // for 2.5s, well past the idle window it was sent in.
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nFAKE_CONFIRM_LOG='{}' FAKE_CONFIRM_PLAN='reply,slow' \
             FAKE_CONFIRM_SLOW_MS=2500 exec python3 '{}' \"$@\"\n",
            log.display(),
            fake.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(AcpHarness::antigravity().with_executable(wrapper)));
    let core = EngineCore::assemble(
        &dir.path().join("engine"),
        Arc::new(registry),
        HarnessId::Antigravity,
        None,
    )
    .expect("engine core assembles");
    let request = RunRequest {
        mcp: None,
        env: Default::default(),
        bare_system_prompt: None,
        prompt: "first".into(),
        prompt_prefix: None,
        harness: Some(HarnessId::Antigravity),
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: dir.path().display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        extra_mcp: Vec::new(),
    };
    core.sessions
        .dispatch(CHAT, HarnessId::Antigravity, request, Some("m-1".into()))
        .await
        .unwrap();
    wait_for(
        || prompts(&log) == vec!["first".to_owned()] && status(&core) == Some(SessionStatus::Idle),
        "the first turn to answer and park",
    )
    .await;
    // Two thirds into the idle window, a message: its prompt is still
    // silent when the window ends.
    tokio::time::sleep(Duration::from_millis(IDLE_MS * 2 / 3)).await;
    core.sessions
        .steer(CHAT, "steer-one", Some("m-2".into()))
        .await
        .unwrap();
    wait_for(
        || {
            core.doc_host
                .open(CHAT)
                .unwrap()
                .doc()
                .read_entries()
                .unwrap()
                .iter()
                .any(|e| {
                    e.role == MessageRole::Assistant
                        && e.parts.iter().any(|p| {
                            matches!(p, zeron_doc::MessagePart::Text { text, .. } if text.contains("reply:steer-one"))
                        })
                })
                && status(&core) == Some(SessionStatus::Idle)
        },
        "the steer to be answered by the same runtime",
    )
    .await;
    let log = received(&log);
    assert!(of(&log, "cancel").is_empty(), "the prompt was never cut off: {log:?}");
    assert!(of(&log, "load").is_empty(), "no fresh runtime: {log:?}");
    assert_eq!(of(&log, "start").len(), 1, "one process ran both: {log:?}");
    assert_eq!(
        of(&log, "prompt")
            .iter()
            .map(|e| e["text"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>(),
        vec!["first", "steer-one"]
    );
    core.sessions.shutdown().await;
}
