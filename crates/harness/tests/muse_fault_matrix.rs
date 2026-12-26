#![cfg(unix)]
//! Muse fault matrix (OSS research vector 7): a Muse Code build that does
//! not grant `sessionMcp` at `initialize`, against the stand-in `muse serve`
//! (`tests/fixtures/muse/fake-muse.py`).
//!
//! The granted case passes today. The ungranted case is the wanted
//! behaviour, ignored until it lands: a run that needs pill.dev's tools is
//! refused before `session/start` with words that say why (fail closed),
//! never run without them in silence, which is what origin/main does now
//! (`session_mcp_config` in `crates/harness/src/muse/session.rs` only logs).
//! The fix is `itm_01M9EARMFME33WGMJ7QX5Q6W5B`.

use futures::StreamExt;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{CancellationToken, Harness, MuseHarness, RunControls, SteerMessage};
use zeron_proto::{AccessMode, AgentEvent, DoneStatus, McpServer, RunRequest, SandboxLevel};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/muse")
}

/// The fake as `muse`, run in place beside the catalog it serves (git keeps
/// it executable). Never a per-test copy: exec'ing a just-written file races
/// another test thread's fork() still holding its write fd (Linux ETXTBSY).
fn harness() -> MuseHarness {
    MuseHarness::new()
        .with_executable(fixtures().join("fake-muse.py"))
        .with_graces(Duration::from_millis(500), Duration::from_millis(500))
}

fn request(dir: &Path, scenario: &str) -> RunRequest {
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    RunRequest {
        prompt: "Respond with the following text: fixture simple ok".into(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: work.display().to_string(),
        sandbox: SandboxLevel::DangerFullAccess,
        auto_approve: true,
        access: AccessMode::FullAccess,
        plan: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: Some(McpServer {
            name: "zeron".into(),
            command: "/usr/bin/true".into(),
            args: vec!["mcp".into()],
            env: Default::default(),
            ..Default::default()
        }),
        bare_system_prompt: None,
        env: [
            (
                "MUSE_FAKE_SCENARIO".to_string(),
                fixtures()
                    .join(format!("{scenario}.ndjson"))
                    .display()
                    .to_string(),
            ),
            ("MUSE_FAKE_LOG".to_string(), dir.display().to_string()),
        ]
        .into_iter()
        .collect(),
        extra_mcp: Vec::new(),
    }
}

fn controls() -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
    let (steer, steering) = mpsc::channel(8);
    let interrupt = CancellationToken::new();
    (
        RunControls {
            realtime: None,
            execution_lease: None,
            steering,
            interrupt: interrupt.clone(),
            request_input: Box::new(|_| {
                let (tx, rx) = oneshot::channel();
                let _ = tx.send(Vec::new());
                rx
            }),
            turn: Default::default(),
        },
        steer,
        interrupt,
    )
}

/// What a run made of its first turn: the run refused at the start (its
/// error), or the events up to its Done; and the frames the host got.
async fn first_turn(scenario: &str) -> (Result<Vec<AgentEvent>, String>, Vec<Value>) {
    let dir = tempfile::tempdir().unwrap();
    let (c, _steer, _interrupt) = controls();
    let outcome = match harness().run(request(dir.path(), scenario), c).await {
        Err(error) => Err(error.to_string()),
        Ok(mut stream) => {
            let mut events = Vec::new();
            loop {
                let event = tokio::time::timeout(Duration::from_secs(20), stream.next())
                    .await
                    .expect("turn in time")
                    .expect("stream open");
                match event {
                    Err(error) => {
                        events.push(AgentEvent::Error {
                            message: error.to_string(),
                        });
                        break;
                    }
                    Ok(event) => {
                        let done = matches!(event, AgentEvent::Done { .. });
                        events.push(event);
                        if done {
                            break;
                        }
                    }
                }
            }
            Ok(events)
        }
    };
    let frames = std::fs::read_to_string(dir.path().join("inbound.ndjson"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (outcome, frames)
}

fn session_start(frames: &[Value]) -> Option<&Value> {
    frames.iter().find(|f| f["method"] == "session/start")
}

#[tokio::test]
async fn a_build_granting_session_mcp_gets_the_session_server() {
    let (outcome, frames) = first_turn("simple").await;
    let events = outcome.expect("the run starts");
    assert!(
        matches!(
            events.last(),
            Some(AgentEvent::Done {
                status: DoneStatus::Completed,
                ..
            })
        ),
        "{events:?}"
    );
    let start = session_start(&frames).expect("a session/start was sent");
    assert!(
        !start["params"]["config"].is_null(),
        "the session carries pill.dev's server: {start}"
    );
}

#[tokio::test]
#[ignore = "BUG: Muse without sessionMcp must fail closed (itm_01M9EARMFME33WGMJ7QX5Q6W5B)"]
async fn a_build_without_session_mcp_fails_closed_before_the_session_starts() {
    let (outcome, frames) = first_turn("fault-no-session-mcp").await;
    // Refused: the run itself, or its first turn, Errored with words.
    let said = match outcome {
        Err(error) => error,
        Ok(events) => {
            assert!(
                matches!(
                    events.last(),
                    Some(AgentEvent::Done {
                        status: DoneStatus::Errored,
                        ..
                    }) | Some(AgentEvent::Error { .. })
                ),
                "not refused: {events:?}"
            );
            let text: String = events
                .iter()
                .filter_map(|e| match e {
                    AgentEvent::TextDelta { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            assert!(text.is_empty(), "no reply without its tools: {text}");
            serde_json::to_string(&events).unwrap()
        }
    };
    let said = said.to_lowercase();
    assert!(
        said.contains("mcp") || said.contains("tools"),
        "the refusal says why: {said}"
    );
    // Before any session: none was started without pill.dev's server.
    assert!(
        session_start(&frames).is_none(),
        "a session started anyway: {frames:?}"
    );
}
