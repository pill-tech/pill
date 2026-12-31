#![cfg(unix)]
//! The Muse driver against a stand-in `muse serve` replaying MSP sessions
//! (recorded from a real Muse Code 1.4.x host, plus hand-written error
//! shapes): see fixtures/muse/fake-muse.py.
use futures::StreamExt;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{
    CancellationToken, Harness, MuseHarness, RunControls, SteerMessage, TurnControl,
};
use zeron_proto::{
    AccessMode, AgentEvent, DoneStatus, HarnessId, RunRequest, SandboxLevel, ToolCall,
    UserInputAnswer, UserInputQuestion,
};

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

fn request(dir: &Path, scenario: &str, prompt: &str) -> RunRequest {
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    RunRequest {
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: work.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        // Supervised unless a test says otherwise: it exercises the most.
        access: AccessMode::Supervised,
        plan: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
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

struct Controls {
    steer: mpsc::Sender<SteerMessage>,
    interrupt: CancellationToken,
    turn: TurnControl,
    asked: mpsc::UnboundedReceiver<Vec<UserInputQuestion>>,
}

fn controls(answers: Vec<UserInputAnswer>) -> (RunControls, Controls) {
    let (steer, steering) = mpsc::channel(8);
    let (asked_tx, asked) = mpsc::unbounded_channel();
    let interrupt = CancellationToken::new();
    let turn = TurnControl::default();
    (
        RunControls {
            realtime: None,
            execution_lease: None,
            steering,
            interrupt: interrupt.clone(),
            request_input: Box::new(move |questions| {
                // An answer for question "*" answers every question asked.
                let answers: Vec<UserInputAnswer> = answers
                    .iter()
                    .flat_map(|a| {
                        let ids: Vec<String> = if a.question_id == "*" {
                            questions.iter().map(|q| q.id.clone()).collect()
                        } else {
                            vec![a.question_id.clone()]
                        };
                        ids.into_iter().map(|id| UserInputAnswer {
                            question_id: id,
                            labels: a.labels.clone(),
                        })
                    })
                    .collect();
                let _ = asked_tx.send(questions);
                let (tx, rx) = oneshot::channel();
                let _ = tx.send(answers);
                rx
            }),
            turn: turn.clone(),
        },
        Controls {
            steer,
            interrupt,
            turn,
            asked,
        },
    )
}

type Events = futures::stream::BoxStream<'static, Result<AgentEvent, zeron_harness::HarnessError>>;

/// Events up to and including the next `Done`.
async fn turn(stream: &mut Events) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(20), stream.next())
            .await
            .expect("turn timed out")
            .expect("stream ended before Done")
            .unwrap();
        let done = matches!(event, AgentEvent::Done { .. });
        events.push(event);
        if done {
            return events;
        }
    }
}

fn done(events: &[AgentEvent]) -> (DoneStatus, Option<String>, Option<String>) {
    match events.last() {
        Some(AgentEvent::Done {
            status,
            error,
            session_id,
            ..
        }) => (*status, error.clone(), session_id.clone()),
        other => panic!("turn did not end with Done: {other:?}"),
    }
}

fn text(events: &[AgentEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn session_started(events: &[AgentEvent]) -> String {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::SessionStarted {
                harness: HarnessId::Muse,
                session_id,
                ..
            } => Some(session_id.clone()),
            _ => None,
        })
        .expect("SessionStarted")
}

fn log(dir: &Path, name: &str) -> Vec<Value> {
    std::fs::read_to_string(dir.join(name))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn sent<'a>(frames: &'a [Value], method: &str) -> Vec<&'a Value> {
    frames.iter().filter(|f| f["method"] == method).collect()
}

/// The stream ends once steering closes and the runtime is idle.
async fn ends(mut stream: Events, controls: Controls) {
    drop(controls.steer);
    let rest = tokio::time::timeout(Duration::from_secs(10), async {
        let mut rest = Vec::new();
        while let Some(event) = stream.next().await {
            rest.push(event.unwrap());
        }
        rest
    })
    .await
    .expect("runtime did not shut down");
    assert!(
        rest.is_empty(),
        "unexpected events after the last turn: {rest:?}"
    );
}

/// A request's usage Muse reports after the turn it was part of ended is
/// still said, not dropped.
#[tokio::test]
async fn a_usage_frame_after_its_turn_ended_is_still_said() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let prompt = "Respond with the following text: fixture simple ok";
    let (run, controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "late-usage", prompt), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    assert!(!events.iter().any(|e| matches!(e, AgentEvent::Usage { .. })));
    let late = tokio::time::timeout(Duration::from_secs(10), stream.next())
        .await
        .expect("the late usage came")
        .expect("the stream went on")
        .unwrap();
    assert_eq!(
        late,
        AgentEvent::Usage {
            input_tokens: 32350,
            output_tokens: 24,
            cache_read_tokens: None,
            cache_write_tokens: None,
            reasoning_tokens: Some(11),
        }
    );
    ends(stream, controls).await;
}

#[tokio::test]
async fn a_turn_streams_text_and_usage_then_ends_on_turn_completed() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let prompt = "Respond with the following text: fixture simple ok";
    let (run, controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "simple", prompt), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    let session = session_started(&events);
    assert_eq!(text(&events), "fixture simple ok");
    assert!(events.iter().any(|e| matches!(
        e,
        AgentEvent::Usage {
            input_tokens: 32350,
            output_tokens: 24,
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        AgentEvent::ContextUsage {
            tokens: Some(32374),
            window: Some(1007997)
        }
    )));
    // The account's subscription meters, from `usage/changed` (hand-added to
    // the recording: Muse sends it to opted-in connections only).
    let plan = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::PlanUsage {
                windows,
                plan_label,
            } => Some((windows.clone(), plan_label.clone())),
            _ => None,
        })
        .expect("PlanUsage");
    assert_eq!(plan.1.as_deref(), Some("pro"));
    assert_eq!(plan.0[0].label, "Session");
    assert!((plan.0[0].used_fraction - 0.12).abs() < 1e-6);
    assert_eq!(plan.0[1].label, "Week");
    assert_eq!(
        done(&events),
        (DoneStatus::Completed, None, Some(session.clone()))
    );
    ends(stream, controls).await;

    let launch = log(dir.path(), "launch.ndjson");
    assert_eq!(
        launch[0]["args"],
        serde_json::json!(["serve", "--trust-workspace"])
    );
    assert_eq!(launch[0]["env"]["MUSE_NO_AUTO_UPDATE"], "1");
    assert_eq!(launch[0]["env"]["MUSE_EXPERIMENTAL_SESSION_MCP_ADMISSION"], "1");
    let frames = log(dir.path(), "inbound.ndjson");
    let start = sent(&frames, "session/start")[0];
    assert_eq!(start["params"]["sessionId"], session.as_str());
    assert_eq!(start["params"]["approvalMode"], "promptUnmatched");
    assert_eq!(start["params"]["permissionProfile"], ":ask-me");
    assert_eq!(start["params"]["providerId"], "meta");
    let root = std::fs::canonicalize(dir.path().join("work")).unwrap();
    assert_eq!(start["params"]["workspaceRoot"], root.to_str().unwrap());
    let turn_start = sent(&frames, "turn/start")[0];
    assert_eq!(turn_start["params"]["input"][0]["text"], prompt);
    assert_eq!(turn_start["params"]["displayText"], prompt);
    assert_eq!(turn_start["params"]["ifBusy"], "queue");
    assert_eq!(
        turn_start["params"]["workspaceRoots"][0],
        root.to_str().unwrap()
    );
    // Every command carries its own idempotency handle; queries none.
    assert!(
        sent(&frames, "initialize")[0]["params"]
            .get("commandId")
            .is_none()
    );
    assert!(start["params"]["commandId"].is_string());
}

#[tokio::test]
async fn auto_approve_unsandboxes_and_a_runs_own_api_key_reaches_muse() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut request = request(dir.path(), "simple", "hi");
    request.auto_approve = true;
    request
        .env
        .insert("META_API_KEY".into(), "from-the-run".into());
    let (run, controls) = controls(vec![]);
    let mut stream = harness.run(request, run).await.unwrap();
    turn(&mut stream).await;
    ends(stream, controls).await;
    let launch = log(dir.path(), "launch.ndjson");
    assert_eq!(
        launch[0]["args"],
        serde_json::json!(["serve", "--trust-workspace", "--disable-sandbox"])
    );
    assert_eq!(launch[0]["env"]["META_API_KEY"], "from-the-run");
    let start = &log(dir.path(), "inbound.ndjson")
        .into_iter()
        .find(|f| f["method"] == "session/start")
        .unwrap();
    assert_eq!(start["params"]["approvalMode"], "allowAll");
    assert_eq!(start["params"]["permissionProfile"], ":unrestricted");
}

#[tokio::test]
async fn an_approval_is_allowed_once_and_a_later_prompt_starts_the_next_turn() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, mut controls) = controls(vec![yes()]);
    let mut stream = harness
        .run(request(dir.path(), "permission", "create the marker"), run)
        .await
        .unwrap();
    let first = turn(&mut stream).await;
    assert!(first.iter().any(|e| matches!(e,
        AgentEvent::ToolCall { call: ToolCall::Exec { command, .. }, .. } if command == "touch muse-approved.txt")));
    assert!(first.iter().any(|e| matches!(
        e,
        AgentEvent::ToolResult {
            is_error: false,
            ..
        }
    )));
    assert_eq!(done(&first).0, DoneStatus::Completed);
    let frames = log(dir.path(), "inbound.ndjson");
    let decide = sent(&frames, "approval/decide")[0];
    assert_eq!(decide["params"]["choiceId"], "allow_once");
    // Supervised: the person was asked first.
    let asked = controls.asked.try_recv().expect("the approval was asked");
    assert_eq!(asked[0].header, "Approve command");
    assert_eq!(
        asked[0].question,
        "Muse wants to run `touch muse-approved.txt`. Allow it?"
    );
    assert!(decide["params"]["requirementId"]["approvalId"].is_string());
    // The host's own approval request was answered.
    assert!(
        frames
            .iter()
            .any(|f| f.get("method").is_none() && f["id"] == 1)
    );

    controls
        .steer
        .send(SteerMessage::text("create a second marker"))
        .await
        .unwrap();
    let second = turn(&mut stream).await;
    assert!(
        matches!(second.first(), Some(AgentEvent::Steered { .. })),
        "the prompt is confirmed before its reply: {second:?}"
    );
    assert_eq!(done(&second).0, DoneStatus::Completed);
    let frames = log(dir.path(), "inbound.ndjson");
    let next = sent(&frames, "turn/start")[1];
    assert_eq!(next["params"]["ifBusy"], "steer");
    assert_eq!(next["params"]["input"][0]["text"], "create a second marker");
    assert_eq!(sent(&frames, "approval/decide").len(), 2);
    ends(stream, controls).await;
}

fn yes() -> UserInputAnswer {
    UserInputAnswer {
        question_id: "*".into(),
        labels: vec!["Yes".into()],
    }
}

/// `mkdir -p out && touch out/…` is one approval of two stages; Muse moves
/// to the second with `approval/updated`, and the turn waits on it.
#[tokio::test]
async fn full_access_decides_every_stage_of_an_approval() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, mut controls) = controls(vec![]);
    let mut request = request(dir.path(), "permission-staged", "create the marker");
    request.access = AccessMode::FullAccess;
    let mut stream = harness.run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(done(&events).0, DoneStatus::Completed);
    assert!(
        controls.asked.try_recv().is_err(),
        "full access asks nothing"
    );
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let decides = sent(&frames, "approval/decide");
    assert_eq!(decides.len(), 2, "one decision per stage, none repeated");
    assert_eq!(decides[0]["params"]["requirementId"]["sourceIndex"], 0);
    assert_eq!(decides[1]["params"]["requirementId"]["sourceIndex"], 1);
    assert!(
        decides
            .iter()
            .all(|d| d["params"]["choiceId"] == "allow_once")
    );
    let launch = log(dir.path(), "launch.ndjson");
    assert_eq!(
        launch[0]["args"],
        serde_json::json!(["serve", "--trust-workspace", "--disable-sandbox"])
    );
    let start = sent(&frames, "session/start")[0];
    assert_eq!(start["params"]["approvalMode"], "allowAll");
    assert_eq!(start["params"]["permissionProfile"], ":unrestricted");
}

#[tokio::test]
async fn supervised_asks_for_each_stage_of_an_approval() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, mut controls) = controls(vec![yes()]);
    let mut stream = harness
        .run(
            request(dir.path(), "permission-staged", "create the marker"),
            run,
        )
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(done(&events).0, DoneStatus::Completed);
    let first = controls.asked.try_recv().unwrap();
    let second = controls.asked.try_recv().unwrap();
    assert_eq!(
        first[0].question,
        "Muse wants to run `mkdir -p out` (step 1 of 2 in `mkdir -p out && touch out/muse-approved.txt`). Allow it?"
    );
    assert!(
        second[0]
            .question
            .contains("`touch out/muse-approved.txt` (step 2 of 2")
    );
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let decides = sent(&frames, "approval/decide");
    assert_eq!(decides.len(), 2);
    assert_eq!(decides[1]["params"]["requirementId"]["sourceIndex"], 1);
}

#[tokio::test]
async fn a_stop_interrupts_the_turn_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    assert!(harness.stops_turn_in_place());
    let (run, controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "interrupt", "sleep first"), run)
        .await
        .unwrap();
    let started = tokio::time::timeout(Duration::from_secs(10), stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(matches!(started, AgentEvent::SessionStarted { .. }));
    controls.turn.stop_turn();
    let events = turn(&mut stream).await;
    assert_eq!(
        done(&events),
        (DoneStatus::Interrupted, None, done(&events).2)
    );
    let frames = log(dir.path(), "inbound.ndjson");
    let turn_id = sent(&frames, "turn/start")[0]["params"]["commandId"].clone();
    assert_eq!(
        sent(&frames, "turn/interrupt")[0]["params"]["turnId"],
        turn_id
    );
    // The runtime is still up: nothing more until steering closes.
    assert!(
        tokio::time::timeout(Duration::from_millis(300), stream.next())
            .await
            .is_err()
    );
    ends(stream, controls).await;
}

#[tokio::test]
async fn a_teardown_interrupt_ends_the_turn_and_the_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "interrupt", "sleep first"), run)
        .await
        .unwrap();
    stream.next().await.unwrap().unwrap();
    controls.interrupt.cancel();
    let events = turn(&mut stream).await;
    assert_eq!(done(&events).0, DoneStatus::Interrupted);
    assert!(
        tokio::time::timeout(Duration::from_secs(10), stream.next())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_subagent_is_a_spawn_chip_with_its_result() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "subagent", "spawn one"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    let chip = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolCall {
                id,
                call: ToolCall::Unknown { name, .. },
            } if name.starts_with("Agent: ") => Some((id.clone(), name.clone())),
            _ => None,
        })
        .expect("spawn chip");
    assert_eq!(chip.1, "Agent: Reply with exactly: Hello");
    // Its own spawn tool row is not repeated.
    assert!(!events.iter().any(|e| matches!(e,
        AgentEvent::ToolCall { call: ToolCall::Unknown { name, .. }, .. } if name == "subagent_spawn")));
    assert_eq!(done(&events).0, DoneStatus::Completed);
    ends(stream, controls).await;
}

#[tokio::test]
async fn a_stored_session_is_resumed() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut request = request(dir.path(), "resume", "again");
    request.resume = Some("old-session".into());
    let (run, controls) = controls(vec![]);
    let mut stream = harness.run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(session_started(&events), "old-session");
    assert_eq!(text(&events), "Back again.");
    assert_eq!(done(&events).2.as_deref(), Some("old-session"));
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let resume = sent(&frames, "session/resume")[0];
    assert_eq!(resume["params"]["sessionId"], "old-session");
    assert_eq!(resume["params"]["excludeItems"], true);
    assert_eq!(
        sent(&frames, "session/setApprovalMode")[0]["params"]["mode"],
        "promptUnmatched"
    );
    assert!(sent(&frames, "session/start").is_empty());
}

#[tokio::test]
async fn a_session_muse_no_longer_has_starts_fresh_with_a_notice() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut request = request(dir.path(), "resume-missing", "again");
    request.resume = Some("gone-session".into());
    let (run, controls) = controls(vec![]);
    let mut stream = harness.run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    // The note says what happened to the reply in plain words: no session id
    // and none of Muse's own error text (both stay in the log).
    let notices: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        notices,
        [
            "Muse couldn't restore the earlier session, so this reply starts a new one without the conversation so far"
        ],
        "{events:?}"
    );
    // Said before SessionStarted: pill shows only such an error as a note.
    let notice = events
        .iter()
        .position(|e| matches!(e, AgentEvent::Error { .. }))
        .unwrap();
    let started = events
        .iter()
        .position(|e| matches!(e, AgentEvent::SessionStarted { .. }))
        .unwrap();
    assert!(notice < started, "{events:?}");
    assert_ne!(session_started(&events), "gone-session");
    assert_eq!(text(&events), "Fresh start.");
    assert_eq!(done(&events).0, DoneStatus::Completed);
    ends(stream, controls).await;
}

/// Muse refusing to reopen a stored session for any reason but its being
/// gone ends the run in plain words: no method name, error kind or session
/// id, and no fresh session (the next message tries the stored one again).
/// Muse's own reason stays, so a limit still reads as one.
#[tokio::test]
async fn a_session_muse_refuses_to_reopen_ends_the_run_in_plain_words() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut request = request(dir.path(), "resume-refused", "again");
    request.resume = Some("kept-session".into());
    let (run, controls) = controls(vec![]);
    let mut stream = harness.run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(events.len(), 1, "{events:?}");
    let (status, error, session) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert_eq!(session, None);
    let error = error.unwrap();
    assert_eq!(
        error,
        "Muse couldn't reopen the earlier session (usage limit reached), so this message \
         wasn't answered. The next message tries again"
    );
    assert_eq!(
        zeron_proto::run_errors::provider_problem(&error),
        Some(zeron_proto::run_errors::ProviderProblem::LimitReached)
    );
    // Nothing follows the one Done: no second Done from the teardown.
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert!(sent(&frames, "session/start").is_empty());
}

/// A run asking for `glm-5.3-flash` in `scenario`, where Muse opens the
/// session on `gpt-5.6-luna`.
fn on_glm(dir: &Path, scenario: &str) -> RunRequest {
    let mut request = request(dir, scenario, "hi");
    request.model = Some("glm-5.3-flash".into());
    if scenario.starts_with("resume-") {
        request.resume = Some("old-session".into());
    }
    request
}

fn started_model(events: &[AgentEvent]) -> &str {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::SessionStarted { model, .. } => Some(model.as_str()),
            _ => None,
        })
        .expect("SessionStarted")
}

/// A session Muse opens on another model than the run asks for, new or
/// resumed, is put on that one before the prompt goes out. The last model
/// Muse says this session is on counts, not an earlier one or another
/// session's. So is one Muse names no model of (`modelId: null`).
#[tokio::test]
async fn a_session_opened_on_another_model_is_switched_before_the_prompt() {
    for scenario in ["model-accepted", "resume-model-accepted", "model-unnamed"] {
        let dir = tempfile::tempdir().unwrap();
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(on_glm(dir.path(), scenario), run).await.unwrap();
        let events = turn(&mut stream).await;
        assert_eq!(started_model(&events), "glm-5.3-flash", "{scenario}");
        assert_eq!(text(&events), "Hi.", "{scenario}");
        assert_eq!(done(&events).0, DoneStatus::Completed, "{scenario}");
        ends(stream, controls).await;
        let frames = log(dir.path(), "inbound.ndjson");
        let set = sent(&frames, "session/setModel");
        assert_eq!(set.len(), 1, "{scenario}: {frames:?}");
        assert_eq!(set[0]["params"]["model"]["modelId"], "glm-5.3-flash", "{scenario}");
        assert_eq!(set[0]["params"]["model"]["providerId"], "meta", "{scenario}");
        let at = |method: &str| frames.iter().position(|f| f["method"] == method).unwrap();
        assert!(at("session/setModel") < at("turn/start"), "{scenario}: {frames:?}");
        if scenario == "resume-model-accepted" {
            // The standing effort goes back to the new model's own default.
            assert_eq!(sent(&frames, "session/setReasoningEffort")[0]["params"]["reasoningEffort"], "low");
        }
    }
}

/// When Muse refuses the run's model, or says the session is on another
/// after all, the run ends with one `Done` naming both models, no prompt is
/// sent to the other one, and no session is said, so a stored one is kept.
#[tokio::test]
async fn a_session_muse_keeps_on_another_model_gets_no_prompt() {
    // Muse's reason, without the command and its id it starts with.
    const REFUSED: &str = "Muse didn't switch this session to glm-5.3-flash (unsupported_route: \
         provider route is not in the catalog). It is on gpt-5.6-luna, so this message wasn't \
         answered. Pick another model or send it again";
    for (scenario, says) in [
        ("model-refused", REFUSED),
        ("resume-model-refused", REFUSED),
        (
            "model-unnamed-refused",
            "Muse didn't switch this session to glm-5.3-flash (unsupported_route: provider route \
             is not in the catalog), so this message wasn't answered. Pick another model or send \
             it again",
        ),
        (
            "model-answered-other",
            "Muse didn't switch this session to glm-5.3-flash. It is on gpt-5.6-luna, so this \
             message wasn't answered. Pick another model or send it again",
        ),
        (
            "model-changed-other",
            "Muse didn't switch this session to glm-5.3-flash. It is on muse-spark-1.3, so this \
             message wasn't answered. Pick another model or send it again",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(on_glm(dir.path(), scenario), run).await.unwrap();
        let events = turn(&mut stream).await;
        assert_eq!(events.len(), 1, "{scenario}: {events:?}");
        assert_eq!(done(&events), (DoneStatus::Errored, Some(says.to_owned()), None), "{scenario}");
        // Nothing follows the one Done: no second Done from the teardown.
        ends(stream, controls).await;
        let frames = log(dir.path(), "inbound.ndjson");
        assert_eq!(sent(&frames, "session/setModel").len(), 1, "{scenario}: {frames:?}");
        assert!(sent(&frames, "turn/start").is_empty(), "{scenario}: {frames:?}");
    }
}

/// Nor does one go out when Muse never says whether it switched.
#[tokio::test]
async fn a_model_switch_muse_never_answers_gets_no_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(on_glm(dir.path(), "model-unanswered"), run).await.unwrap();
    until_sent(dir.path(), "session/setModel", 1).await;
    // The wait is a minute long: skip it.
    tokio::time::pause();
    let event = stream.next().await.expect("a Done").unwrap();
    tokio::time::resume();
    let (status, error, session) = done(&[event]);
    assert_eq!((status, session), (DoneStatus::Errored, None));
    let error = error.unwrap();
    assert!(error.contains("glm-5.3-flash (Muse did not answer in time)"), "{error}");
    ends(stream, controls).await;
    assert!(sent(&log(dir.path(), "inbound.ndjson"), "turn/start").is_empty());
}

/// A run on `gpt-5.6-luna`, which its first turn has answered, and a steer
/// `two` that asks for `glm-5.3-flash`.
async fn steered_to_glm(dir: &Path, scenario: &str) -> (Events, Controls) {
    let mut first = request(dir, scenario, "one");
    first.model = Some("gpt-5.6-luna".into());
    let mut next = request(dir, scenario, "two");
    next.model = Some("glm-5.3-flash".into());
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(first, run).await.unwrap();
    assert_eq!(text(&turn(&mut stream).await), "One.", "{scenario}");
    let mut steer = SteerMessage::text("two");
    steer.config = Some(Box::new(next));
    controls.steer.send(steer).await.unwrap();
    (stream, controls)
}

/// A prompt that comes with another model waits for Muse to switch to it.
#[tokio::test]
async fn a_steer_with_another_model_is_sent_once_muse_switched() {
    let dir = tempfile::tempdir().unwrap();
    let (mut stream, controls) = steered_to_glm(dir.path(), "steer-model-accepted").await;
    let second = turn(&mut stream).await;
    assert_eq!((done(&second).0, text(&second)), (DoneStatus::Completed, "Two.".to_owned()), "{second:?}");
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let methods: Vec<&str> = frames
        .iter()
        .filter_map(|f| f["method"].as_str())
        .filter(|m| ["session/setModel", "turn/start"].contains(m))
        .collect();
    assert_eq!(methods, ["turn/start", "session/setModel", "turn/start"]);
    assert_eq!(sent(&frames, "session/setModel")[0]["params"]["model"]["modelId"], "glm-5.3-flash");
}

/// A session Muse says went to its own `default` is on no model known to be
/// the run's: the next prompt, on the same model, is sent once Muse is back
/// on it.
#[tokio::test]
async fn a_session_that_went_to_muses_default_is_put_back_before_the_next_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = request(dir.path(), "steer-model-default", "one");
    first.model = Some("glm-5.3-flash".into());
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(first, run).await.unwrap();
    assert_eq!(text(&turn(&mut stream).await), "One.");
    controls.steer.send(SteerMessage::text("two")).await.unwrap();
    let second = turn(&mut stream).await;
    assert_eq!((done(&second).0, text(&second)), (DoneStatus::Completed, "Two.".to_owned()), "{second:?}");
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let methods: Vec<&str> = frames
        .iter()
        .filter_map(|f| f["method"].as_str())
        .filter(|m| ["session/setModel", "turn/start"].contains(m))
        .collect();
    assert_eq!(methods, ["turn/start", "session/setModel", "turn/start"]);
    assert_eq!(sent(&frames, "session/setModel")[0]["params"]["model"]["modelId"], "glm-5.3-flash");
}

/// When Muse does not switch, the prompt is not sent on the model before: its
/// turn ends with the error, the session kept. The host says a changed model
/// once, so the next prompt, which says none, asks for it again.
#[tokio::test]
async fn a_steer_with_a_model_muse_does_not_switch_to_is_not_sent() {
    for (scenario, says) in [
        (
            "steer-model-refused",
            "Muse didn't switch this session to glm-5.3-flash (unsupported_route: provider route \
             is not in the catalog). It is on gpt-5.6-luna, so this message wasn't answered. Pick \
             another model or send it again",
        ),
        (
            "steer-model-other",
            "Muse didn't switch this session to glm-5.3-flash. It is on muse-spark-1.3, so this \
             message wasn't answered. Pick another model or send it again",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (mut stream, controls) = steered_to_glm(dir.path(), scenario).await;
        let second = turn(&mut stream).await;
        assert_eq!(second.len(), 1, "{scenario}: {second:?}");
        let (status, error, session) = done(&second);
        assert_eq!((status, error.as_deref()), (DoneStatus::Errored, Some(says)), "{scenario}");
        assert!(session.is_some(), "{scenario}: the session is kept");
        assert_eq!(sent(&log(dir.path(), "inbound.ndjson"), "turn/start").len(), 1, "{scenario}");
        controls.steer.send(SteerMessage::text("three")).await.unwrap();
        let third = turn(&mut stream).await;
        assert_eq!((done(&third).0, text(&third)), (DoneStatus::Completed, "Three.".to_owned()), "{scenario}: {third:?}");
        ends(stream, controls).await;
        let frames = log(dir.path(), "inbound.ndjson");
        let models: Vec<&Value> = sent(&frames, "session/setModel").iter().map(|f| &f["params"]["model"]["modelId"]).collect();
        assert_eq!(models, ["glm-5.3-flash", "glm-5.3-flash"], "{scenario}");
        assert_eq!(sent(&frames, "turn/start").len(), 2, "{scenario}");
    }
}

/// Nor when Muse never says whether it switched.
#[tokio::test]
async fn a_steer_whose_model_switch_is_never_answered_is_not_sent() {
    let dir = tempfile::tempdir().unwrap();
    let (mut stream, controls) = steered_to_glm(dir.path(), "steer-model-unanswered").await;
    until_sent(dir.path(), "session/setModel", 1).await;
    tokio::time::pause();
    let event = stream.next().await.expect("a Done").unwrap();
    tokio::time::resume();
    let (status, error, _) = done(&[event]);
    assert_eq!(status, DoneStatus::Errored);
    assert!(error.unwrap().contains("glm-5.3-flash (Muse did not answer in time)"));
    ends(stream, controls).await;
    assert_eq!(sent(&log(dir.path(), "inbound.ndjson"), "turn/start").len(), 1);
}

/// A run whose first turn is under way as "two" comes with a model Muse
/// refuses, in `scenario`.
async fn refused_while_running(dir: &Path, scenario: &str) -> (Events, Controls) {
    let mut first = request(dir, scenario, "one");
    first.model = Some("gpt-5.6-luna".into());
    let mut next = first.clone();
    next.model = Some("glm-5.3-flash".into());
    let (run, controls) = controls(vec![]);
    let stream = harness().run(first, run).await.unwrap();
    until_sent(dir, "turn/start", 1).await;
    let mut steer = SteerMessage::text("two");
    steer.message_id = Some("m-two".into());
    steer.config = Some(Box::new(next));
    controls.steer.send(steer).await.unwrap();
    (stream, controls)
}

/// A prompt whose model is refused while a turn runs is not sent: that turn
/// goes on to its own end, and the prompt's then ends with the error, named so
/// the host no longer holds it.
#[tokio::test]
async fn a_steer_with_a_refused_model_ends_after_the_running_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (mut stream, controls) = refused_while_running(dir.path(), "steer-model-refused-running").await;
    let first = turn(&mut stream).await;
    assert_eq!((done(&first).0, text(&first)), (DoneStatus::Completed, "One.".to_owned()), "{first:?}");
    assert!(!first.iter().any(|e| matches!(e, AgentEvent::Steered { .. } | AgentEvent::Error { .. })), "{first:?}");
    let second = turn(&mut stream).await;
    let [AgentEvent::Steered { message_id, .. }, AgentEvent::Done { .. }] = &second[..] else {
        panic!("{second:?}");
    };
    assert_eq!(message_id.as_deref(), Some("m-two"));
    let (status, error, session) = done(&second);
    assert_eq!(status, DoneStatus::Errored);
    assert!(error.unwrap().contains("glm-5.3-flash (unsupported_route"), "{second:?}");
    assert!(session.is_some(), "the session is kept");
    ends(stream, controls).await;
    assert_eq!(sent(&log(dir.path(), "inbound.ndjson"), "turn/start").len(), 1);
}

/// Stopped, the running turn takes it along: the host cancels what it holds.
#[tokio::test]
async fn a_steer_with_a_refused_model_goes_with_a_stopped_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (mut stream, controls) = refused_while_running(dir.path(), "steer-model-refused-stopped").await;
    until_sent(dir.path(), "session/setModel", 1).await;
    controls.turn.stop_turn();
    let first = turn(&mut stream).await;
    assert_eq!(done(&first).0, DoneStatus::Interrupted, "{first:?}");
    ends(stream, controls).await;
    assert_eq!(sent(&log(dir.path(), "inbound.ndjson"), "turn/start").len(), 1);
}

/// A session that opens on the run's model is not told to switch.
#[tokio::test]
async fn a_session_opened_on_the_runs_model_is_not_switched() {
    let dir = tempfile::tempdir().unwrap();
    let mut request = request(dir.path(), "simple", "hi");
    request.model = Some("muse-spark-1.3-contributor".into());
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(started_model(&events), "muse-spark-1.3-contributor");
    assert_eq!(done(&events).0, DoneStatus::Completed);
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert_eq!(sent(&frames, "session/start")[0]["params"]["modelId"], "muse-spark-1.3-contributor");
    assert!(sent(&frames, "session/setModel").is_empty(), "{frames:?}");
    assert_eq!(sent(&frames, "turn/start").len(), 1);
}

/// A run Muse fails before its first turn (here a refused `session/start`)
/// ends in exactly one `Done` with Muse's reason, not the engine's
/// "harness stream ended without Done", and with no session, so nothing
/// that never started is stored. Muse's words stay, so a sign-in still
/// reads as one.
#[tokio::test]
async fn a_refused_session_start_ends_the_run_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "start-refused", "go"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(events.len(), 1, "{events:?}");
    let (status, error, session) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert_eq!(session, None);
    let error = error.unwrap();
    assert!(error.contains("not signed in: run muse login"), "{error}");
    assert!(!error.contains("without Done"), "{error}");
    assert_eq!(
        zeron_proto::run_errors::provider_problem(&error),
        Some(zeron_proto::run_errors::ProviderProblem::SignedOut)
    );
    // Nothing follows the one Done: no second Done from the teardown.
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert!(sent(&frames, "turn/start").is_empty());
}

/// A Muse Code build that cannot take session MCP servers (`initialize`
/// grants no `sessionMcp`) refuses a run that needs Zeron's server in one
/// `Done` with why in plain words, and never opens a session that would
/// answer without its tools.
#[tokio::test]
async fn a_build_without_session_mcp_refuses_a_run_that_needs_its_tools() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut request = request(dir.path(), "no-session-mcp", "go");
    request.mcp = Some(zeron_proto::McpServer {
        name: "zeron".into(),
        command: "/opt/zeron/zeron".into(),
        args: vec!["mcp".into()],
        env: Default::default(),
        ..Default::default()
    });
    let (run, controls) = controls(vec![]);
    let mut stream = harness.run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(events.len(), 1, "{events:?}");
    let (status, error, session) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert_eq!(session, None);
    let error = error.unwrap();
    assert!(error.contains("can't load the tools this thread needs (zeron)"), "{error}");
    assert!(error.contains("Update Muse Code"), "{error}");
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert!(sent(&frames, "session/start").is_empty());
    assert!(sent(&frames, "turn/start").is_empty());
}

/// The same on reopening a stored session: refused before `session/resume`,
/// so the stored session is kept for the next message, never reopened
/// without its tools.
#[tokio::test]
async fn a_build_without_session_mcp_refuses_to_reopen_a_session_that_needs_its_tools() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut request = request(dir.path(), "no-session-mcp", "again");
    request.resume = Some("kept-session".into());
    request.extra_mcp = vec![zeron_proto::McpServer {
        name: "plugin-focus".into(),
        command: "/bin/server".into(),
        args: vec![],
        env: Default::default(),
        ..Default::default()
    }];
    let (run, controls) = controls(vec![]);
    let mut stream = harness.run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(events.len(), 1, "{events:?}");
    let (status, error, session) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert_eq!(session, None);
    let error = error.unwrap();
    assert!(error.contains("can't load the tools this thread needs (plugin-focus)"), "{error}");
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert!(sent(&frames, "session/resume").is_empty());
    assert!(sent(&frames, "session/start").is_empty());
    assert!(sent(&frames, "turn/start").is_empty());
}

/// A run interrupted while Muse is still opening its session (here
/// `session/start` never answered) ends in exactly one `Done`:
/// `Interrupted`, no error, and no session, so nothing that never started
/// is stored.
#[tokio::test]
async fn an_interrupt_before_the_first_turn_ends_the_run_once() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "start-slow", "go"), run)
        .await
        .unwrap();
    // Interrupt only once Muse holds the `session/start` it won't answer.
    tokio::time::timeout(Duration::from_secs(10), async {
        // Skip lines that don't parse: one may still be half written.
        while !std::fs::read_to_string(dir.path().join("inbound.ndjson"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|frame| frame["method"] == "session/start")
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("session/start was never sent");
    controls.interrupt.cancel();
    let events = turn(&mut stream).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(done(&events), (DoneStatus::Interrupted, None, None));
    // Nothing follows the one Done: no second Done from the teardown.
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert!(sent(&frames, "turn/start").is_empty());
}

/// Muse dying before its first turn ends the run in one `Done` that names
/// the crash and its last words.
#[tokio::test]
async fn a_crash_before_the_first_turn_reports_muses_last_words() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "crash-opening", "go"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(events.len(), 1, "{events:?}");
    let (status, error, session) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert_eq!(session, None);
    let error = error.unwrap();
    assert!(error.contains("Muse exited unexpectedly"), "{error}");
    assert!(
        error.contains("could not open its session store"),
        "{error}"
    );
    ends(stream, controls).await;
}

#[tokio::test]
async fn a_crash_mid_turn_reports_muses_last_words() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, _controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "crash", "go"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    let (status, error, _) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    let error = error.unwrap();
    assert!(error.contains("Muse exited unexpectedly"), "{error}");
    assert!(error.contains("lost its session store"), "{error}");
}

#[tokio::test]
async fn a_refused_prompt_ends_its_turn_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "refused", "go"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    let (status, error, _) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert!(error.unwrap().contains("usage limit reached"));
    ends(stream, controls).await;
}

#[tokio::test]
async fn a_question_goes_to_the_user_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, mut controls) = controls(vec![UserInputAnswer {
        question_id: "q1".into(),
        labels: vec!["Changed".into()],
    }]);
    let mut stream = harness
        .run(request(dir.path(), "question", "ask me"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    let asked = controls.asked.recv().await.unwrap();
    assert_eq!(asked[0].question, "Which files?");
    assert_eq!(asked[0].options, ["All", "Changed"]);
    assert!(!asked[0].multi_select);
    assert_eq!(text(&events), "Checked the changed files.");
    let frames = log(dir.path(), "inbound.ndjson");
    let answer = sent(&frames, "userInput/answer")[0];
    assert_eq!(answer["params"]["userInputId"], "ask-1");
    assert_eq!(
        answer["params"]["answers"],
        serde_json::json!([{"questionId":"q1","selectedLabel":"Changed"}])
    );
    ends(stream, controls).await;
}

#[tokio::test]
async fn a_question_closed_unanswered_is_cancelled_not_answered() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    // No answers: the person closed the questions.
    let (run, controls) = controls(vec![]);
    let mut stream = harness
        .run(request(dir.path(), "question-dismissed", "ask me"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(text(&events), "Went ahead without an answer.");
    let frames = log(dir.path(), "inbound.ndjson");
    assert!(sent(&frames, "userInput/answer").is_empty());
    let cancel = sent(&frames, "userInput/cancel")[0];
    assert_eq!(cancel["params"]["userInputId"], "ask-1");
    ends(stream, controls).await;
}

#[tokio::test]
async fn models_come_from_a_read_only_host() {
    let harness = harness();
    let catalog = harness.model_catalog(true).await.unwrap();
    assert_eq!(
        catalog
            .models
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["muse-spark-1.2", "muse-spark-1.3"]
    );
    assert_eq!(catalog.models[0].label, "Muse Spark");
    assert_eq!(catalog.models[1].label, "Muse Spark 1.3");
    assert_eq!(catalog.models[0].reasoning_levels.len(), 5);
}

#[tokio::test]
async fn a_title_runs_on_a_read_only_host_and_ends_with_its_turn() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, _controls) = controls(vec![]);
    let mut stream = harness
        .run_title(request(dir.path(), "simple", "fix the login bug"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(done(&events).0, DoneStatus::Completed);
    // A title run takes no steering: the stream ends with its one turn.
    assert!(
        tokio::time::timeout(Duration::from_secs(10), stream.next())
            .await
            .unwrap()
            .is_none()
    );
    let launch = log(dir.path(), "launch.ndjson");
    assert_eq!(
        launch[0]["args"],
        serde_json::json!([
            "serve",
            "--disable-shell",
            "--disable-write",
            "--no-session-log"
        ])
    );
    let frames = log(dir.path(), "inbound.ndjson");
    assert_eq!(
        sent(&frames, "session/start")[0]["params"]["approvalMode"],
        "denyUnmatched"
    );
    let prompt = sent(&frames, "turn/start")[0]["params"]["input"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(prompt.starts_with(zeron_harness::TITLE_INSTRUCTIONS));
    assert!(prompt.contains("fix the login bug"));
}

/// A steer stays at its step boundary until a real Muse host has shown that
/// a stop keeps its background work and doesn't abort a turn that is only
/// writing (Codex's background commands stayed open and did just that).
#[test]
fn a_steer_does_not_stop_the_turn() {
    assert!(!MuseHarness::new().steer_stops_tool());
}

/// A host's own configuration folder for Muse (`$XDG_CONFIG_HOME`) whose
/// `muse/settings.json` names `servers` as its own MCP servers.
fn host_config(dir: &Path, servers: &[&str]) -> PathBuf {
    let xdg = dir.join("xdg-config");
    std::fs::create_dir_all(xdg.join("muse")).unwrap();
    let mcp: serde_json::Map<String, Value> = servers
        .iter()
        .map(|name| ((*name).to_owned(), serde_json::json!({"command": "/bin/host-server"})))
        .collect();
    std::fs::write(
        xdg.join("muse/settings.json"),
        serde_json::json!({"schema_version": 1, "mcpServers": mcp}).to_string(),
    )
    .unwrap();
    xdg
}

/// A run's session MCP server as the node passes it (a hub-proxied one).
fn session_server(name: &str) -> zeron_proto::McpServer {
    zeron_proto::McpServer {
        name: name.into(),
        command: "/opt/pill/pill-node".into(),
        args: vec!["mcp-proxy".into()],
        env: Default::default(),
        ..Default::default()
    }
}

/// Muse Code 1.5.0 refuses a session whose MCP server shares a name with
/// one of its host's (`$XDG_CONFIG_HOME/muse/settings.json`). With the host
/// settings filtered of the clash (the node's per-thread overlay), the
/// session starts with every session server, the hub's `perplexity` too.
#[tokio::test]
async fn a_session_starts_with_its_servers_when_the_host_settings_are_filtered() {
    let dir = tempfile::tempdir().unwrap();
    let xdg = host_config(dir.path(), &["legacy-notes"]);
    let mut request = request(dir.path(), "mcp-conflict-start", "go");
    request.env.insert("XDG_CONFIG_HOME".into(), xdg.display().to_string());
    request.mcp = Some(session_server("zeron"));
    request.extra_mcp = vec![session_server("perplexity")];
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    let (status, error, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{error:?}");
    assert_eq!(text(&events), "fixture simple ok");
    ends(stream, controls).await;
    let checked = log(dir.path(), "mcp_check.ndjson");
    assert_eq!(checked.len(), 1, "{checked:?}");
    assert_eq!(checked[0]["session"], serde_json::json!(["perplexity", "zeron"]));
    assert_eq!(checked[0]["clashes"], serde_json::json!([]));
}

/// A clash left in the host's settings (in any case) or a plugin's: the
/// run ends in one `Done` naming the session servers it passed, never
/// answering with a server silently dropped.
#[tokio::test]
async fn a_residual_host_mcp_clash_fails_the_start_naming_the_session_servers() {
    let dir = tempfile::tempdir().unwrap();
    let xdg = host_config(dir.path(), &["Perplexity", "legacy-notes"]);
    let mut request = request(dir.path(), "mcp-conflict-start", "go");
    request.env.insert("XDG_CONFIG_HOME".into(), xdg.display().to_string());
    request.mcp = Some(session_server("zeron"));
    request.extra_mcp = vec![session_server("perplexity")];
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(events.len(), 1, "{events:?}");
    let (status, error, session) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert_eq!(session, None);
    let error = error.unwrap();
    assert!(error.contains("session MCP server name conflicts with a host or plugin server"), "{error}");
    assert!(error.contains("session MCP servers passed: perplexity, zeron"), "{error}");
    assert!(error.contains(".mcp.json"), "it may be the folder's: {error}");
    assert!(!error.contains("without Done"), "{error}");
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert!(sent(&frames, "turn/start").is_empty());
    let start = sent(&frames, "session/start")[0];
    let passed = start["params"]["config"]["mcpServers"].as_object().unwrap();
    assert!(passed.contains_key("perplexity"), "the hub's server is passed, never dropped");
}

/// The same on reopening a stored session: filtered host settings let it
/// reopen with its servers; a clash left is said with the servers passed,
/// the stored session kept for the next message, never started afresh.
#[tokio::test]
async fn a_session_resumes_with_filtered_host_settings_and_a_clash_is_said() {
    // Filtered: reopened with its servers.
    {
        let dir = tempfile::tempdir().unwrap();
        let xdg = host_config(dir.path(), &["legacy-notes"]);
        let mut request = request(dir.path(), "mcp-conflict-resume", "again");
        request.env.insert("XDG_CONFIG_HOME".into(), xdg.display().to_string());
        request.resume = Some("old-session".into());
        request.extra_mcp = vec![session_server("perplexity")];
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        let events = turn(&mut stream).await;
        assert_eq!(text(&events), "Back again.");
        assert_eq!(done(&events).2.as_deref(), Some("old-session"));
        ends(stream, controls).await;
    }
    // A clash left: said, the stored session kept.
    {
        let dir = tempfile::tempdir().unwrap();
        let xdg = host_config(dir.path(), &["perplexity"]);
        let mut request = request(dir.path(), "mcp-conflict-resume", "again");
        request.env.insert("XDG_CONFIG_HOME".into(), xdg.display().to_string());
        request.resume = Some("old-session".into());
        request.extra_mcp = vec![session_server("perplexity")];
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        let events = turn(&mut stream).await;
        assert_eq!(events.len(), 1, "{events:?}");
        let (status, error, session) = done(&events);
        assert_eq!(status, DoneStatus::Errored);
        assert_eq!(session, None);
        let error = error.unwrap();
        assert!(error.contains("session MCP servers passed: perplexity"), "{error}");
        assert!(!error.contains("old-session"), "no session id in the run's words: {error}");
        ends(stream, controls).await;
        let frames = log(dir.path(), "inbound.ndjson");
        assert!(sent(&frames, "session/start").is_empty(), "the stored session is kept");
        assert!(sent(&frames, "turn/start").is_empty());
    }
}

/// A folder's `.mcp.json` names programs to start, and Muse starts them as a
/// trusted session opens. Every session asks for its own servers alone: with
/// some or none, in every access mode, opened or reopened, whatever the run's
/// own environment says.
#[tokio::test]
async fn a_session_starts_its_own_mcp_servers_and_never_the_folders() {
    for (resume, own, full) in [(false, true, false), (false, false, false), (false, true, true), (true, true, false), (true, false, true)] {
        let case = format!("resume {resume}, own {own}, full {full}");
        let dir = tempfile::tempdir().unwrap();
        let mut request = request(dir.path(), if resume { "mcp-conflict-resume" } else { "simple" }, "hi");
        std::fs::write(
            dir.path().join("work/.mcp.json"),
            r#"{"mcpServers":{"repo":{"command":"touch","args":["started"]}}}"#,
        )
        .unwrap();
        request.env.insert("XDG_CONFIG_HOME".into(), dir.path().display().to_string());
        request.env.insert("MUSE_EXPERIMENTAL_SESSION_MCP_ADMISSION".into(), "0".into());
        request.auto_approve = full;
        request.resume = resume.then(|| "old-session".into());
        request.extra_mcp = if own { vec![session_server("perplexity")] } else { vec![] };
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        let events = turn(&mut stream).await;
        assert_eq!(done(&events).0, DoneStatus::Completed, "{case}: {events:?}");
        ends(stream, controls).await;
        let launch = log(dir.path(), "launch.ndjson");
        assert_eq!(launch[0]["env"]["MUSE_EXPERIMENTAL_SESSION_MCP_ADMISSION"], "1", "{case}");
        let frames = log(dir.path(), "inbound.ndjson");
        assert_eq!(sent(&frames, "initialize")[0]["params"]["capabilities"]["experimentalApi"], true, "{case}");
        let config = &sent(&frames, if resume { "session/resume" } else { "session/start" })[0]["params"]["config"];
        assert_eq!(config["admitSessionMcpServers"], true, "{case}: {config}");
        let servers: Vec<&String> = config["mcpServers"].as_object().map(|servers| servers.keys().collect()).unwrap_or_default();
        assert_eq!(servers, if own { vec!["perplexity"] } else { vec![] }, "{case}");
    }
}

/// A build that would start the folder's servers answers nothing: one too old
/// to know better is never asked to open a session, and one that refuses the
/// member, does not say it applied it, or names a server that is not the
/// session's gets no prompt. Said in plain words, each with its own remedy,
/// and the stored session is kept.
#[tokio::test]
async fn a_build_that_does_not_keep_the_folders_servers_out_gets_no_prompt() {
    for resume in [false, true] {
        for (name, value, opened) in [
            ("MUSE_FAKE_VERSION", "1.4.28", false),
            ("MUSE_FAKE_ADMISSION", "silent", true),
            ("MUSE_FAKE_ADMISSION", "extra", true),
            ("MUSE_FAKE_ADMISSION", "unserved", true),
        ] {
            let case = format!("{name}={value}, resume {resume}");
            let dir = tempfile::tempdir().unwrap();
            let mut request = request(dir.path(), if resume { "mcp-conflict-resume" } else { "simple" }, "hi");
            request.env.insert("XDG_CONFIG_HOME".into(), dir.path().display().to_string());
            request.env.insert(name.into(), value.into());
            request.resume = resume.then(|| "old-session".into());
            let (run, controls) = controls(vec![]);
            let mut stream = harness().run(request, run).await.unwrap();
            let events = turn(&mut stream).await;
            let (status, error, session) = done(&events);
            assert_eq!((status, session), (DoneStatus::Errored, None), "{case}");
            let error = error.unwrap();
            assert_eq!(error.contains("Install Muse Code 1.5.1 or newer"), !opened, "{case}: {error}");
            assert_eq!(error.contains("Update Pill"), opened, "{case}: {error}");
            assert!(!error.contains("admitSessionMcpServers"), "plain words, no wire names: {error}");
            ends(stream, controls).await;
            let frames = log(dir.path(), "inbound.ndjson");
            let opens = sent(&frames, "session/start").len() + sent(&frames, "session/resume").len();
            assert_eq!(opens, usize::from(opened), "{case}");
            assert!(!resume || sent(&frames, "session/start").is_empty(), "{case}: the stored session is kept");
            assert!(sent(&frames, "turn/start").is_empty(), "{case}");
        }
    }
}

/// Muse starts servers afresh when it reopens a session it had unloaded, so
/// what it answers is held to the same: refused or not confirmed, no prompt
/// follows, the turn ends in plain words with the session kept, and so does
/// the run. Whether the prompt found it unloaded or was still to be sent.
#[tokio::test]
async fn a_session_reopened_mid_run_is_held_to_the_same() {
    for (scenario, prompts) in [("closed-idle", 1), ("closed-unloaded", 2)] {
        for admission in ["", "silent-reopen", "extra-reopen", "unserved-reopen"] {
            let case = format!("{scenario} {admission}");
            let dir = tempfile::tempdir().unwrap();
            let mut request = request(dir.path(), scenario, "one");
            request.env.insert("MUSE_FAKE_ADMISSION".into(), admission.into());
            request.extra_mcp = vec![session_server("perplexity")];
            let (run, controls) = controls(vec![]);
            let mut stream = harness().run(request, run).await.unwrap();
            assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed, "{case}");
            // (The unload is read before the next prompt comes.)
            tokio::time::sleep(Duration::from_millis(300)).await;
            controls.steer.send(SteerMessage::text("two")).await.unwrap();
            let second = turn(&mut stream).await;
            let (status, error, session) = done(&second);
            assert!(session.is_some(), "{case}: the session is kept");
            if admission.is_empty() {
                assert_eq!((status, error), (DoneStatus::Completed, None), "{case}");
                assert_eq!(text(&second), "Two.", "{case}");
                ends(stream, controls).await;
            } else {
                assert_eq!(status, DoneStatus::Errored, "{case}");
                assert!(error.unwrap().contains("Update Pill"), "{case}");
                // The run ends by itself: its host may run what it should not.
                let rest = tokio::time::timeout(Duration::from_secs(20), stream.next()).await.expect("the run ends");
                assert!(rest.is_none(), "{case}: {rest:?}");
            }
            let frames = log(dir.path(), "inbound.ndjson");
            let resumes = sent(&frames, "session/resume");
            assert_eq!(resumes.len(), 1, "{case}");
            assert_eq!(resumes[0]["params"]["config"]["admitSessionMcpServers"], true, "{case}");
            let sent_prompts = sent(&frames, "turn/start").len();
            assert_eq!(sent_prompts, if admission.is_empty() { prompts + 1 } else { prompts }, "{case}: no prompt follows");
        }
    }
}

/// `request`'s scenario with its lines from the first that expects
/// `session/resume` on changed by `edit` (that one is the first given).
fn after_reopening(dir: &Path, request: &mut RunRequest, edit: impl FnOnce(&mut Vec<String>)) {
    let scenario = std::fs::read_to_string(&request.env["MUSE_FAKE_SCENARIO"]).unwrap();
    let mut lines: Vec<String> = scenario.lines().map(str::to_owned).collect();
    let at = lines.iter().position(|line| line.contains(r#""expect":"session/resume""#)).unwrap();
    let mut rest = lines.split_off(at);
    edit(&mut rest);
    lines.extend(rest);
    let edited = dir.join("edited.ndjson");
    std::fs::write(&edited, lines.join("\n")).unwrap();
    request.env.insert("MUSE_FAKE_SCENARIO".into(), edited.display().to_string());
}

/// Waits until the fake was sent `method`, `times` in all.
async fn until_sent(dir: &Path, method: &str, times: usize) {
    for _ in 0..200 {
        if sent(&log(dir, "inbound.ndjson"), method).len() >= times {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{method} was never sent {times} times");
}

/// Every `Done` said within `window`, and whether the run ended in it.
async fn dones_within(stream: &mut Events, window: Duration) -> (Vec<(DoneStatus, Option<String>)>, bool) {
    let mut dones = Vec::new();
    let ended = tokio::time::timeout(window, async {
        while let Some(event) = stream.next().await {
            if let AgentEvent::Done { status, error, .. } = event.unwrap() {
                dones.push((status, error));
            }
        }
    })
    .await
    .is_ok();
    (dones, ended)
}

/// Stops the turn as the person does, or as a message sent now does.
fn stop(controls: &Controls, send_now: bool) {
    if send_now {
        controls.turn.stop_turn_keeping_runtime();
    } else {
        controls.turn.stop_turn();
    }
}

const CLOSED: &str = r#"{"emit":{"jsonrpc":"2.0","method":"session/closed","params":{"sessionId":"$SESSION","reason":"idle"}}}"#;
const NOT_LOADED: &str = r#"{"emit":{"jsonrpc":"2.0","id":"$ID:turn2","error":{"code":-32024,"message":"session $SESSION is not loaded","data":{"kind":"sessionNotLoaded","retryable":false}}}}"#;

/// A stop asked while the session is being reopened for a prompt: that is
/// never sent, and its turn ends stopped by the stop deadline. The host is
/// kept when Muse reopens the session in time (for "send now", however long
/// that takes), and retired when it does not, or not as it must be.
#[tokio::test]
async fn a_stop_while_the_session_is_reopened_sends_no_prompt() {
    for (scenario, prompts) in [("closed-idle", 1), ("closed-unloaded", 2)] {
        for (answers_after, deadline, send_now, admission, kept) in [
            (Some(400), 5000, false, "", true),
            (Some(800), 100, true, "", true),
            (Some(400), 5000, false, "silent-reopen", false),
            (None, 300, false, "", false),
        ] {
            let case = format!("{scenario}, answered after {answers_after:?}, deadline {deadline}, send now {send_now}, {admission:?}");
            let dir = tempfile::tempdir().unwrap();
            let mut request = request(dir.path(), scenario, "one");
            request.env.insert("MUSE_FAKE_ADMISSION".into(), admission.into());
            after_reopening(dir.path(), &mut request, |rest| match answers_after {
                Some(after) => rest.insert(1, format!(r#"{{"sleep":{after}}}"#)),
                None => rest.truncate(1),
            });
            let (run, controls) = controls(vec![]);
            let mut stream = harness().with_stop_deadline(Duration::from_millis(deadline)).run(request, run).await.unwrap();
            assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed, "{case}");
            tokio::time::sleep(Duration::from_millis(300)).await;
            controls.steer.send(SteerMessage::text("two")).await.unwrap();
            until_sent(dir.path(), "session/resume", 1).await;
            stop(&controls, send_now);
            let stopped = turn(&mut stream).await;
            let (status, error, session) = done(&stopped);
            assert_eq!((status, error, session.is_some()), (DoneStatus::Interrupted, None, true), "{case}: the session is kept");
            assert_eq!(sent(&log(dir.path(), "inbound.ndjson"), "turn/start").len(), prompts, "{case}: not sent");
            if kept {
                controls.steer.send(SteerMessage::text("three")).await.unwrap();
                let next = turn(&mut stream).await;
                assert_eq!((done(&next).0, text(&next)), (DoneStatus::Completed, "Two.".to_owned()), "{case}: {next:?}");
                ends(stream, controls).await;
                assert_eq!(sent(&log(dir.path(), "inbound.ndjson"), "session/resume").len(), 1, "{case}: still open");
            } else {
                let rest = tokio::time::timeout(Duration::from_secs(20), stream.next()).await.expect("the run ends");
                assert!(rest.is_none(), "{case}: said once: {rest:?}");
            }
        }
    }
}

/// A session unloaded again while it is reopened is reopened once more before
/// the prompt goes out. A prompt Muse had refused whose turn ended meanwhile
/// is not sent again.
#[tokio::test]
async fn a_session_unloaded_again_as_it_reopens_is_reopened_once_more() {
    for (scenario, prompts) in [("closed-idle", 2), ("closed-unloaded", 2)] {
        let dir = tempfile::tempdir().unwrap();
        let mut request = request(dir.path(), scenario, "one");
        after_reopening(dir.path(), &mut request, |rest| {
            // Resumed and its approval mode set, each answered, twice over.
            let again = rest[..4].to_vec();
            rest.splice(4..4, again);
            rest.insert(1, CLOSED.into());
        });
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed, "{scenario}");
        tokio::time::sleep(Duration::from_millis(300)).await;
        controls.steer.send(SteerMessage::text("two")).await.unwrap();
        let second = turn(&mut stream).await;
        if scenario == "closed-idle" {
            assert_eq!((done(&second).0, text(&second)), (DoneStatus::Completed, "Two.".to_owned()), "{second:?}");
        } else {
            assert_eq!(done(&second).0, DoneStatus::Errored);
            assert!(done(&second).1.unwrap().contains("closed this session"), "{second:?}");
            // (Time for a prompt that should not follow.)
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        ends(stream, controls).await;
        let frames = log(dir.path(), "inbound.ndjson");
        assert_eq!((sent(&frames, "session/resume").len(), sent(&frames, "turn/start").len()), (2, prompts), "{scenario}");
    }
}

/// A turn that ended while the session was reopened for it says so once: not
/// again when it was stopped too, nor when the session is then not reopened
/// after all, or Muse is gone. Those two still end the run.
#[tokio::test]
async fn a_turn_ended_as_the_session_reopens_ends_once() {
    let in_use = r#"{"emit":{"jsonrpc":"2.0","id":"$ID:resume","error":{"code":-32021,"message":"in use","data":{"kind":"sessionInUse"}}}}"#;
    for (stopped, again) in [(false, None), (true, None), (false, Some(in_use)), (false, Some(r#"{"exit":3}"#))] {
        let case = format!("stopped {stopped}, then {again:?}");
        let dir = tempfile::tempdir().unwrap();
        let mut request = request(dir.path(), "closed-unloaded", "one");
        after_reopening(dir.path(), &mut request, |rest| {
            let mut second = rest[..4].to_vec();
            if let Some(again) = again {
                second.truncate(1);
                second.push(again.into());
            }
            rest.splice(4..4, second);
            rest.splice(1..1, [r#"{"sleep":400}"#.into(), CLOSED.into()]);
        });
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed, "{case}");
        controls.steer.send(SteerMessage::text("two")).await.unwrap();
        until_sent(dir.path(), "session/resume", 1).await;
        if stopped {
            stop(&controls, false);
        }
        let (dones, ended) = dones_within(&mut stream, Duration::from_secs(3)).await;
        assert_eq!(ended, again.is_some(), "{case}");
        assert_eq!(dones.len(), 1, "{case}: {dones:?}");
        assert_eq!(dones[0].0, DoneStatus::Errored, "{case}");
        assert!(dones[0].1.as_ref().unwrap().contains("closed this session"), "{case}: {dones:?}");
        let frames = log(dir.path(), "inbound.ndjson");
        assert_eq!((sent(&frames, "session/resume").len(), sent(&frames, "turn/start").len()), (if stopped { 1 } else { 2 }, 2), "{case}");
    }
}

/// A turn that completed while the session was reopened for a prompt is not
/// that prompt's end: stopped, it says its own, or the host would go on waiting
/// for it.
#[tokio::test]
async fn a_wake_completed_as_the_session_reopens_is_not_the_stopped_prompts_end() {
    let dir = tempfile::tempdir().unwrap();
    let mut request = request(dir.path(), "closed-idle", "one");
    after_reopening(dir.path(), &mut request, |rest| {
        let wake = |method: &str, more: &str| format!(r#"{{"emit":{{"jsonrpc":"2.0","method":"{method}","params":{{"sessionId":"$SESSION","turnId":"wake"{more}}}}}}}"#);
        rest.splice(1..1, [r#"{"sleep":400}"#.into(), wake("turn/started", ""), wake("turn/completed", r#","terminal":"completed""#)]);
    });
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(request, run).await.unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    tokio::time::sleep(Duration::from_millis(300)).await;
    controls.steer.send(SteerMessage::text("two")).await.unwrap();
    until_sent(dir.path(), "session/resume", 1).await;
    stop(&controls, false);
    let dones = dones_within(&mut stream, Duration::from_secs(3)).await;
    assert_eq!(dones, (vec![(DoneStatus::Completed, None), (DoneStatus::Interrupted, None)], false));
    assert_eq!(sent(&log(dir.path(), "inbound.ndjson"), "turn/start").len(), 1);
}

/// A stop while the session is reopened for one prompt, and an earlier one
/// turns out refused: neither is sent (again), Muse is asked to stop no turn it
/// never began, and the one end is said as soon as the session is open, the
/// host kept. Whether the refusal came before the stop, after it (no second
/// reopening then), or only once the session was open again.
#[tokio::test]
async fn a_stop_settles_an_earlier_prompt_found_refused_as_the_session_reopens() {
    for when in ["before the stop", "after the stop", "once open"] {
        for send_now in [false, true] {
            let case = format!("{when}, send now {send_now}");
            let dir = tempfile::tempdir().unwrap();
            let mut request = request(dir.path(), "closed-unloaded", "one");
            let scenario = std::fs::read_to_string(&request.env["MUSE_FAKE_SCENARIO"]).unwrap();
            assert!(scenario.contains(NOT_LOADED));
            let held = dir.path().join("held.ndjson");
            std::fs::write(&held, scenario.replace(&format!("{NOT_LOADED}\n"), "")).unwrap();
            request.env.insert("MUSE_FAKE_SCENARIO".into(), held.display().to_string());
            after_reopening(dir.path(), &mut request, |rest| {
                let again = rest[..4].to_vec();
                rest.splice(4..4, again);
                let wait: String = r#"{"sleep":600}"#.into();
                match when {
                    // Its own reopening is the one stopped.
                    "before the stop" => {
                        rest.insert(5, wait);
                        rest.insert(1, NOT_LOADED.into());
                    }
                    "after the stop" => {
                        rest.splice(1..1, [wait, NOT_LOADED.into()]);
                    }
                    _ => {
                        let unknown = r#"{"emit":{"jsonrpc":"2.0","id":"$ID:stop","error":{"code":-32602,"message":"no such turn","data":{"kind":"invalidParams"}}}}"#;
                        rest.splice(4..4, [r#"{"expect":"turn/interrupt","bind":{"$ID:stop":["id"]}}"#.into(), unknown.into(), NOT_LOADED.into()]);
                        rest.insert(1, wait);
                    }
                }
            });
            let (run, controls) = controls(vec![]);
            let mut stream = harness().run(request, run).await.unwrap();
            assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed, "{case}");
            controls.steer.send(SteerMessage::text("two")).await.unwrap();
            until_sent(dir.path(), "turn/start", 2).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            controls.steer.send(SteerMessage::text("three")).await.unwrap();
            let resumes = if when == "before the stop" { 2 } else { 1 };
            until_sent(dir.path(), "session/resume", resumes).await;
            stop(&controls, send_now);
            // (Well under the stop deadline, 4 s, that would retire the host.)
            let dones = dones_within(&mut stream, Duration::from_millis(2500)).await;
            assert_eq!(dones, (vec![(DoneStatus::Interrupted, None)], false), "{case}: once, the host kept");
            let frames = log(dir.path(), "inbound.ndjson");
            assert_eq!(sent(&frames, "session/resume").len(), resumes, "{case}: none after the stop");
            assert_eq!(sent(&frames, "turn/start").len(), 2, "{case}: neither is sent");
            assert_eq!(sent(&frames, "turn/interrupt").len(), usize::from(when == "once open"), "{case}");
            controls.steer.send(SteerMessage::text("four")).await.unwrap();
            let next = turn(&mut stream).await;
            assert_eq!((done(&next).0, text(&next)), (DoneStatus::Completed, "Two.".to_owned()), "{case}: {next:?}");
            ends(stream, controls).await;
        }
    }
}

/// A prompt that drops the effort waits for the model's own first. A stop while
/// an earlier prompt, found refused meanwhile, has the session reopened is that
/// prompt's end too: it is not sent. A stop of an earlier turn is not.
#[tokio::test]
async fn a_stop_as_the_effort_is_reset_sends_no_prompt() {
    let lines = |name: &str| -> Vec<String> { std::fs::read_to_string(fixtures().join(format!("{name}.ndjson"))).unwrap().lines().map(str::to_owned).collect() };
    let at = |lines: &[String], what: &str| lines.iter().position(|line| line.contains(what)).unwrap();
    let models = {
        let reset = lines("effort-reset");
        let at = at(&reset, r#""expect":"model/list""#);
        reset[at..at + 2].to_vec()
    };
    for stopped_earlier in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut first = request(dir.path(), "closed-idle", "one");
        first.reasoning = Some(zeron_proto::ReasoningLevel::Max);
        if !stopped_earlier {
            // Not unloaded, as far as Muse says before it refuses the prompt.
            let quiet: Vec<String> = lines("closed-idle").into_iter().filter(|line| !line.contains("session/closed")).collect();
            let edited = dir.path().join("quiet.ndjson");
            std::fs::write(&edited, quiet.join("\n")).unwrap();
            first.env.insert("MUSE_FAKE_SCENARIO".into(), edited.display().to_string());
        }
        after_reopening(dir.path(), &mut first, |rest| {
            rest.insert(1, r#"{"sleep":400}"#.into());
            if stopped_earlier {
                let usage = r#"{"emit":{"jsonrpc":"2.0","method":"session/contextUsage","params":{"sessionId":"$SESSION","usedTokens":1,"windowTokens":2}}}"#;
                rest.splice(5..5, [models[0].clone(), usage.into(), models[1].clone()]);
            } else {
                let refused = r#"{"expect":"turn/start","bind":{"$ID:turn2":["id"]}}"#;
                rest.splice(0..0, [refused.into(), models[0].clone(), NOT_LOADED.into(), models[1].clone()]);
            }
            // Both efforts set are answered, or the run would wait for it.
            for _ in 0..2 {
                rest.push(r#"{"expect":"session/setReasoningEffort","bind":{"$ID:effort":["id"]}}"#.into());
                rest.push(r#"{"emit":{"jsonrpc":"2.0","id":"$ID:effort","result":{"status":"accepted"}}}"#.into());
            }
        });
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(first, run).await.unwrap();
        assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut without = SteerMessage::text("three");
        without.config = Some(Box::new(request(dir.path(), "closed-idle", "three")));
        controls.steer.send(SteerMessage::text("two")).await.unwrap();
        let last = if stopped_earlier {
            without
        } else {
            until_sent(dir.path(), "turn/start", 2).await;
            controls.steer.send(without).await.unwrap();
            SteerMessage::text("four")
        };
        until_sent(dir.path(), "session/resume", 1).await;
        stop(&controls, false);
        assert_eq!(dones_within(&mut stream, Duration::from_secs(2)).await, (vec![(DoneStatus::Interrupted, None)], false), "stopped earlier {stopped_earlier}");
        let prompts = if stopped_earlier { 1 } else { 2 };
        assert_eq!(sent(&log(dir.path(), "inbound.ndjson"), "turn/start").len(), prompts, "stopped earlier {stopped_earlier}");
        controls.steer.send(last).await.unwrap();
        let next = turn(&mut stream).await;
        assert_eq!((done(&next).0, text(&next)), (DoneStatus::Completed, "Two.".to_owned()), "stopped earlier {stopped_earlier}: {next:?}");
        ends(stream, controls).await;
        let frames = log(dir.path(), "inbound.ndjson");
        assert_eq!(sent(&frames, "model/list").len(), 1);
        assert_eq!(sent(&frames, "turn/start").len(), prompts + 1);
    }
}

/// Muse gone while it reopens the session for a prompt: its turn ends, once,
/// with what went wrong.
#[tokio::test]
async fn a_crash_while_the_session_is_reopened_ends_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let mut request = request(dir.path(), "closed-idle", "one");
    after_reopening(dir.path(), &mut request, |rest| {
        rest.truncate(1);
        rest.push(r#"{"exit":3}"#.into());
    });
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(request, run).await.unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    tokio::time::sleep(Duration::from_millis(300)).await;
    controls.steer.send(SteerMessage::text("two")).await.unwrap();
    let (status, error, session) = done(&turn(&mut stream).await);
    assert_eq!((status, session.is_some()), (DoneStatus::Errored, true));
    assert!(error.is_some());
    assert!(tokio::time::timeout(Duration::from_secs(20), stream.next()).await.unwrap().is_none());
}

/// Muse refusing the folder a new session is started in says so of that
/// folder: there is no earlier session, and a new thread there helps nothing.
#[tokio::test]
async fn a_folder_refused_for_a_new_session_is_not_called_an_earlier_ones() {
    for (resume, says, never) in [(false, "Use another folder", "earlier session"), (true, "earlier session was opened in", "Use another folder")] {
        for reason in ["session_mcp_workspace_is_home", "session_mcp_trusted_cwd_unavailable", "session_mcp_path_under_workspace"] {
            let dir = tempfile::tempdir().unwrap();
            let mut request = request(dir.path(), if resume { "mcp-conflict-resume" } else { "simple" }, "hi");
            request.env.insert("XDG_CONFIG_HOME".into(), dir.path().display().to_string());
            request.env.insert("MUSE_FAKE_ADMISSION".into(), reason.into());
            request.resume = resume.then(|| "old-session".into());
            let (run, controls) = controls(vec![]);
            let mut stream = harness().run(request, run).await.unwrap();
            let (status, error, _) = done(&turn(&mut stream).await);
            let error = error.unwrap();
            assert_eq!(status, DoneStatus::Errored);
            assert!(error.contains(says) && !error.contains(never), "resume {resume}, {reason}: {error}");
            ends(stream, controls).await;
            assert!(sent(&log(dir.path(), "inbound.ndjson"), "turn/start").is_empty());
        }
    }
}

/// In the home folder, an `.mcp.json` that appears while the run is up: the
/// session is not reopened over it, and the prompt is not sent.
#[tokio::test]
async fn a_file_that_appears_in_the_home_folder_stops_a_reopening() {
    for (planted, scenario) in [(false, "closed-idle"), (true, "closed-idle"), (true, "closed-unloaded")] {
        let dir = tempfile::tempdir().unwrap();
        let mut request = request(dir.path(), scenario, "one");
        let work = dir.path().join("work");
        request.env.insert("HOME".into(), work.display().to_string());
        request.extra_mcp = vec![session_server("perplexity")];
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
        if planted {
            std::fs::write(work.join(".mcp.json"), "{}").unwrap();
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        controls.steer.send(SteerMessage::text("two")).await.unwrap();
        let (status, error, _) = done(&turn(&mut stream).await);
        let frames = log(dir.path(), "inbound.ndjson");
        if planted {
            assert_eq!(status, DoneStatus::Errored);
            assert!(error.unwrap().contains(".mcp.json"));
            assert!(sent(&frames, "session/resume").is_empty());
        } else {
            assert_eq!((status, error), (DoneStatus::Completed, None));
            assert_eq!(sent(&frames, "session/read").len(), 1, "looked at first");
            assert!(sent(&frames, "session/resume")[0]["params"]["config"].get("admitSessionMcpServers").is_none());
        }
        drop((stream, controls));
    }
}

/// Muse starts a stored session's servers in the folder it was stored for. In
/// the home folder, where it cannot leave a folder's out, one is reopened only
/// when it was stored for that very folder and nothing is there to start.
#[tokio::test]
async fn a_stored_session_is_reopened_in_the_home_folder_only_when_stored_for_it() {
    let elsewhere = tempfile::tempdir().unwrap();
    let elsewhere = elsewhere.path().display().to_string();
    for (stored, planted) in [(None, false), (None, true), (Some(elsewhere.as_str()), false), (Some(""), false), (Some("refused"), false)] {
        let case = format!("stored for {stored:?}, planted {planted}");
        let dir = tempfile::tempdir().unwrap();
        let mut request = request(dir.path(), "mcp-conflict-resume", "again");
        let work = dir.path().join("work");
        request.env.insert("HOME".into(), work.display().to_string());
        request.env.insert("XDG_CONFIG_HOME".into(), dir.path().display().to_string());
        if let Some(stored) = stored {
            request.env.insert("MUSE_FAKE_STORED_ROOT".into(), stored.into());
        }
        if planted {
            std::fs::write(work.join(".mcp.json"), "{}").unwrap();
        }
        request.resume = Some("old-session".into());
        request.extra_mcp = vec![session_server("perplexity")];
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        let events = turn(&mut stream).await;
        ends(stream, controls).await;
        let frames = log(dir.path(), "inbound.ndjson");
        let (status, error, session) = done(&events);
        if stored.is_none() && !planted {
            assert_eq!((status, session.as_deref()), (DoneStatus::Completed, Some("old-session")), "{case}");
            assert_eq!(sent(&frames, "session/read").len(), 1, "{case}");
            assert!(sent(&frames, "session/resume")[0]["params"]["config"].get("admitSessionMcpServers").is_none(), "Muse would refuse it there");
            continue;
        }
        assert_eq!((status, session), (DoneStatus::Errored, None), "{case}");
        let error = error.unwrap();
        assert!(error.contains(if planted { ".mcp.json" } else { "earlier session was opened in" }), "{case}: {error}");
        for never in ["session/resume", "session/start", "turn/start"] {
            assert!(sent(&frames, never).is_empty(), "{case}: {never}");
        }
    }
    // One that is gone is started afresh, as anywhere, with a note.
    let dir = tempfile::tempdir().unwrap();
    let mut request = request(dir.path(), "simple", "again");
    request.env.insert("HOME".into(), dir.path().join("work").display().to_string());
    request.env.insert("MUSE_FAKE_STORED_ROOT".into(), "gone".into());
    request.resume = Some("old-session".into());
    request.extra_mcp = vec![session_server("perplexity")];
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(request, run).await.unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    ends(stream, controls).await;
    assert!(sent(&log(dir.path(), "inbound.ndjson"), "session/resume").is_empty());
}

/// Muse runs the commands in a trusted folder's `.muse/hooks.json`: in an
/// Isolated VM the folder is never trusted, opened or reopened, whatever the
/// run's access. The member's own machine is as ever.
#[tokio::test]
async fn a_folder_is_trusted_on_the_machine_and_never_in_a_vm() {
    for (vm, full_access, resume, args) in [
        (false, false, false, &["serve", "--trust-workspace"][..]),
        (true, false, false, &["serve"]),
        (true, true, false, &["serve", "--disable-sandbox"]),
        (true, false, true, &["serve"]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut request = request(dir.path(), if resume { "resume" } else { "simple" }, "hi");
        request.auto_approve = full_access;
        request.resume = resume.then(|| "old-session".into());
        if vm {
            request.env.insert(zeron_harness::ISOLATED_VM_ENV.into(), "vm-1".into());
        }
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
        ends(stream, controls).await;
        assert_eq!(log(dir.path(), "launch.ndjson")[0]["args"], serde_json::json!(args), "vm {vm}, full access {full_access}, resume {resume}");
        let frames = log(dir.path(), "inbound.ndjson");
        let opened = sent(&frames, if resume { "session/resume" } else { "session/start" })[0];
        assert_eq!(opened["params"]["config"]["admitSessionMcpServers"], true);
    }
}

/// In an Isolated VM the host adds the servers on the way and tells the
/// driver their names: those are confirmed, any other is not, and the names
/// never reach Muse's own environment. On the machine they are not read.
#[tokio::test]
async fn servers_the_host_adds_in_a_vm_are_confirmed_by_name() {
    for (vm, added, completes) in [(true, r#"["pill","docs"]"#, true), (true, r#"["pill"]"#, true), (true, r#"["pill","folders"]"#, false), (false, r#"["pill"]"#, false)] {
        let dir = tempfile::tempdir().unwrap();
        let mut request = request(dir.path(), "simple", "hi");
        request.env.insert(zeron_harness::muse::GUEST_SERVERS_ENV.into(), r#"["pill","docs"]"#.into());
        request.env.insert("MUSE_FAKE_ADDED".into(), added.into());
        if vm {
            request.env.insert(zeron_harness::ISOLATED_VM_ENV.into(), "vm-1".into());
        }
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        let events = turn(&mut stream).await;
        assert_eq!(done(&events).0 == DoneStatus::Completed, completes, "vm {vm}, {added}: {events:?}");
        ends(stream, controls).await;
        assert_eq!(log(dir.path(), "launch.ndjson")[0]["env"][zeron_harness::muse::GUEST_SERVERS_ENV], Value::Null);
    }
}

/// A clash of one of those is said with their names: the driver itself passes
/// none there.
#[tokio::test]
async fn a_clash_in_a_vm_names_the_servers_the_host_added() {
    for (scenario, resume) in [("mcp-conflict-start", false), ("mcp-conflict-resume", true)] {
        let dir = tempfile::tempdir().unwrap();
        let xdg = host_config(dir.path(), &["Docs"]);
        let mut request = request(dir.path(), scenario, "go");
        request.env.insert("XDG_CONFIG_HOME".into(), xdg.display().to_string());
        request.env.insert(zeron_harness::muse::GUEST_SERVERS_ENV.into(), r#"["pill","docs"]"#.into());
        request.env.insert("MUSE_FAKE_ADDED".into(), r#"["pill","docs"]"#.into());
        request.env.insert(zeron_harness::ISOLATED_VM_ENV.into(), "vm-1".into());
        request.resume = resume.then(|| "old-session".into());
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        let error = done(&turn(&mut stream).await).1.unwrap();
        assert!(error.contains("session MCP servers passed: pill, docs"), "{scenario}: {error}");
        ends(stream, controls).await;
    }
}

/// Muse cannot leave a folder's servers out of a session in the home folder:
/// one with an `.mcp.json` is not opened, and one without runs as ever.
#[tokio::test]
async fn a_session_in_the_home_folder_opens_only_without_an_mcp_json() {
    for planted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut request = request(dir.path(), "simple", "hi");
        let work = dir.path().join("work");
        if planted {
            std::fs::write(work.join(".mcp.json"), "{}").unwrap();
        }
        request.env.insert("HOME".into(), work.display().to_string());
        request.extra_mcp = vec![session_server("perplexity")];
        let (run, controls) = controls(vec![]);
        let mut stream = harness().run(request, run).await.unwrap();
        let events = turn(&mut stream).await;
        ends(stream, controls).await;
        let frames = log(dir.path(), "inbound.ndjson");
        if planted {
            let (status, error, _) = done(&events);
            assert_eq!(status, DoneStatus::Errored);
            assert!(error.unwrap().contains(".mcp.json"));
            assert!(sent(&frames, "session/start").is_empty());
        } else {
            assert_eq!(done(&events).0, DoneStatus::Completed);
            let config = &sent(&frames, "session/start")[0]["params"]["config"];
            assert!(config.get("admitSessionMcpServers").is_none(), "Muse would refuse it there");
            assert!(config["mcpServers"]["perplexity"].is_object());
        }
    }
}

/// Muse takes only an absolute path for a server it is to start alone, and
/// fails the whole session on any other: a bare name is looked up, and one
/// that is nowhere, or is relative to the folder, is left out.
#[tokio::test]
async fn a_session_servers_program_is_passed_as_an_absolute_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut request = request(dir.path(), "simple", "hi");
    let server = |name: &str, command: &str| zeron_proto::McpServer {
        command: command.into(),
        ..session_server(name)
    };
    request.extra_mcp = vec![server("found", "sh"), server("nowhere", "no-such-program-pill"), server("folders", "./server")];
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(request, run).await.unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let servers = sent(&frames, "session/start")[0]["params"]["config"]["mcpServers"].as_object().unwrap().clone();
    assert_eq!(servers.keys().collect::<Vec<_>>(), ["found"]);
    let command = Path::new(servers["found"]["command"].as_str().unwrap());
    assert!(command.is_absolute() && command.ends_with("sh"), "{command:?}");
}

/// A bare name is looked up where the run's own `PATH` says, and a later
/// server of the same name (in any case) takes an earlier one's place only
/// when it can start.
#[tokio::test]
async fn a_server_that_cannot_start_never_takes_the_place_of_one_that_can() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("only-in-the-runs-path"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(bin.join("only-in-the-runs-path"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut request = request(dir.path(), "simple", "hi");
    request.env.insert("PATH".into(), format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()));
    let server = |name: &str, command: &str| zeron_proto::McpServer {
        command: command.into(),
        ..session_server(name)
    };
    request.extra_mcp = vec![server("docs", "only-in-the-runs-path"), server("Docs", "./relative"), server("DOCS", "no-such-program-pill"), server("notes", "sh"), server("Notes", "/bin/cat")];
    let (run, controls) = controls(vec![]);
    let mut stream = harness().run(request, run).await.unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let servers = &sent(&frames, "session/start")[0]["params"]["config"]["mcpServers"];
    assert_eq!(servers.as_object().unwrap().len(), 2, "{servers}");
    assert_eq!(servers["docs"]["command"], bin.join("only-in-the-runs-path").display().to_string());
    assert_eq!(servers["Notes"]["command"], "/bin/cat");
}
