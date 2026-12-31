//! A message whose model Muse refuses while another turn runs (it reaches a
//! live Muse mid-turn, as in a wake turn of its own) is not sent, and ends
//! with the refusal once that turn is over: the thread never stays Working
//! with it. Against the real `MuseHarness` and the fake in
//! `crates/harness/tests/fixtures/muse`.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use zeron_doc::{MessagePart, MessageRole};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::MuseHarness;
use zeron_proto::{HarnessId, RunRequest, SandboxLevel, SessionStatus};

const CHAT: &str = "chat-muse-refused-model";

/// How often the fake was started, or was sent `method`.
fn count(log: &Path, method: Option<&str>) -> usize {
    let file = if method.is_some() { "inbound.ndjson" } else { "launch.ndjson" };
    std::fs::read_to_string(log.join(file))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|frame| method.is_none_or(|method| frame["method"] == method))
        .count()
}

async fn wait_for(mut predicate: impl FnMut() -> bool, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    while !predicate() {
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_message_whose_model_is_refused_mid_turn_ends_with_the_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let fixtures: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/tests/fixtures/muse");
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(MuseHarness::new().with_executable(fixtures.join("fake-muse.py"))));
    let core = EngineCore::assemble(&dir.path().join("engine"), Arc::new(registry), HarnessId::Muse, None)
        .expect("engine core assembles");
    let log = dir.path().join("log");
    let work = dir.path().join("work");
    std::fs::create_dir_all(&log).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    let scenario = fixtures.join("steer-model-refused-running.ndjson");
    let request = |prompt: &str, model: &str| RunRequest {
        mcp: None,
        env: [("MUSE_FAKE_SCENARIO", &scenario), ("MUSE_FAKE_LOG", &log)]
            .map(|(key, path)| (key.to_owned(), path.display().to_string()))
            .into(),
        bare_system_prompt: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: Some(HarnessId::Muse),
        model: Some(model.into()),
        reasoning: None,
        model_options: Default::default(),
        cwd: work.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        extra_mcp: Vec::new(),
    };
    let status = || core.sessions.session_status(CHAT).map(|session| session.status);

    core.sessions
        .dispatch(CHAT, HarnessId::Muse, request("one", "gpt-5.6-luna"), Some("m-1".into()))
        .await
        .unwrap();
    wait_for(
        || count(&log, Some("turn/start")) == 1 && status() == Some(SessionStatus::Working),
        "the first turn to run",
    )
    .await;
    core.sessions
        .dispatch(CHAT, HarnessId::Muse, request("two", "glm-5.3-flash"), Some("m-2".into()))
        .await
        .unwrap();
    wait_for(|| status() == Some(SessionStatus::Errored), "the refused message to end").await;
    // Nothing takes it up again after that.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(status(), Some(SessionStatus::Errored));
    assert_eq!(count(&log, Some("session/setModel")), 1);
    assert_eq!(count(&log, Some("turn/start")), 1, "the refused message is not sent");
    assert_eq!(count(&log, None), 1, "nor given to another Muse");

    let entries = core.doc_host.open(CHAT).unwrap().doc().read_entries().unwrap();
    let at = |id: &str| entries.iter().position(|entry| entry.id == id).unwrap();
    let errors: Vec<(usize, &str)> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.role == MessageRole::Assistant)
        .flat_map(|(n, entry)| entry.parts.iter().map(move |part| (n, part)))
        .filter_map(|(n, part)| match part {
            MessagePart::Error { message, .. } => Some((n, message.as_str())),
            _ => None,
        })
        .collect();
    let [(n, error)] = errors[..] else { panic!("one refusal: {entries:#?}") };
    assert!(n > at("m-2"), "it answers the refused message: {entries:#?}");
    assert!(error.contains("glm-5.3-flash (unsupported_route"), "{error}");
    let answered = entries.iter().any(|entry| {
        entry.role == MessageRole::Assistant
            && entry.parts.iter().any(|part| matches!(part, MessagePart::Text { text, .. } if text == "One."))
    });
    assert!(answered, "the running turn went on: {entries:#?}");
}
